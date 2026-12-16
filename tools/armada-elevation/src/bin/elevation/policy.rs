use std::ffi::CString;
use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{self, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;

use olo_armada_elevation_wire::{ACCOUNT, GROUP};
use serde_json::Value;

const SUDOERS: &str = "/etc/sudoers";
const DROP_IN: &str = "/etc/sudoers.d/olo-armada-elevation";
const PLUGIN: &str = "/usr/local/libexec/olo-armada/elevation-group.so";
const HEADING: &str = "# Olo Agent Armada temporary elevation (one run)";

pub fn install(end: i64, old_end: Option<i64>) -> io::Result<()> {
    let installation = OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open("/usr/local/libexec/olo-armada/.elevation-incoming/lock")?;
    if unsafe { libc::flock(installation.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Err(io::Error::other("an elevation installation is in progress"));
    }
    preflight(old_end)?;
    let rule = rule(end)?;
    let stage = Stage::new()?;
    let candidate = stage.0.join("sudoers");
    owned_file(&candidate, &rule)?;
    let full = stage.0.join("policy");
    owned_file(&full, &format!("@include {SUDOERS}\n@include {}\n", candidate.display()))?;
    for path in [&candidate, &full] {
        command("/usr/sbin/visudo")
            .arg("-cf")
            .arg(path)
            .output()
            .and_then(|output| if output.status.success() { Ok(()) } else { Err(io::Error::other(String::from_utf8_lossy(&output.stderr).trim().to_owned())) })?;
    }
    if fs::read_to_string(&candidate)? != rule {
        return Err(io::Error::other("the staged elevation policy changed"));
    }
    fs::rename(&candidate, DROP_IN)
}

fn preflight(old_end: Option<i64>) -> io::Result<()> {
    let plugin = fs::symlink_metadata(PLUGIN)?;
    if !plugin.is_file() || plugin.uid() != 0 || plugin.mode() & 0o022 != 0 {
        return Err(io::Error::other("the sudoers group library is not installed as a root-owned file"));
    }
    if let Some(end) = old_end {
        if fs::read_to_string(DROP_IN)? != rule(end)? {
            return Err(io::Error::other("the installed elevation policy changed"));
        }
    } else if Path::new(DROP_IN).symlink_metadata().is_ok() {
        return Err(io::Error::other("an elevation policy file already exists"));
    }
    if !fs::read_to_string(SUDOERS)?.lines().any(|line| matches!(line.trim(), "@includedir /etc/sudoers.d" | "#includedir /etc/sudoers.d")) {
        return Err(io::Error::other("the host must include /etc/sudoers.d from its sudoers file"));
    }
    let sources = fs::read_to_string("/etc/nsswitch.conf")?;
    if sources.lines().filter_map(|line| line.split('#').next()?.trim().strip_prefix("sudoers:")).any(|source| source.trim() != "files") {
        return Err(io::Error::other("Armada elevation requires a local sudoers policy"));
    }
    let plugins = fs::read_to_string("/etc/sudo.conf").or_else(|e| match e.kind() {
        io::ErrorKind::NotFound => Ok(String::new()),
        _ => Err(e),
    })?;
    for line in plugins.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut words = line.split_ascii_whitespace();
        match words.next() {
            Some("Plugin") if matches!(words.next(), Some("sudoers_policy" | "sudoers_io" | "sudoers_audit")) && words.next() == Some("sudoers.so") && words.next().is_none() => {}
            Some("Set" | "Debug") => {}
            _ => return Err(io::Error::other("the host uses a custom sudo plugin or plugin path")),
        }
    }
    let reserved = CString::new(format!(":{GROUP}")).map_err(io::Error::other)?;
    // Without a provider sudoers can fall through to checking a literal Unix group.
    if !unsafe { libc::getgrnam(reserved.as_ptr()) }.is_null() {
        return Err(io::Error::other("the Armada sudoers group name is already in use"));
    }
    let policy = export(&[])?;
    let mut own_settings = 0;
    if let Some(defaults) = policy.get("Defaults").and_then(Value::as_array) {
        for entry in defaults {
            for option in entry["Options"].as_array().into_iter().flatten() {
                if let Some(plugin) = option.get("group_plugin") {
                    if old_end.is_none() || plugin.as_str() != Some(PLUGIN) || entry["Binding"] != serde_json::json!([{ "username": ACCOUNT }]) {
                        return Err(conflicting_setting());
                    }
                    own_settings += 1;
                }
            }
        }
    }
    if own_settings != usize::from(old_end.is_some()) {
        return Err(conflicting_setting());
    }
    let matching = export(&["-e", "-M", "-m", &format!("user={ACCOUNT}")])?;
    if let Some(rules) = matching.get("User_Specs").and_then(Value::as_array)
        && rules.iter().any(|rule| old_end.is_none() || rule["User_List"] != serde_json::json!([{ "nonunixgroup": GROUP }]))
    {
        return Err(io::Error::other("the dedicated account already has a sudoers rule"));
    }
    Ok(())
}

fn export(options: &[&str]) -> io::Result<Value> {
    let export = command("/usr/bin/cvtsudoers").args(["-c", "/dev/null", "-i", "sudoers", "-f", "json"]).args(options).arg(SUDOERS).output()?;
    if !export.status.success() || !export.stderr.is_empty() {
        return Err(io::Error::other("cannot read the host's sudoers policy"));
    }
    Ok(serde_json::from_slice(&export.stdout)?)
}

fn conflicting_setting() -> io::Error {
    io::Error::other("the host already configures a sudoers group provider")
}

pub fn remove() -> io::Result<()> {
    match fs::read_to_string(DROP_IN) {
        Ok(text) if text.lines().next() == Some(HEADING) => fs::remove_file(DROP_IN),
        Ok(_) => Err(io::Error::other("the elevation policy file does not belong to Armada")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

fn rule(end: i64) -> io::Result<String> {
    let mut utc: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::gmtime_r(&end, &mut utc) }.is_null() {
        return Err(io::Error::other("invalid sudo expiration"));
    }
    let time = format!("{:04}{:02}{:02}{:02}{:02}{:02}Z", utc.tm_year + 1900, utc.tm_mon + 1, utc.tm_mday, utc.tm_hour, utc.tm_min, utc.tm_sec);
    Ok(format!("{HEADING}\nDefaults:{ACCOUNT} group_plugin={PLUGIN}\n%:{GROUP} ALL=(ALL:ALL) NOTAFTER={time} NOPASSWD: NOSETENV: ALL\n"))
}

fn command(path: &str) -> Command {
    let mut command = Command::new(path);
    command.env_clear().env("LC_ALL", "C");
    command
}

fn owned_file(path: &Path, text: &str) -> io::Result<()> {
    let mut file = OpenOptions::new().create_new(true).write(true).mode(0o440).open(path)?;
    file.write_all(text.as_bytes())?;
    file.set_permissions(fs::Permissions::from_mode(0o440))?;
    file.sync_all()
}

struct Stage(PathBuf);

impl Stage {
    fn new() -> io::Result<Self> {
        let path = PathBuf::from(format!("/etc/sudoers.d/.olo-armada-elevation-{}", std::process::id()));
        DirBuilder::new().mode(0o700).create(&path)?;
        Ok(Self(path))
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
