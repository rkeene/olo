//! The desktop authorizes with the host admin over SSH. The daemon attributes
//! the change to the person and follows the root service's confirmed state.
use olo_armada_proto::{CallerContext, DEFAULT_HOST_USER, ELEVATION_MINUTES, ElevationHolder, ElevationRun, ElevationView, InboxKind, Principal, Request, ResponseData, SERVICE_NAME, ServerPush, UserIdentity, now_ms};
use olo_sync::{Condvar, Mutex};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Duration;

use super::ArmadaEngine;

const META: &str = "agent_elevation";
const PREPARED_MS: i64 = 180_000;

type Refusal = (String, String);

#[derive(Clone, Serialize, Deserialize)]
struct Who {
    tree: String,
    handle: String,
    run: u64,
    generation: u64,
    minutes: u32,
    user: Option<UserIdentity>,
}

#[derive(Default, Serialize, Deserialize)]
struct Record {
    pending: Option<(i64, Who)>,
    active: Option<(i64, Who)>,
}

pub(crate) struct Elevation {
    supported: bool,
    record: Mutex<Record>,
    wake: Condvar,
}

impl Elevation {
    pub(crate) fn load(db: &crate::db::Db, account: &str) -> Self {
        let cgroup = std::fs::read_to_string("/proc/self/cgroup").unwrap_or_default();
        let system = format!("/system.slice/{SERVICE_NAME}");
        let supported = account == DEFAULT_HOST_USER && cgroup.lines().any(|line| line.split(':').nth(2) == Some(&system));
        let record = db.get_meta(META).ok().flatten().and_then(|value| serde_json::from_str(&value).ok()).unwrap_or_default();
        Self { supported, record: Mutex::new(record), wake: Condvar::new() }
    }

    pub(crate) fn supported(&self) -> bool {
        self.supported
    }

    pub(crate) fn holder(&self) -> Option<ElevationHolder> {
        let record = self.record.lock().unwrap_or_else(|e| e.into_inner());
        record.active.as_ref().map(|(_, run)| ElevationHolder { tree_id: run.tree.clone(), handle: run.handle.clone() })
    }

    pub(crate) fn view(&self, tree: &str, handle: &str, run: u64) -> Option<ElevationView> {
        let record = self.record.lock().unwrap_or_else(|e| e.into_inner());
        let (until, active) = record.active.as_ref()?;
        (active.tree == tree && active.handle == handle && active.run == run).then_some(ElevationView { until_epoch_secs: *until, generation: active.generation })
    }
}

impl ArmadaEngine {
    pub(crate) fn elevation_request(&self, caller: &CallerContext, request: Request) -> Result<ResponseData, Refusal> {
        if caller.principal != Principal::Operator {
            return Err(("elevate_is_a_persons".into(), "Only a person can change an agent’s elevation.".into()));
        }
        if !self.elevation.supported {
            return Err(("elevation_host".into(), "Set up the host with a dedicated Armada account and system service to use elevation.".into()));
        }
        match request {
            Request::ElevationPrepare { tree_id, handle, minutes } => self.elevation_prepare(caller, tree_id, handle, minutes),
            Request::ElevationFinish { generation, completed } => {
                let _end = self.elevation_end.lock().unwrap_or_else(|e| e.into_inner());
                self.elevation_refresh(None);
                let mut record = self.elevation.record.lock().unwrap_or_else(|e| e.into_inner());
                if record.active.as_ref().is_some_and(|(_, run)| run.generation == generation) {
                    return Ok(ResponseData::Ok);
                }
                if completed {
                    return Err(("elevation_unconfirmed".into(), "The host has not confirmed the elevation. Check the agent’s banner before using sudo.".into()));
                }
                if record.pending.as_ref().is_some_and(|(_, target)| target.generation == generation && target.user == caller.user) {
                    record.pending = None;
                    self.save_elevation(&record);
                }
                Ok(ResponseData::Ok)
            }
            Request::ElevationEnd { tree_id, handle, generation } => {
                {
                    let record = self.elevation.record.lock().unwrap_or_else(|e| e.into_inner());
                    if !record.active.as_ref().is_some_and(|(_, target)| target.generation == generation && target.tree == tree_id && target.handle == handle) {
                        return Err(("elevation_changed".into(), "The elevation changed. Open the agent and check its current elevation.".into()));
                    }
                }
                // Keep the root-confirmed transition and the requester's Activity actor together.
                let _end = self.elevation_end.lock().unwrap_or_else(|e| e.into_inner());
                exchange(&format!("end {generation} operator")).map_err(root_error)?;
                self.elevation_refresh(Some(caller));
                Ok(ResponseData::Ok)
            }
            _ => unreachable!(),
        }
    }

