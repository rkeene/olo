//! The real `olo-screen` binary built from this tree honours `OLO_SCREENS_STATE`, keeping
//! two agents' same-named screens (`same`) isolated from each other and from the account's
//! own screens folder (`$HOME/.local/state/olo/screens`).

use std::os::unix::fs::DirBuilderExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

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

fn seed_stopped(root: &Path, name: &str) {
    let dir = root.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("screen.json"), r#"{"width":1280,"height":800,"scale":1.0}"#).unwrap();
}

fn run_olo_screen(home: &Path, rt: &Path, screens_state: Option<&Path>, args: &[&str]) -> String {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_olo-screen"));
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

    run_olo_screen(&home, &rt_a, Some(&state_a), &["rename", "same", "Agent A"]);
    run_olo_screen(&home, &rt_b, Some(&state_b), &["rename", "same", "Agent B"]);

    let list_a: serde_json::Value = serde_json::from_str(&run_olo_screen(&home, &rt_a, Some(&state_a), &["list"])).unwrap();
    let list_b: serde_json::Value = serde_json::from_str(&run_olo_screen(&home, &rt_b, Some(&state_b), &["list"])).unwrap();
    let list_acct: serde_json::Value = serde_json::from_str(&run_olo_screen(&home, &rt_acct, None, &["list"])).unwrap();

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
