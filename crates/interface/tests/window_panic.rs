//! A window goes with its thread. A view's handler that panics unwinds
//! the thread its window runs on (the window's looper), and the window
//! went no further: its surface stayed on the screen, dead to its close
//! box and Deskbar's Close, and the program's count of windows never fell,
//! so a program whose only window it was ran on with nothing that answered
//! (olo-armada's window, for 74 seconds, 2026-12-10). Now the window is
//! taken down as its thread unwinds: its surface goes, the count falls
//! once, the program's other windows answer, and a program whose last
//! window it was ends as it does when that window is closed.
//!
//! Each window says when its thread has ended (a thread-local's drop, the
//! last of what the thread held), and the test waits for that. Its own
//! test program: it starts the headless display, and has no crash
//! reporter (nothing is written outside the test).

use std::{cell::RefCell, sync::mpsc, time::Duration};

use olo_interface::{Cx, Element, IntoElement as _, Styled as _, View, WindowHandle, WindowSpec, div};

/// Long enough for what is waited for to happen many times over: reached,
/// it is a failure to end, never a measure.
const WAIT: Duration = Duration::from_secs(30);

/// What the test's views panic with (said nowhere: any other panic is).
const PANIC: &str = "a view's handler panicked (the window_panic test's own)";

enum Ask {
    Panic,
    Answer(mpsc::Sender<()>),
}

struct Note;

impl View for Note {
    type Message = Ask;

    fn body(&mut self, _: &mut Cx<Self>) -> Element {
        div().size_full().into_element()
    }

    fn message(&mut self, ask: Ask, _: &mut Cx<Self>) {
        match ask {
            Ask::Panic => panic!("{PANIC}"),
            Ask::Answer(answered) => {
                let _ = answered.send(());
            }
        }
    }
}

/// Said by a window's thread as it ends, after everything it held went.
struct Ended(&'static str, mpsc::Sender<&'static str>);

impl Drop for Ended {
    fn drop(&mut self) {
        let _ = self.1.send(self.0);
    }
}

thread_local! {
    static ENDS: RefCell<Option<Ended>> = const { RefCell::new(None) };
}

/// Whether a window takes a message and answers it.
fn answers(window: &WindowHandle<Note>) -> bool {
    let (tx, rx) = mpsc::channel();
    window.messenger().send(Ask::Answer(tx));
    rx.recv_timeout(WAIT).is_ok()
}

/// The windows the display holds a surface for.
fn on_display() -> Vec<olo_interface::WindowId> {
    olo_interface::take_frame_stats().into_iter().map(|w| w.id).collect()
}

#[test]
fn a_window_whose_thread_panics_goes_and_the_program_goes_on_with_the_rest() {
    // SAFETY: this program's only test, before it starts any thread.
    unsafe { std::env::set_var("OLO_HEADLESS", "1") };
    let said = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if info.payload_as_str() != Some(PANIC) {
            said(info)
        }
    }));
    let (ended_tx, ended) = mpsc::channel();
    let (opened_tx, opened) = mpsc::channel();
    let (gone_tx, gone) = mpsc::channel();
    std::thread::spawn(move || {
        olo_interface::run("olo.window-panic-test", move |_| {
            let open = |title: &'static str| {
                let ended = ended_tx.clone();
                olo_interface::open_window(WindowSpec::new(title, 240.0, 160.0), move |_| {
                    // (On the window's own thread.)
                    ENDS.with(|ends| *ends.borrow_mut() = Some(Ended(title, ended)));
                    Note
                })
            };
            let _ = opened_tx.send([open("Sam's notes"), open("Ana's list"), open("Jo's plan")]);
        });
        let _ = gone_tx.send(());
    });
    let [sam, ana, jo] = opened.recv_timeout(WAIT).expect("the program runs and opens its windows");
    for window in [&sam, &ana, &jo] {
        assert!(answers(window), "each window answers");
    }
    assert_eq!(olo_interface::window_count(), 3);

    // Sam's view panics in its handler: its window's thread unwinds, and
    // the window goes with it.
    sam.messenger().send(Ask::Panic);
    assert_eq!(ended.recv_timeout(WAIT), Ok("Sam's notes"), "the window's thread ends");
    assert_eq!(olo_interface::window_count(), 2, "the program's count of windows fell, once");
    let shown = on_display();
    assert!(!shown.contains(&sam.id()), "its surface is gone");
    assert!(shown.contains(&ana.id()) && shown.contains(&jo.id()), "the other windows' surfaces are there");
    assert!(answers(&ana) && answers(&jo), "the program's other windows answer");

    // Jo's is closed as any window is: the count falls once, never twice.
    jo.close();
    assert_eq!(ended.recv_timeout(WAIT), Ok("Jo's plan"), "a closed window's thread ends");
    assert_eq!(olo_interface::window_count(), 1, "a window closed is counted out once");
    assert!(answers(&ana), "the program runs on with its last window");

    // Ana's, the program's last window, panics: the program ends, as it
    // does when its last window is closed.
    ana.messenger().send(Ask::Panic);
    assert_eq!(ended.recv_timeout(WAIT), Ok("Ana's list"));
    gone.recv_timeout(WAIT).expect("the program ends with its last window");
    assert_eq!(olo_interface::window_count(), 0);
}
