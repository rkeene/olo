use std::fs;
use std::io;
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::fs::{MetadataExt, PermissionsExt};

use olo_armada_elevation_wire::{ACCOUNT, SOCKET_PATH, wire};

#[path = "elevation/policy.rs"]
mod policy;
#[path = "elevation/run.rs"]
mod run;

const LENGTHS: [i64; 5] = [5, 15, 60, 240, 1440];

fn main() -> std::process::ExitCode {
    match command(std::env::args().skip(1).collect()) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Armada elevation: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}

fn command(args: Vec<String>) -> io::Result<()> {
    let args = args.iter().map(String::as_str).collect::<Vec<_>>();
    let request = match args.as_slice() {
        ["serve"] if unsafe { libc::geteuid() } == 0 => return serve(),
        ["grant", pid, start, spawn, minutes, generation] if grant_fields(pid, start, spawn, minutes).is_some() && valid_generation(generation).is_some() => {
            format!("grant {pid} {start} {spawn} {minutes} {} {generation}", actor())
        }
        ["grant", pid, start, spawn, minutes] if grant_fields(pid, start, spawn, minutes).is_some() => {
            format!("grant {pid} {start} {spawn} {minutes} {} {}", actor(), generation()?)
        }
        ["end", generation] if generation.parse::<u64>().is_ok() => format!("end {generation} {}", actor()),
        ["status"] => "status".into(),
        ["sweep"] => "sweep".into(),
        #[cfg(feature = "proof-clock")]
        ["advance", seconds] if seconds.parse::<i64>().is_ok() => format!("advance {seconds}"),
        _ => return Err(io::Error::other("expected serve, grant PID START SPAWN MINUTES, end GENERATION, status or sweep")),
    };
    let mut response = [0; 512];
    let count = wire::management(request.as_bytes(), &mut response)?;
    let response = std::str::from_utf8(&response[..count]).map_err(io::Error::other)?;
    if let Some(status) = response.strip_prefix("ok ") {
        println!("{status}");
        Ok(())
    } else {
        Err(io::Error::other(response))
    }
}

fn actor() -> String {
    std::env::var("SUDO_USER").ok().filter(|value| valid_actor(value)).unwrap_or_else(|| "root".into())
}

fn valid_actor(value: &str) -> bool {
    !value.is_empty() && value.len() <= 64 && value.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
}

fn grant_fields(pid: &str, start: &str, spawn: &str, minutes: &str) -> Option<(i32, u64, u64, i64)> {
    let (pid, start, spawn, minutes) = (pid.parse().ok()?, start.parse().ok()?, spawn.parse().ok()?, minutes.parse().ok()?);
    (pid > 1 && start != 0 && spawn != 0 && LENGTHS.contains(&minutes)).then_some((pid, start, spawn, minutes))
}

