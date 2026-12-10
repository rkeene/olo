use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
};

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        assert!(Path::new("/etc/NIXOS").exists(), "run these tests on NixOS");
        let mut random = [0; 8];
        getrandom::fill(&mut random).unwrap();
        let path = PathBuf::from(format!("/var/tmp/olo-chrome-nixos-{:016x}", u64::from_ne_bytes(random)));
        for dir in ["bin", "home", "data", "config", "runtime"] {
            fs::create_dir_all(path.join(dir)).unwrap();
        }
        Self(path)
    }

    fn chrome(&self, args: &[&str]) -> std::process::Output {
        Command::new(env!("CARGO_BIN_EXE_olo-chrome"))
            .args(args)
            .env("HOME", self.0.join("home"))
            .env("XDG_DATA_HOME", self.0.join("data"))
            .env("XDG_CONFIG_HOME", self.0.join("config"))
            .env("XDG_RUNTIME_DIR", self.0.join("runtime"))
            .env("PATH", self.0.join("bin"))
            .env("WAYLAND_DISPLAY", "wayland-nixos-test")
            .env_remove("OLO_SCREEN")
            .env_remove("XDG_ACTIVATION_TOKEN")
            .output()
            .unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
#[ignore = "live: NixOS packaged browser selection and launch"]
fn uses_the_nixos_browser_without_installing_or_updating_an_rpm() {
    let f = Fixture::new();
    let browser = f.0.join("bin/google-chrome-stable");
    // A package wrapper must be invoked as-is, with Olo's arguments.
    fs::write(&browser, "#!/bin/sh\nif [ \"$1\" = --version ]; then printf 'Google Chrome 158.0.0.1\\n'; else printf '%s\\n' \"$@\"; fi\n").unwrap();
    fs::set_permissions(&browser, fs::Permissions::from_mode(0o755)).unwrap();
    // A leftover private install must not override the packaged browser.
    fs::create_dir_all(f.0.join("data/olo/chrome/current")).unwrap();
    fs::write(f.0.join("data/olo/chrome/current/google-chrome"), "not a browser").unwrap();
    fs::set_permissions(f.0.join("data/olo/chrome/current/google-chrome"), fs::Permissions::from_mode(0o755)).unwrap();
    let installed = f.chrome(&["--olo-install"]);
    assert!(installed.status.success(), "{}", String::from_utf8_lossy(&installed.stderr));
    let installed: serde_json::Value = serde_json::from_slice(&installed.stdout).unwrap();
    assert_eq!(installed["chrome"], "158.0.0.1");
    assert_eq!(installed["was"], true);
    let launched = f.chrome(&["https://example.com/nixos"]);
    assert!(launched.status.success(), "{}", String::from_utf8_lossy(&launched.stderr));
    let args = String::from_utf8(launched.stdout).unwrap();
    assert!(args.contains("--ozone-platform=wayland\n"));
    assert!(args.contains("https://example.com/nixos\n"));
    assert!(f.chrome(&["--olo-update"]).status.success());
    assert!(!f.0.join("data/olo/chrome/.checked").exists());
    assert!(!f.0.join("data/olo/chrome/extension-key.der").exists());
    fs::rename(&browser, f.0.join("bin/google-chrome")).unwrap();
    assert!(f.chrome(&["--olo-install"]).status.success(), "the unversioned package launcher is supported too");
    fs::write(f.0.join("bin/google-chrome"), "#!/bin/sh\nexit 1\n").unwrap();
    let failed = f.chrome(&["--olo-install"]);
    assert!(!failed.status.success(), "a broken package must not report a successful install");
    assert!(serde_json::from_slice::<serde_json::Value>(&failed.stdout).unwrap()["error"].is_string());
}

#[test]
#[ignore = "live: NixOS missing package reports an error without downloading"]
fn a_missing_nixos_package_does_not_fall_back_to_the_rpm() {
    let f = Fixture::new();
    let output = f.chrome(&["--olo-install"]);
    assert!(!output.status.success());
    let error: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(error["error"].as_str().unwrap().contains("pkgs.google-chrome"));
    assert!(f.chrome(&["--olo-update"]).status.success());
    assert!(!f.0.join("data/olo/chrome").exists());
}
