//! The real `olo-screen` binary built from this tree (`CARGO_BIN_EXE_olo-screen`) honours
//! `OLO_SCREENS_STATE`, keeping two agents' same-named screens (`same`) isolated from each
//! other and from the account's own screens folder (`$HOME/.local/state/olo/screens`) across
//! `rename`, `list`, and `stop`, and is recognised as isolating by `olo-armada-core`'s
//! `ScreenManager`.

use std::os::unix::fs::DirBuilderExt as _;
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Upper bound guarding wait loops against a hang (never a timing assertion).
const HANG_GUARD: Duration = Duration::from_secs(60);

struct ScratchDir(PathBuf);

impl ScratchDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("olo-screen-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Harmless `olo-session` stand-in (`sleep 600` invoked through a symlink named `olo-session`
/// in its own process group) representing a live screen session for `olo-screen list` and
/// `olo-screen stop` without needing a compositor.
struct FakeSession {
    child: Child,
}

impl FakeSession {
    fn spawn(session_bin: &Path, rt: &Path, screen_name: &str) -> Self {
        let mut cmd = Command::new(session_bin);
        cmd.arg("600")
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("XDG_RUNTIME_DIR", rt)
            .env("OLO_SCREEN", screen_name)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        // Own session/pgid so `olo-screen stop`'s `-pgid` cleanup only ever targets this child.
        // SAFETY: `setsid()` is async-signal-safe with no preconditions.
        unsafe {
            cmd.pre_exec(|| {
                if libc::setsid() < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        Self { child: cmd.spawn().expect("spawn fake olo-session") }
    }

    fn pid(&self) -> i32 {
        self.child.id() as i32
    }

    fn is_alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
}

impl Drop for FakeSession {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn seed_stopped(root: &Path, name: &str) {
    let dir = root.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("screen.json"), r#"{"width":1280,"height":800,"scale":1.0}"#).unwrap();
}

fn write_runtime_screen(rt: &Path, name: &str, pid: i32, started: u64) {
    let dir = rt.join("olo-screens");
    std::fs::create_dir_all(&dir).unwrap();
    let sock = rt.join(format!("{name}.sock"));
    let json = serde_json::json!({
        "name": name,
        "wayland_display": format!("wayland-{name}"),
        "olo_socket": sock,
        "pid": pid,
        "width": 1280,
        "height": 800,
        "scale": 1.0,
        "sound": false,
        "started": started,
    });
    std::fs::write(dir.join(format!("{name}.json")), serde_json::to_vec(&json).unwrap()).unwrap();
}

fn run_olo_screen(bin: &Path, home: &Path, rt: &Path, screens_state: Option<&Path>, args: &[&str]) -> String {
    let mut cmd = Command::new(bin);
    cmd.args(args)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home)
        .env("USER", "dana")
        .env("XDG_RUNTIME_DIR", rt)
        .stdin(Stdio::null());
    if let Some(state) = screens_state {
        cmd.env("OLO_SCREENS_STATE", state);
    }
    let out = cmd.output().unwrap();
    assert!(
        out.status.success(),
        "olo-screen {args:?} failed ({:?}): stdout={} stderr={}",
        out.status.code(),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn real_olo_screen_isolates_same_named_screens_by_olo_screens_state() {
    let bin = PathBuf::from(env!("CARGO_BIN_EXE_olo-screen"));
    let dir = ScratchDir::new("iso");
    let home = dir.0.join("home");
    let rt_acct = dir.0.join("rt-acct");
    let rt_a = dir.0.join("rt-a");
    let rt_b = dir.0.join("rt-b");
    let acct_state = home.join(".local/state/olo/screens");
    let state_a = dir.0.join("state-a");
    let state_b = dir.0.join("state-b");
    for d in [&home, &rt_acct, &rt_a, &rt_b, &acct_state, &state_a, &state_b] {
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(d).unwrap();
    }

    seed_stopped(&acct_state, "account-only");
    seed_stopped(&state_a, "same");
    seed_stopped(&state_b, "same");

    run_olo_screen(&bin, &home, &rt_a, Some(&state_a), &["rename", "same", "Agent A"]);
    run_olo_screen(&bin, &home, &rt_b, Some(&state_b), &["rename", "same", "Agent B"]);

    let list_a: serde_json::Value = serde_json::from_str(&run_olo_screen(&bin, &home, &rt_a, Some(&state_a), &["list"])).unwrap();
    let list_b: serde_json::Value = serde_json::from_str(&run_olo_screen(&bin, &home, &rt_b, Some(&state_b), &["list"])).unwrap();
    let list_acct: serde_json::Value = serde_json::from_str(&run_olo_screen(&bin, &home, &rt_acct, None, &["list"])).unwrap();

    let rows_a = list_a.as_array().unwrap();
    assert_eq!(rows_a.len(), 1, "agent A saw more than its own screen: {list_a}");
    assert_eq!(rows_a[0]["name"].as_str(), Some("same"));
    assert_eq!(rows_a[0]["title"].as_str(), Some("Agent A"));

    let rows_b = list_b.as_array().unwrap();
    assert_eq!(rows_b.len(), 1, "agent B saw more than its own screen: {list_b}");
    assert_eq!(rows_b[0]["name"].as_str(), Some("same"));
    assert_eq!(rows_b[0]["title"].as_str(), Some("Agent B"));

    let rows_acct = list_acct.as_array().unwrap();
    assert_eq!(rows_acct.len(), 1, "account folder saw an agent screen: {list_acct}");
    assert_eq!(rows_acct[0]["name"].as_str(), Some("account-only"));
    assert!(rows_acct[0].get("title").is_none_or(|v| v.is_null()));
}

#[test]
fn two_agents_with_real_olo_screen_keep_same_named_screens_apart_across_list_rename_and_stop() {
    let real_bin = PathBuf::from(env!("CARGO_BIN_EXE_olo-screen"));
    let dir = ScratchDir::new("two-agents");
    let home = dir.0.join("home");
    let state_dir = dir.0.join("armada-state");
    let desktop = home.join(".local/share/olo/desktop");
    let rt_acct = dir.0.join("rt-acct");
    let rt_a = dir.0.join("rt-a");
    let rt_b = dir.0.join("rt-b");
    let acct_state = home.join(".local/state/olo/screens");
    let state_a = dir.0.join("state-a");
    let state_b = dir.0.join("state-b");
    for d in [&home, &state_dir, &desktop.join("bin"), &desktop.join("share/olo"), &rt_acct, &rt_a, &rt_b, &acct_state, &state_a, &state_b] {
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(d).unwrap();
    }

    let installed_bin = desktop.join("bin/olo-screen");
    std::os::unix::fs::symlink(&real_bin, &installed_bin).unwrap();
    std::fs::write(desktop.join("share/olo/version"), "2026.12.10-testbuild\n").unwrap();

    // Verify the daemon's own ScreenManager probe recognises the real `olo-screen` binary
    // as supporting per-agent `OLO_SCREENS_STATE` isolation (never failing closed on current).
    let db = Arc::new(olo_armada_core::db::Db::open(state_dir.join("armada.db")).unwrap());
    let mgr = olo_armada_core::screens::ScreenManager::new(db, &home, rt_acct.clone());
    assert!(mgr.isolates_agent_screens(), "ScreenManager failed to recognise real olo-screen's OLO_SCREENS_STATE marker");
    assert!(mgr.bin_dir().is_some(), "ScreenManager withheld current desktop/bin from agent PATH");

    // Seed an account screen plus same-named screens (`same`) in two separate agent state folders.
    seed_stopped(&acct_state, "account-only");
    seed_stopped(&state_a, "same");
    seed_stopped(&state_b, "same");

    let session_bin = dir.0.join("olo-session");
    std::os::unix::fs::symlink("/bin/sleep", &session_bin).unwrap();
    let mut sess_a = FakeSession::spawn(&session_bin, &rt_a, "same");
    let mut sess_b = FakeSession::spawn(&session_bin, &rt_b, "same");
    write_runtime_screen(&rt_a, "same", sess_a.pid(), 1_796_900_001);
    write_runtime_screen(&rt_b, "same", sess_b.pid(), 1_796_900_002);

    run_olo_screen(&installed_bin, &home, &rt_a, Some(&state_a), &["rename", "same", "Agent A"]);
    run_olo_screen(&installed_bin, &home, &rt_b, Some(&state_b), &["rename", "same", "Agent B"]);

    let cli_a: serde_json::Value = serde_json::from_str(&run_olo_screen(&installed_bin, &home, &rt_a, Some(&state_a), &["list"])).unwrap();
    let cli_b: serde_json::Value = serde_json::from_str(&run_olo_screen(&installed_bin, &home, &rt_b, Some(&state_b), &["list"])).unwrap();
    let cli_acct: serde_json::Value = serde_json::from_str(&run_olo_screen(&installed_bin, &home, &rt_acct, None, &["list"])).unwrap();

    assert_eq!(cli_a.as_array().unwrap().len(), 1, "agent a saw leaked screens: {cli_a}");
    assert_eq!((cli_a[0]["name"].as_str(), cli_a[0]["state"].as_str(), cli_a[0]["title"].as_str()), (Some("same"), Some("running"), Some("Agent A")));
    assert_eq!(cli_b.as_array().unwrap().len(), 1, "agent b saw leaked screens: {cli_b}");
    assert_eq!((cli_b[0]["name"].as_str(), cli_b[0]["state"].as_str(), cli_b[0]["title"].as_str()), (Some("same"), Some("running"), Some("Agent B")));
    assert_eq!(cli_acct.as_array().unwrap().len(), 1, "account folder saw agent screens: {cli_acct}");
    assert_eq!((cli_acct[0]["name"].as_str(), cli_acct[0]["state"].as_str()), (Some("account-only"), Some("stopped")));

    // Stop agent a's `same` using the real `olo-screen stop same`: only a's session ends.
    run_olo_screen(&installed_bin, &home, &rt_a, Some(&state_a), &["stop", "same"]);
    let stopped_by = Instant::now() + HANG_GUARD;
    while sess_a.is_alive() && Instant::now() < stopped_by {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!sess_a.is_alive(), "agent a's olo-session was not stopped by real olo-screen stop");
    assert!(sess_b.is_alive(), "stopping agent a's `same` killed agent b's `same`");
    assert!(!rt_a.join("olo-screens/same.json").exists(), "agent a's runtime descriptor still exists after stop");
    assert!(rt_b.join("olo-screens/same.json").is_file(), "agent b's runtime descriptor disappeared");
    assert!(acct_state.join("account-only/screen.json").is_file(), "account-only was disturbed");

    let after_a: serde_json::Value = serde_json::from_str(&run_olo_screen(&installed_bin, &home, &rt_a, Some(&state_a), &["list"])).unwrap();
    let after_b: serde_json::Value = serde_json::from_str(&run_olo_screen(&installed_bin, &home, &rt_b, Some(&state_b), &["list"])).unwrap();
    assert_eq!((after_a[0]["name"].as_str(), after_a[0]["state"].as_str()), (Some("same"), Some("stopped")));
    assert_eq!((after_b[0]["name"].as_str(), after_b[0]["state"].as_str()), (Some("same"), Some("running")));
}