    fn elevation_prepare(&self, caller: &CallerContext, tree: String, handle: String, minutes: u32) -> Result<ResponseData, Refusal> {
        if !ELEVATION_MINUTES.contains(&minutes) {
            return Err(("elevation_length".into(), "Choose one of the five elevation lengths.".into()));
        }
        let agent = self.db.get_agent(&tree, &handle).map_err(|e| e.refusal())?;
        let session = self
            .ptys
            .get(&tree, &handle)
            .filter(|session| session.is_alive() && session.run != 0 && !agent.lineage.read_only_fork)
            .ok_or_else(|| ("elevation_run".into(), "Start the agent before elevating it.".into()))?;
        let start = init_start(session.pid).ok_or_else(|| ("elevation_run".into(), "This run cannot use sudo. Start a new run on an eligible host.".into()))?;
        let mut record = self.elevation.record.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, active)) = record.active.as_ref()
            && (active.tree != tree || active.handle != handle || active.run != session.run)
        {
            return Err(("elevation_occupied".into(), format!("End elevation for {}/{} before elevating another run.", active.tree, active.handle)));
        }
        let now = now_ms();
        if record.pending.as_ref().is_some_and(|(until, _)| *until > now) {
            return Err(("elevation_pending".into(), "An elevation request is already in progress.".into()));
        }
        let mut random = [0; 8];
        getrandom::fill(&mut random).map_err(root_error)?;
        let generation = u64::from_ne_bytes(random).max(1);
        record.pending = Some((now + PREPARED_MS, Who { tree, handle, run: session.run, generation, minutes, user: caller.user.clone() }));
        let serialized = serde_json::to_string(&*record).map_err(root_error)?;
        if let Err(error) = self.db.set_meta(META, Some(&serialized)) {
            record.pending = None;
            return Err(error.refusal());
        }
        self.elevation.wake.notify_all();
        Ok(ResponseData::ElevationRun(ElevationRun { pid: session.pid, start, run: session.run, generation, minutes }))
    }

    fn save_elevation(&self, record: &Record) {
        if let Ok(json) = serde_json::to_string(record)
            && let Err(error) = self.db.set_meta(META, Some(&json))
        {
            tracing::warn!(%error, "could not save the root elevation's activity record");
        }
    }

    pub fn start_elevation(self: &Arc<Self>) {
        if !self.elevation.supported {
            return;
        }
        let weak = Arc::downgrade(self);
        let _ = std::thread::Builder::new().name("armada-elevation".into()).spawn(move || {
            while let Some(engine) = weak.upgrade() {
                {
                    let mut record = engine.elevation.record.lock().unwrap_or_else(|e| e.into_inner());
                    if record.pending.as_ref().is_some_and(|(end, _)| *end < now_ms()) {
                        record.pending = None;
                        engine.save_elevation(&record);
                    }
                    if record.active.is_none() && record.pending.is_none() {
                        drop(engine.elevation.wake.wait(record).unwrap_or_else(|e| e.into_inner()));
                        continue;
                    }
                }
                match olo_armada_elevation_wire::wire::watch() {
                    Ok(observer) => {
                        while olo_armada_elevation_wire::wire::next_change(&observer).is_ok() {
                            let _end = engine.elevation_end.lock().unwrap_or_else(|e| e.into_inner());
                            engine.elevation_refresh(None);
                        }
                    }
                    Err(_) => {
                        let _end = engine.elevation_end.lock().unwrap_or_else(|e| e.into_inner());
                        engine.elevation_refresh(None);
                    }
                }
                std::thread::sleep(Duration::from_secs(1));
            }
        });
    }

    fn elevation_refresh(&self, ended_by: Option<&CallerContext>) {
        let actual = exchange("sweep").ok().and_then(|said| parse_status(&said));
        let mut record = self.elevation.record.lock().unwrap_or_else(|e| e.into_inner());
        let previous = record.active.clone();
        let mut event = None;
        match actual {
            Some(Some((run, generation, until))) => {
                if let Some((_, target)) = record.pending.as_ref().filter(|(_, target)| target.generation == generation && target.run == run) {
                    let target = target.clone();
                    record.pending = None;
                    event = Some((target.clone(), Some(until), previous.is_some()));
                    record.active = Some((until, target));
                } else if record.active.as_ref().is_some_and(|(_, active)| active.generation != generation || active.run != run)
                    && let Some((_, prior)) = record.active.take()
                {
                    event = Some((prior, None, false));
                }
            }
            Some(None) | None if matches!(actual, Some(None)) || previous.as_ref().is_some_and(|(until, _)| now_ms() / 1_000 >= *until) => {
                if let Some((_, target)) = record.active.take() {
                    event = Some((target, None, false));
                }
            }
            _ => {}
        }
        if event.is_some() {
            self.save_elevation(&record);
        }
        drop(record);
        if let Some((target, until, reset)) = event {
            self.elevation_notice(&target, until, reset, ended_by);
        }
    }

    fn elevation_notice(&self, target: &Who, until: Option<i64>, reset: bool, ended_by: Option<&CallerContext>) {
        let automatic = until.is_none() && ended_by.is_none();
        let saved = CallerContext { user: target.user.clone(), ..CallerContext::operator() };
        let mut actor = self.actor_of(ended_by.unwrap_or(&saved), None);
        if automatic {
            actor.person = Some("Olo Agent Armada".into());
            actor.known = None;
        }
        let time = until.map(|until| {
            let minutes = until.div_euclid(60).rem_euclid(1440);
            format!("{:02}:{:02} UTC", minutes / 60, minutes % 60)
        });
        let (action, line, notice) = match time {
            Some(time) if reset => (
                "reset",
                format!("reset {}’s elevation until {time}", target.handle),
                format!("Your sudo elevation now ends at {time}. Use it only for what the person explicitly authorized you to do."),
            ),
            Some(time) => (
                "granted",
                format!("elevated {} for {} minutes, until {time}", target.handle, target.minutes),
                format!("You can use sudo without a password until {time}. Use it only for what the person explicitly authorized you to do."),
            ),
            None => ("ended", format!("ended {}’s elevation", target.handle), "Your sudo elevation ended.".into()),
        };
        let payload = serde_json::json!({"elevation": action, "until": until, "minutes": target.minutes, "generation": target.generation});
        self.person_acted(&target.tree, &target.handle, &actor, None, &line, payload.clone());
        let _ = self.db.record_audit(if automatic { None } else { ended_by.unwrap_or(&saved).user.as_ref() }, "agent_elevation", &format!("{}/{}", target.tree, target.handle), payload);
        if self.ptys.get(&target.tree, &target.handle).is_some_and(|session| session.run == target.run && session.is_alive())
            && let Some(kept) = self.keep_own_words(&target.tree, &target.handle, &notice, InboxKind::Elevation)
        {
            self.give_own_words(kept);
        }
        if let Ok(ag) = self.db.get_agent(&target.tree, &target.handle) {
            self.broadcast(ServerPush::AgentUpdated(self.view_of(&ag)));
        }
    }
}

fn parse_status(said: &str) -> Option<Option<(u64, u64, i64)>> {
    let mut fields = said.split_ascii_whitespace();
    let active = match fields.next()? {
        "inactive" => None,
        "active" => Some((fields.next()?.parse().ok()?, fields.next()?.parse().ok()?, fields.next()?.parse().ok()?)),
        _ => return None,
    };
    fields.next().is_none().then_some(active)
}

fn init_start(pid: u32) -> Option<u64> {
    let status = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    if !status.lines().any(|line| line.strip_prefix("NoNewPrivs:").is_some_and(|s| s.trim() == "0")) {
        return None;
    }
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    stat.rsplit_once(')')?.1.split_ascii_whitespace().nth(19)?.parse().ok()
}

fn exchange(message: &str) -> std::io::Result<String> {
    let mut reply = [0; 512];
    let count = olo_armada_elevation_wire::wire::management(message.as_bytes(), &mut reply)?;
    let reply = String::from_utf8_lossy(&reply[..count]);
    reply.strip_prefix("ok ").map(str::to_owned).ok_or_else(|| std::io::Error::other(reply.into_owned()))
}

fn root_error(error: impl std::fmt::Display) -> Refusal {
    ("elevation_authority".into(), error.to_string())
}