fn serve() -> io::Result<()> {
    let directory = fs::symlink_metadata(wire::DIRECTORY)?;
    if !directory.is_dir() || directory.uid() != 0 || directory.mode() & 0o022 != 0 {
        return Err(io::Error::other("systemd must create the root-owned elevation runtime directory"));
    }
    policy::remove()?;
    match fs::symlink_metadata(SOCKET_PATH) {
        Ok(metadata) if metadata.uid() == 0 => fs::remove_file(SOCKET_PATH)?,
        Ok(_) => return Err(io::Error::other("the elevation socket is not owned by root")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let listener = wire::listen()?;
    fs::set_permissions(SOCKET_PATH, fs::Permissions::from_mode(0o666))?;
    let mut service = Service::new()?;
    notify_ready()?;
    loop {
        service.sweep()?;
        let mut watches = [libc::pollfd { fd: -1, events: libc::POLLIN, revents: 0 }; 5];
        watches[0].fd = listener.as_raw_fd();
        if let Some(lease) = &service.lease {
            watches[1].fd = lease.run.life.as_raw_fd();
            watches[2].fd = lease.boot_timer.as_raw_fd();
            watches[3].fd = lease.utc_timer.as_raw_fd();
            watches[4].fd = lease.run.daemon.as_raw_fd();
        }
        if let Err(error) = wire::result(unsafe { libc::poll(watches.as_mut_ptr(), watches.len() as _, -1) }) {
            if error.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(error);
        }
        // Drain timer notifications before rechecking the clocks. A wall-clock
        // adjustment can move the UTC clock back after its timer became ready.
        for timer in &watches[2..4] {
            if timer.revents & libc::POLLIN != 0 {
                let mut expirations = 0u64;
                unsafe {
                    libc::read(timer.fd, (&raw mut expirations).cast(), std::mem::size_of_val(&expirations));
                }
            }
        }
        service.sweep()?;
        if watches[0].revents & libc::POLLIN != 0 {
            let Ok(client) = wire::accept(&listener) else { continue };
            let mut message = [0; 256];
            if let Ok(size) = wire::read(&client, &mut message)
                && let Ok(message) = std::str::from_utf8(&message[..size])
            {
                if message == "check" {
                    let reply = if service.check(&client) { b"1" } else { b"0" };
                    let _ = wire::send(&client, reply);
                } else if message == "watch" {
                    if wire::peer(&client).is_ok_and(|peer| run::daemon_peer(&client, peer).unwrap_or(false)) {
                        service.observer = Some(client);
                        service.changed();
                    }
                } else {
                    let reply = match service.manage(&client, message) {
                        Ok(status) => format!("ok {status}"),
                        Err(error) => format!("{error}"),
                    };
                    let _ = wire::send(&client, reply.as_bytes());
                }
            }
        }
    }
}

fn notify_ready() -> io::Result<()> {
    use std::os::linux::net::SocketAddrExt;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::net::{SocketAddr, UnixDatagram};

    let Some(address) = std::env::var_os("NOTIFY_SOCKET") else { return Ok(()) };
    let address = match address.as_os_str().as_bytes().strip_prefix(b"@") {
        Some(name) => SocketAddr::from_abstract_name(name)?,
        None => SocketAddr::from_pathname(address)?,
    };
    UnixDatagram::unbound()?.send_to_addr(b"READY=1", &address)?;
    Ok(())
}

struct Service {
    lease: Option<Lease>,
    observer: Option<OwnedFd>,
    #[cfg(feature = "proof-clock")]
    clock: (i64, i64),
}

struct Lease {
    run: run::Run,
    generation: u64,
    end_boot: i64,
    end_utc: i64,
    boot_timer: OwnedFd,
    utc_timer: OwnedFd,
}

impl Service {
    fn new() -> io::Result<Self> {
        if !cfg!(feature = "proof-clock") {
            // Verify the clocks at startup, before opening any authorization.
            now(libc::CLOCK_BOOTTIME)?;
            now(libc::CLOCK_REALTIME)?;
        }
        Ok(Self {
            lease: None,
            observer: None,
            #[cfg(feature = "proof-clock")]
            clock: (now(libc::CLOCK_BOOTTIME)?, now(libc::CLOCK_REALTIME)?),
        })
    }

    fn boot_time(&self) -> io::Result<i64> {
        #[cfg(feature = "proof-clock")]
        return Ok(self.clock.0);
        #[cfg(not(feature = "proof-clock"))]
        now(libc::CLOCK_BOOTTIME)
    }

    fn utc_time(&self) -> io::Result<i64> {
        #[cfg(feature = "proof-clock")]
        return Ok(self.clock.1);
        #[cfg(not(feature = "proof-clock"))]
        now(libc::CLOCK_REALTIME)
    }

    fn check(&self, client: &OwnedFd) -> bool {
        self.lease.as_ref().is_some_and(|lease| self.end_reason(lease).ok() == Some(None) && lease.run.permits(client).unwrap_or(false) && self.end_reason(lease).ok() == Some(None))
    }

    fn end_reason(&self, lease: &Lease) -> io::Result<Option<&'static str>> {
        if !lease.run.is_live()? {
            return Ok(Some("run-ended"));
        }
        if self.boot_time()? >= lease.end_boot || self.utc_time()? >= lease.end_utc {
            return Ok(Some("expired"));
        }
        Ok(None)
    }

    fn sweep(&mut self) -> io::Result<()> {
        if let Some(lease) = &self.lease
            && let Some(reason) = self.end_reason(lease)?
        {
            self.end(reason, "system")?;
        }
        Ok(())
    }

    fn manage(&mut self, client: &OwnedFd, message: &str) -> io::Result<String> {
        let peer = wire::peer(client)?;
        let args = message.split_ascii_whitespace().collect::<Vec<_>>();
        let admin = peer.uid == 0;
        match args.as_slice() {
            ["grant", pid, start, spawn, minutes, actor, ticket] if admin && *actor != ACCOUNT && valid_actor(actor) => {
                let (pid, start, spawn, minutes) = grant_fields(pid, start, spawn, minutes).ok_or_else(|| io::Error::other("invalid live run identity or duration"))?;
                let ticket = valid_generation(ticket).ok_or_else(|| io::Error::other("invalid elevation ticket"))?;
                self.grant(run::Run::identify(pid, start, spawn)?, minutes, actor, ticket)?;
            }
            ["end", generation, actor] if admin && *actor != ACCOUNT && valid_actor(actor) => self.end_generation(generation, actor)?,
            ["end", generation, actor] if valid_actor(actor) && run::daemon_peer(client, peer)? => self.end_generation(generation, actor)?,
            ["status" | "sweep"] if admin || run::daemon_peer(client, peer)? => self.sweep()?,
            #[cfg(feature = "proof-clock")]
            ["advance", seconds] if admin => {
                let seconds = seconds.parse::<i64>().ok().filter(|seconds| (0..=86401).contains(seconds)).ok_or_else(|| io::Error::other("invalid proof time change"))?;
                self.clock.0 = self.clock.0.checked_add(seconds).ok_or_else(|| io::Error::other("proof clock range exceeded"))?;
                self.clock.1 = self.clock.1.checked_add(seconds).ok_or_else(|| io::Error::other("proof clock range exceeded"))?;
                self.sweep()?;
            }
            _ => return Err(io::Error::new(io::ErrorKind::PermissionDenied, "elevation requests require the host admin")),
        }
        Ok(self.status())
    }

    fn grant(&mut self, run: run::Run, minutes: i64, actor: &str, generation: u64) -> io::Result<()> {
        self.sweep()?;
        let old = self.lease.as_ref();
        if old.is_some_and(|old| (old.run.pid, old.run.start, old.run.spawn) != (run.pid, run.start, run.spawn)) {
            return Err(io::Error::other(format!("run {} already holds the elevation", old.map_or(0, |old| old.run.spawn))));
        }
        let end_boot = self.boot_time()? + minutes * 60;
        let end_utc = self.utc_time()? + minutes * 60;
        let boot_timer = timer(libc::CLOCK_BOOTTIME, end_boot)?;
        let utc_timer = timer(libc::CLOCK_REALTIME, end_utc)?;
        let old_end = old.map(|old| old.end_utc);
        policy::install(end_utc, old_end)?;
        self.lease = Some(Lease { run, generation, end_boot, end_utc, boot_timer, utc_timer });
        let spawn = self.lease.as_ref().map_or(0, |lease| lease.run.spawn);
        eprintln!("Armada elevation {generation} run={spawn} by={actor} previous_end={old_end:?} end={end_utc} minutes={minutes}");
        self.changed();
        self.sweep()
    }

    fn end_generation(&mut self, generation: &str, actor: &str) -> io::Result<()> {
        if !self.lease.as_ref().is_some_and(|lease| Some(lease.generation) == generation.parse().ok()) {
            return Err(io::Error::other("the elevation has changed"));
        }
        self.end("revoked", actor)
    }

    fn end(&mut self, reason: &str, actor: &str) -> io::Result<()> {
        if let Some(lease) = self.lease.take() {
            eprintln!("Armada elevation {} run={} ended={reason} by={actor} previous_end={}", lease.generation, lease.run.spawn, lease.end_utc);
        }
        let result = policy::remove();
        self.changed();
        result
    }

    fn changed(&mut self) {
        if self.observer.as_ref().is_some_and(|observer| wire::send(observer, b"changed").is_err()) {
            self.observer = None;
        }
    }

    fn status(&self) -> String {
        self.lease.as_ref().map_or_else(|| "inactive".into(), |lease| format!("active {} {} {}", lease.run.spawn, lease.generation, lease.end_utc))
    }
}

fn now(clock: libc::clockid_t) -> io::Result<i64> {
    let mut stamp = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    wire::result(unsafe { libc::clock_gettime(clock, &mut stamp) })?;
    Ok(stamp.tv_sec)
}

fn timer(clock: libc::clockid_t, end: i64) -> io::Result<OwnedFd> {
    let timer = wire::fd(unsafe { libc::timerfd_create(clock, libc::TFD_CLOEXEC | libc::TFD_NONBLOCK) })?;
    let end = if cfg!(feature = "proof-clock") { 0 } else { end };
    let time = libc::itimerspec { it_interval: libc::timespec { tv_sec: 0, tv_nsec: 0 }, it_value: libc::timespec { tv_sec: end, tv_nsec: 0 } };
    wire::result(unsafe { libc::timerfd_settime(timer.as_raw_fd(), libc::TFD_TIMER_ABSTIME, &time, std::ptr::null_mut()) })?;
    Ok(timer)
}

fn valid_generation(value: &str) -> Option<u64> {
    value.parse().ok().filter(|value| *value != 0)
}

fn generation() -> io::Result<u64> {
    let mut number = 0u64;
    let bytes = unsafe { libc::getrandom((&raw mut number).cast(), std::mem::size_of_val(&number), 0) };
    if bytes == std::mem::size_of_val(&number) as isize && number != 0 { Ok(number) } else { Err(io::Error::other("cannot make a new elevation generation")) }
}
