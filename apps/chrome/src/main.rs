//! olo-chrome: Google Chrome in Olo's applications. When Chrome is
//! installed it starts it, with the arguments it was given; when it isn't,
//! it offers to download it from Google (install.rs), shows the download
//! (which can be cancelled) and starts Chrome once it's in. New profiles
//! get Olo's title bar and the system's colours (prefs.rs). With a Chrome
//! already running on the profile, the link is handed to it directly
//! (singleton.rs), with no second Chrome started.

mod choose;
mod codes;
mod downloads;
mod extension;
mod host;
mod install;
mod prefs;
mod profile;
mod singleton;
mod slack;

use std::{
    os::unix::process::CommandExt,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use install::Progress;
use olo_kit::{
    ClickEvent, Cx, Element, FocusHandle, InteractiveElement as _, KeyDownEvent, ParentElement as _, Styled as _, View, WindowOptions, div,
    instance::{self, Launch},
    metrics as m, px,
    widgets::{ALERT_WIDTH, AlertFrame, Button, StatusBar, StringView, alert_height, button_row, paragraph},
};

const APP_ID: &str = "olo.chrome";

const OFFER: &str = "Google Chrome isn't on this computer yet.\n\nOlo can download it from Google and keep it in your home folder, \
                     with nothing else to install.";

enum State {
    Offer,
    Working(Progress),
    Failed(String),
}

/// What the window is told.
enum Msg {
    /// How the download is going (from its thread).
    Progress(Progress),
    /// The offer's or the failure's buttons: Cancel (0) or the default.
    Choose(usize),
    /// The download's Cancel.
    Stop,
}

/// The window that offers to download Chrome, on olo-kit: a view told
/// how it's going by the download's thread.
struct Installer {
    args: Vec<String>,
    state: State,
    cancel: Arc<AtomicBool>,
    /// The window's keyboard (Return and Escape are the alert's).
    focus: FocusHandle,
}

impl Installer {
    fn start(&mut self, cx: &mut Cx<Self>) {
        self.cancel = Arc::new(AtomicBool::new(false));
        self.state = State::Working(Progress::Looking);
        let (to, cancel) = (cx.messenger(), self.cancel.clone());
        std::thread::Builder::new()
            .name("install".into())
            .spawn(move || {
                install::install(&cancel, &|p| {
                    to.send(Msg::Progress(p));
                })
            })
            .expect("thread");
        cx.invalidate();
    }

    /// The offer's or the failure's buttons: Cancel quits, the other
    /// (the default) starts the download.
    fn choose(&mut self, i: usize, cx: &mut Cx<Self>) {
        if i == 0 {
            self.stop();
            olo_kit::quit();
        } else {
            self.start(cx);
        }
    }

    fn stop(&self) {
        self.cancel.store(true, Ordering::Relaxed);
        olo_net::nudge();
    }
}

impl View for Installer {
    type Message = Msg;

    fn message(&mut self, message: Msg, cx: &mut Cx<Self>) {
        match message {
            Msg::Progress(Progress::Done(chrome)) => {
                start_chrome(&chrome, &self.args);
                olo_kit::quit();
            }
            // Back where it started, to offer again.
            Msg::Progress(Progress::Cancelled) => self.state = State::Offer,
            Msg::Progress(Progress::Failed(why)) => self.state = State::Failed(why),
            Msg::Progress(p) => self.state = State::Working(p),
            Msg::Choose(i) => return self.choose(i, cx),
            Msg::Stop => return self.stop(),
        }
        cx.invalidate();
    }

    /// Closed from its tab: the download stops.
    fn window_closing(&mut self, _: &mut Cx<Self>) {
        self.stop();
    }

    fn body(&mut self, cx: &mut Cx<Self>) -> Element {
        self.focus.focus_if_none(cx);
        let alert_buttons = |labels: [&'static str; 2], cx: &Cx<Self>| {
            let mut row = button_row();
            for (i, label) in labels.into_iter().enumerate() {
                row = row.child(Button::new(label).default(i == 1).on_click(cx.msg_with(move |_: &ClickEvent| Msg::Choose(i))));
            }
            row
        };
        let frame = AlertFrame::new("installer");
        let content = match &self.state {
            State::Offer => frame.child(paragraph(OFFER)).child(div().flex_1()).child(alert_buttons(["Cancel", "Download"], cx)),
            State::Failed(why) => frame.child(paragraph(format!("Google Chrome couldn't be installed.\n\n{why}"))).child(div().flex_1()).child(alert_buttons(["Cancel", "Try Again"], cx)),
            State::Working(progress) => {
                let (title, fraction, amount, version) = match progress {
                    Progress::Downloading { version, got, total } => {
                        ("Downloading Google Chrome…", if *total > 0 { *got as f32 / *total as f32 } else { 0.0 }, format!("{} of {}", size_text(*got), size_text(*total)), Some(version.clone()))
                    }
                    Progress::Unpacking { version } => ("Installing Google Chrome…", 1.0, String::new(), Some(version.clone())),
                    _ => ("Looking for the newest Google Chrome…", 0.0, String::new(), None),
                };
                let unpacking = matches!(progress, Progress::Unpacking { .. });
                let mut col = div().flex().flex_col().gap(px(m::SPACING)).child(StatusBar::new(fraction).label(title).trailing(amount));
                if let Some(v) = version {
                    col = col.child(StringView::new(format!("Version {v}, from Google's repository")).dim(true));
                }
                frame.child(col).child(div().flex_1()).child(button_row().child(Button::new("Cancel").enabled(!unpacking).on_click(cx.msg_with(|_: &ClickEvent| Msg::Stop))))
            }
        };
        // Return takes the default, Escape cancels, as an alert's.
        div()
            .size_full()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|a: &mut Self, e: &KeyDownEvent, cx| {
                if e.keystroke.modifiers.modified() {
                    return;
                }
                let offering = !matches!(a.state, State::Working(_));
                match e.keystroke.key.as_str() {
                    "enter" if offering => a.choose(1, cx),
                    "escape" if offering => a.choose(0, cx),
                    "escape" => a.stop(),
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .child(content)
    }
}

fn size_text(bytes: u64) -> String {
    let mb = bytes as f64 / 1_000_000.0;
    if mb >= 10.0 { format!("{mb:.0} MB") } else { format!("{mb:.1} MB") }
}

/// Chrome's arguments: `args`, told to draw with Wayland under Olo (left
/// to itself it goes by `XDG_SESSION_TYPE`, which a session needn't set,
/// and falls back to X11).
fn chrome_args(args: &[String]) -> Vec<String> {
    let mut out = Vec::with_capacity(args.len() + 2);
    if std::env::var_os("WAYLAND_DISPLAY").is_some() && !args.iter().any(|a| a.starts_with("--ozone-platform")) {
        out.push("--ozone-platform=wayland".to_owned());
    }
    // (An agent's Chrome isn't asked to be the default browser.)
    if on_screen() && !args.iter().any(|a| a == "--no-default-browser-check") {
        out.push("--no-default-browser-check".to_owned());
    }
    if on_screen() {
        out.extend(screen_features(args));
    } else {
        out.extend(args.iter().cloned());
    }
    out
}

/// On an agent screen, Chrome's What's New page kept away: it opened a tab
/// in front of the page an agent asked for (an agent's report, 2026-11-24).
/// Chrome heeds only its last `--disable-features`, so one given is added to.
fn screen_features(args: &[String]) -> Vec<String> {
    const OFF: &str = "ChromeWhatsNewUI";
    let mut out: Vec<String> = args.to_vec();
    match out.iter().rposition(|a| a.starts_with("--disable-features=")) {
        Some(i) if out[i].split('=').nth(1).is_some_and(|v| v.split(',').any(|f| f == OFF)) => {}
        Some(i) => out[i] = format!("{},{OFF}", out[i]),
        None => out.insert(0, format!("--disable-features={OFF}")),
    }
    out
}

/// Started on an agent screen (its profile starts ready: prefs.rs).
fn on_screen() -> bool {
    std::env::var_os("OLO_SCREEN").is_some_and(|s| !s.is_empty())
}

/// A token to bring Chrome's window forward with: a link opened from a
/// shell or an agent has no click to take one from, and without one
/// Chrome opens it in a window that may be on another workspace with
/// nothing to show it.
fn activation_token() -> Option<String> {
    // A fresh one, though the opener may have put its own in our
    // environment: that one is handed to a Chrome started here anyway, but
    // a Chrome running already got none (a link from an app that passes
    // its own token opened in a tab of a window that stayed behind), and
    // one inherited may be long spent. Else the opener's.
    olo_protocol::issue_activation_token(std::time::Duration::from_millis(500)).or_else(|| std::env::var("XDG_ACTIVATION_TOKEN").ok().filter(|t| !t.is_empty()))
}

fn chrome_command(chrome: &Path, args: &[String], token: Option<&str>) -> std::process::Command {
    let mut cmd = std::process::Command::new(chrome);
    cmd.args(chrome_args(args));
    // Its GPU process leaves a sleeping NVIDIA GPU asleep (loading
    // NVIDIA's drivers woke it, 2.4 s, and kept it awake: the displays'
    // GPU draws Chrome's pages).
    cmd.envs(olo_kit_base::gpu::asleep_env());
    if let Some(token) = token {
        cmd.env("XDG_ACTIVATION_TOKEN", token);
    }
    cmd
}

/// Profile folder `dir` made ready for `chrome`: Olo's defaults (an
/// agent screen's too) and Passwords in it (the extension and its host).
fn set_up_profile(chrome: &Path, dir: &Path) {
    prefs::apply(dir, on_screen());
    // Packaged Chrome's extension directory is immutable. Its extensions
    // must be registered by the package or the system configuration.
    if install::managed() {
        return;
    }
    if let (Ok(exe), Some(install)) = (std::env::current_exe(), chrome.parent().and_then(|d| d.canonicalize().ok()))
        && let Err(e) = extension::set_up(&install::root(), &install, dir, &exe)
    {
        eprintln!("olo-chrome: couldn't set up Passwords in Chrome: {e}");
    }
}

/// Start Chrome on its own (it outlives us), its profile set up first
/// (the first start after it's installed).
fn start_chrome(chrome: &Path, args: &[String]) {
    if let Some(dir) = prefs::user_data_dir(args) {
        set_up_profile(chrome, &dir);
    }
    let mut cmd = chrome_command(chrome, args, activation_token().as_deref());
    cmd.process_group(0);
    if let Err(e) = cmd.spawn() {
        tracing::warn!("couldn't start Chrome: {e}");
    }
}

/// `olo-chrome --olo-install`: Chrome downloaded from Google and put in
/// the home folder if it isn't there, with no window: each step a line
/// of JSON (`{"doing": "downloading", "fraction": 0.42}`), then
/// `{"chrome": VERSION, "was": true|false}` (was: there already) or
/// `{"error": WHY}` and status 1.
fn install_quietly() -> i32 {
    use std::io::Write as _;
    let say = |v: serde_json::Value| {
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, "{v}");
        let _ = out.flush();
    };
    if let Some(chrome) = install::installed() {
        let version = if install::managed() {
            match install::packaged_version(&chrome) {
                Ok(version) => Some(version),
                Err(error) => {
                    say(serde_json::json!({ "error": error }));
                    return 1;
                }
            }
        } else {
            install::current_version()
        };
        say(serde_json::json!({ "chrome": version, "was": true }));
        return 0;
    }
    let failed = std::cell::Cell::new(false);
    // (A line when what it does changes, and every twentieth of the download.)
    let last = std::cell::Cell::new((0u8, u64::MAX));
    install::install(&AtomicBool::new(false), &|p| match p {
        Progress::Looking => say(serde_json::json!({ "doing": "looking" })),
        Progress::Downloading { got, total, .. } => {
            let step = if total > 0 { got * 20 / total } else { 0 };
            if last.get() != (1, step) {
                last.set((1, step));
                say(serde_json::json!({ "doing": "downloading", "fraction": if total > 0 { (got as f64 / total as f64 * 100.0).round() / 100.0 } else { 0.0 } }));
            }
        }
        Progress::Unpacking { .. } => say(serde_json::json!({ "doing": "unpacking" })),
        Progress::Done(_) => say(serde_json::json!({ "chrome": install::current_version(), "was": false })),
        Progress::Failed(why) => {
            failed.set(true);
            say(serde_json::json!({ "error": why }));
        }
        Progress::Cancelled => failed.set(true),
    });
    i32::from(failed.get())
}

fn main() {
    olo_crash::install();
    // A session or install from before the rename (Tabula) carries on.
    olo_xdg::legacy::adopt();
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Chrome starting us as the Passwords extension's host.
    if args.first().is_some_and(|a| a.starts_with("chrome-extension://")) {
        return host::run();
    }
    // Chrome put here with no window to ask in (a Rex host's screens,
    // made ready before an agent first wants a page: `olo screen
    // install`): what it does, a line of JSON at a time.
    if args.first().map(String::as_str) == Some("--olo-install") {
        std::process::exit(install_quietly());
    }
    if install::managed() && args.first().map(String::as_str) == Some("--olo-update") {
        return;
    }
    if let Some(chrome) = install::installed() {
        // Its icons and entry (an install from before, or another place
        // this program now lives in).
        if !install::managed()
            && let Ok(exe) = std::env::current_exe()
            && !install::entry_is_current(&exe)
            && let Some(dir) = chrome.parent()
        {
            let _ = install::set_up(&dir.canonicalize().unwrap_or_else(|_| dir.to_owned()));
        }
        // Once a day, a newer Chrome is fetched in the background (it is
        // used from the next start on).
        if args.first().map(String::as_str) == Some("--olo-update") {
            install::update_quietly();
            return;
        }
        if install::update_due()
            && let Ok(exe) = std::env::current_exe()
        {
            let _ = std::process::Command::new(exe).arg("--olo-update").stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).process_group(0).spawn();
        }
        let dir = prefs::user_data_dir(&args);
        let mut args = args;
        // A Chrome running on the profile, with two windows or more: which
        // one opens the link is asked first (choose.rs).
        if let Some(dir) = &dir
            && let Some(link) = choose::link_of(&args).map(str::to_owned)
            && let Some(pid) = singleton::holder(dir)
        {
            let windows = choose::windows(Some(pid));
            // One browser window: the link goes to it, in a tab ("if there
            // is one existing chrome window it should always open in
            // that": Ben, 2026-11-18). Left to itself, a running Chrome
            // opens a handed-over link in the profile it used last, and
            // makes a window for it if that profile has none (one of its
            // windows was open, and has been closed): a second window,
            // with one there. So the window's own profile is asked to
            // open it (its extension, whichever profile that is), and the
            // window brought forward; failing that (no extension that can
            // be asked: a private window, an older extension), it's
            // Chrome's hand-over, as before. (Chrome's own record of
            // which profiles have windows, `Local State`, is written when
            // it suits Chrome: in the trial it named the profile whose
            // window had gone.)
            if let [only] = windows.as_slice()
                && choose::open_in_window(pid, &link, only, false)
            {
                choose::activate(only.id);
                return;
            }
            if windows.len() >= 2 {
                match choose::ask(Some(pid), &link, windows.clone()) {
                    choose::Choice::Cancel => return,
                    choose::Choice::NewWindow => args.insert(0, "--new-window".to_owned()),
                    choose::Choice::Window(id) => {
                        choose::bring_forward(id);
                        // (Its own profile's extension; an older extension,
                        // the one that answers for Chrome's process; with
                        // none, Chrome's hand-over below.)
                        if let Some(w) = windows.iter().find(|w| w.id == id)
                            && (choose::open_in_window(pid, &link, w, true) || choose::open_in_front(pid, &link, w))
                        {
                            return;
                        }
                    }
                }
            }
        }
        // (Taken after the asking: one from before would bring forward
        // what was in front then.)
        let token = activation_token();
        // A Chrome running on the profile: the link handed to it.
        if let Some(dir) = &dir {
            let argv: Vec<std::ffi::OsString> = std::iter::once(chrome.clone().into_os_string()).chain(chrome_args(&args).into_iter().map(Into::into)).collect();
            if singleton::hand_over(dir, &argv, token.as_deref()) {
                return;
            }
        }
        if let Some(dir) = dir {
            set_up_profile(&chrome, &dir);
        }
        let e = chrome_command(&chrome, &args, token.as_deref()).exec();
        eprintln!("olo-chrome: couldn't start {}: {e}", chrome.display());
        std::process::exit(1);
    }
    if instance::forward(APP_ID, &args) {
        return;
    }
    if install::managed() {
        olo_kit::run(APP_ID, |_| {
            olo_kit::widgets::open_app_alert("Google Chrome", "warning", install::NIXOS_MISSING, &["Close"], |_| olo_kit::quit());
        });
        return;
    }
    olo_kit::run(APP_ID, move |app| {
        instance::listen(APP_ID, olo_kit::proxy());
        let h = alert_height(OFFER, ALERT_WIDTH) + 8.0;
        let window = olo_kit::open_window(WindowOptions::new("Google Chrome", ALERT_WIDTH, h).min_size(ALERT_WIDTH, h), move |_| Installer {
            args,
            state: State::Offer,
            cancel: Arc::new(AtomicBool::new(false)),
            focus: FocusHandle::new(),
        });
        // (Launched again: the one there comes forward.)
        olo_kit::message_handler(app, move |message, _| {
            if message.is::<Launch>() {
                olo_kit::raise(Some(&window));
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// On a screen, What's New is turned off, added to the features a
    /// launch turns off already (Chrome heeds only the last such flag).
    #[test]
    fn a_screens_chrome_shows_no_whats_new() {
        let args = |a: &[&str]| a.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(screen_features(&args(&["https://example.com"])), args(&["--disable-features=ChromeWhatsNewUI", "https://example.com"]));
        assert_eq!(screen_features(&args(&["--disable-features=Translate", "x"])), args(&["--disable-features=Translate,ChromeWhatsNewUI", "x"]));
        assert_eq!(screen_features(&args(&["--disable-features=ChromeWhatsNewUI"])), args(&["--disable-features=ChromeWhatsNewUI"]));
    }
}
