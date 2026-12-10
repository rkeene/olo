//! What `oa pin` says when it can't tell what its daemon can do (request 109). Each verb that
//! asks the daemon's status first (`set --kind`, `kinds`, `kind`, `collapse --section`,
//! `answer --working`, `press --attach`, `source`), its status refused: the refusal's own code
//! and words, and nothing more asked. Before, a refused status read as a daemon with no kinds
//! of pin, and `oa pin set --kind` said "older than kinds of pin" of a daemon that has them.
//! A daemon one level older than a word of work (`oa pin answer --working`) is sent none: it
//! would keep the word as the press's answer. One that has it is sent it.

use std::io::{BufRead as _, Write as _};
use std::os::unix::net::UnixListener;
use std::process::Command;
use std::sync::mpsc;

use olo_armada_proto::{Request, ResponseData, RpcEnvelope, RpcReply};

#[path = "../src/test_dir.rs"]
mod test_dir;

/// How the stub daemon answers a request for its status.
#[derive(Clone, Copy)]
enum Status {
    /// Refused, in a code and words of its own.
    Refused,
    /// Answered, its pins at this level.
    At(u32),
}

const REFUSED_CODE: &str = "forbidden";
const REFUSED_WHY: &str = "this socket answers its agent’s processes alone";

/// A daemon at `sock` answering its status as `status` and every other request "ok", which
/// tells each request it is asked (its JSON line).
fn stub(sock: &std::path::Path, status: Status) -> mpsc::Receiver<String> {
    let listener = UnixListener::bind(sock).unwrap();
    let (told, heard) = mpsc::channel();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut line = String::new();
            if std::io::BufReader::new(&stream).read_line(&mut line).is_err() {
                continue;
            }
            let env: RpcEnvelope = serde_json::from_str(&line).unwrap();
            let reply = match (&env.request, status) {
                (Request::DaemonStatus, Status::Refused) => RpcReply::err(env.id, REFUSED_CODE, REFUSED_WHY),
                (Request::DaemonStatus, Status::At(pins)) => {
                    let status = serde_json::json!({
                        "version": "0.9", "protocol_version": 1, "pid": 1, "user": "dana", "home": "/home/dana", "uptime_secs": 1,
                        "trees": 1, "live_agents": 1, "connected_users": 0, "pins": pins, "pin_kinds": 9, "pin_sources": 1, "pin_attach": 1
                    });
                    RpcReply::ok(env.id, ResponseData::DaemonStatus(serde_json::from_value(status).unwrap()))
                }
                _ => RpcReply { id: env.id, ok: true, error: None, error_code: None, data: None },
            };
            let _ = told.send(line.trim_end().to_owned());
            let _ = (&stream).write_all(format!("{}\n", serde_json::to_string(&reply).unwrap()).as_bytes());
        }
    });
    heard
}

/// `oa ARGS` asking the daemon at `sock`, as a person's shell would: its exit code and what
/// it said on stderr.
fn oa(dir: &std::path::Path, sock: &std::path::Path, args: &[&str]) -> (Option<i32>, String) {
    let mut oa = Command::new(env!("CARGO_BIN_EXE_oa"));
    oa.args(args).env("HOME", dir.join("home")).env("OLO_ARMADA_STATE_DIR", dir.join("state")).env("OLO_ARMADA_SOCK", sock).env("XDG_RUNTIME_DIR", dir.join("rt"));
    for k in ["OLO_ARMADA_AGENT", "OLO_ARMADA_TREE", "OLO_ARMADA_SESSION", "XDG_STATE_HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME"] {
        oa.env_remove(k);
    }
    let out = oa.output().unwrap();
    (out.status.code(), String::from_utf8_lossy(&out.stderr).into_owned())
}

#[test]
fn a_refused_status_is_said_in_its_own_words_and_a_word_of_work_goes_only_to_a_daemon_that_has_it() {
    use std::os::unix::fs::DirBuilderExt as _;
    let dir = test_dir::TestDir::new("pin-status");
    for d in ["home", "state", "rt"] {
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir.join(d)).unwrap();
    }
    std::fs::write(dir.join("shot.png"), b"png").unwrap();
    let shot = format!("shot={}", dir.join("shot.png").display());

    // Refused: its own words, each verb; never "older", and nothing else asked.
    let sock = dir.join("refusing.sock");
    let heard = stub(&sock, Status::Refused);
    let verbs: [&[&str]; 7] = [
        &["pin", "set", "t", "release", "--kind", "progress", "--data", r#"{"steps":[]}"#],
        &["pin", "kinds"],
        &["pin", "kind", "decision"],
        &["pin", "collapse", "t", "release", "--section", "tests"],
        &["pin", "answer", "t", "release", "--working", "Building the release"],
        &["pin", "press", "t", "bug", "send", "--attach", &shot],
        &["pin", "source", "t", "release"],
    ];
    for args in verbs {
        let (code, said) = oa(&dir, &sock, args);
        let asked = || args.join(" ");
        assert_eq!(code, Some(1), "oa {}: said {said:?}", asked());
        assert!(said.contains(&format!("({REFUSED_CODE}): {REFUSED_WHY}")), "oa {}: not the refusal's words: {said:?}", asked());
        assert!(!said.contains("older"), "oa {}: a refusal said as an older daemon: {said:?}", asked());
        let told: Vec<String> = heard.try_iter().collect();
        assert!(told.len() == 1 && told[0].contains("daemon_status"), "oa {}: more than its status asked: {told:?}", asked());
    }

    // A word of work: refused in words by a daemon one level older, sent to one that has it.
    for (pins, sent) in [(olo_armada_proto::PINS_FEEDBACK - 1, false), (olo_armada_proto::PINS_FEEDBACK, true)] {
        let sock = dir.join(format!("at-{pins}.sock"));
        let heard = stub(&sock, Status::At(pins));
        let (code, said) = oa(&dir, &sock, &["pin", "answer", "t", "release", "--working", "Building the release", "--progress", "2/5"]);
        let told: Vec<String> = heard.try_iter().collect();
        let answers: Vec<&String> = told.iter().filter(|t| t.contains("pin_answer")).collect();
        if sent {
            assert_eq!(code, Some(0), "said {said:?}");
            assert!(answers.len() == 1 && answers[0].contains(r#""working":true"#) && answers[0].contains(r#""of":5"#), "{told:?}");
        } else {
            assert_eq!(code, Some(1), "said {said:?}");
            assert!(said.contains("older than a word of work on a press") && said.contains("Nothing was said"), "{said:?}");
            assert!(answers.is_empty(), "sent to a daemon older than it: {told:?}");
        }
    }
}
