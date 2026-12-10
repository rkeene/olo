//! What `oa wait` and `oa last` ask and answer (ARMADA-HOST-5): a lead waits for its agents
//! with the daemon, which holds the wait (no asking again and again) and answers once one of
//! them has news: its turn's end with its last words whole, a box it stands on, a call auto
//! mode refused it, its end. Each happening is given to a caller once, whichever of its
//! waits takes it, and what happened while nobody waited is given to the next wait.

use serde::{Deserialize, Serialize};

use crate::{AgentState, ApprovalBox, EventKind, QuestionBox, RefusedCall};

/// What a wait waits for (`oa wait --for`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WaitFor {
    /// A turn's end: at rest at its prompt, or done.
    Turn,
    /// Something for its lead or a person to answer: a box (an approval, a question), or a
    /// call auto mode's check refused it (the first of its turn).
    Asking,
    /// Its run ended, or it can't go on: its sign-in expired, its quota spent, its words
    /// filtered, its conversation not the one resumed.
    Exit,
    /// A kind a newer build waits for, read by this one as none.
    #[serde(other)]
    Unknown,
}

/// Every kind of event a wait gives, and what it is. A state's change is an `exit` only
/// where it moved into a state it can't go on from ([`WaitFor::of`]). (One list: a kind
/// that joins, ARMADA-HOST-19's agent cut off from the daemon, joins in one line here.)
pub const WAITED_KINDS: &[(EventKind, WaitFor)] = &[
    (EventKind::AgentIdle, WaitFor::Turn),
    (EventKind::AgentDone, WaitFor::Turn),
    (EventKind::ApprovalNeeded, WaitFor::Asking),
    (EventKind::QuestionNeeded, WaitFor::Asking),
    (EventKind::AutoModeRefused, WaitFor::Asking),
    (EventKind::DaemonNotice, WaitFor::Asking),
    (EventKind::AgentExited, WaitFor::Exit),
    (EventKind::ResumeMismatch, WaitFor::Exit),
    (EventKind::StateChanged, WaitFor::Exit),
];

/// The states an agent can't go on from by itself, as a state's change names them
/// (`AgentState`'s `kind`): a person's to mend.
const STUCK: &[&str] = &["auth_expired", "quota_exhausted", "content_filtered"];

impl WaitFor {
    /// What a wait gives when it names none (`--for any`).
    pub const ALL: [WaitFor; 3] = [WaitFor::Turn, WaitFor::Asking, WaitFor::Exit];

    pub fn as_str(self) -> &'static str {
        match self {
            WaitFor::Turn => "turn",
            WaitFor::Asking => "asking",
            WaitFor::Exit => "exit",
            WaitFor::Unknown => "unknown",
        }
    }

    /// `--for`'s words, comma-separated: `turn`, `asking`, `exit`, `any`.
    pub fn parse_list(said: &str) -> Result<Vec<WaitFor>, String> {
        let mut out = Vec::new();
        for word in said.split(',').map(str::trim).filter(|w| !w.is_empty()) {
            match word {
                "turn" => out.push(WaitFor::Turn),
                "asking" => out.push(WaitFor::Asking),
                "exit" => out.push(WaitFor::Exit),
                "any" => out.extend(WaitFor::ALL),
                other => return Err(format!("`--for {other}`: say turn, asking, exit or any")),
            }
        }
        out.sort_by_key(|w| *w as u8);
        out.dedup();
        Ok(out)
    }

    /// What event `kind` (with its `payload`) is to a wait, or none.
    pub fn of(kind: EventKind, payload: &serde_json::Value) -> Option<WaitFor> {
        let (_, what) = WAITED_KINDS.iter().find(|(k, _)| *k == kind)?;
        if kind == EventKind::StateChanged && !payload.get("kind").and_then(|k| k.as_str()).is_some_and(|k| STUCK.contains(&k)) {
            return None;
        }
        if kind == EventKind::DaemonNotice && payload.get("unknown_screen_hold").and_then(|v| v.as_bool()) != Some(true) {
            return None;
        }
        Some(*what)
    }

    /// The happenings an agent's state `now` stands on: what its latest such event is still
    /// so (at rest after its turn's end, on its box, ended).
    pub fn standing(now: &AgentState) -> Option<WaitFor> {
        match now {
            AgentState::Idle | AgentState::Done => Some(WaitFor::Turn),
            AgentState::WaitingApproval(_) | AgentState::WaitingQuestion(_) | AgentState::QueuedQuestion(_) => Some(WaitFor::Asking),
            AgentState::Exited { .. } | AgentState::AuthExpired { .. } | AgentState::QuotaExhausted { .. } | AgentState::ContentFiltered { .. } | AgentState::ResumeMismatch { .. } => {
                Some(WaitFor::Exit)
            }
            _ => None,
        }
    }
}

/// The most a wait is held for, in seconds (a day).
pub const WAIT_MAX_SECS: u64 = 86_400;
/// How long a wait is held where it says nothing (`oa wait` without `--timeout`).
pub const WAIT_DEFAULT_SECS: u64 = 600;
/// The most of a turn's last words kept and given whole, in characters: longer, they are
/// cut there, and that is said ([`Happening::words_cut`]).
pub const WORDS_MAX: usize = 262_144;

/// What a wait answers.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Waited {
    /// What happened, oldest first: every happening of the kinds asked since this caller
    /// was last given each agent's.
    pub happenings: Vec<Happening>,
    /// Nothing came within its time.
    #[serde(default)]
    pub timed_out: bool,
    /// More happened than one answer carries: the next wait gives the rest at once.
    #[serde(default)]
    pub more: bool,
    /// Why it ended with nothing before its time, in words (a newer wait of the same caller
    /// took its place).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<String>,
    /// The agents it waited on, by handle.
    #[serde(default)]
    pub waited_on: Vec<String>,
    /// On a timeout: those of them at rest with nothing new since this caller was given
    /// their last news, and since when. Does each owe work, or is an answer owed to it?
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub at_rest: Vec<AtRest>,
    /// A look (`--peek`): nothing was taken, and the next wait gives the same.
    #[serde(default)]
    pub peek: bool,
}

/// An agent at rest with nothing new for the caller ([`Waited::at_rest`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AtRest {
    pub handle: String,
    /// When it came to rest, ms since the epoch.
    pub since_ms: i64,
}

/// One happening of one agent, as a wait (or `oa last`) gives it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Happening {
    /// Its event's place in the tree's events (`oa watch --since`).
    pub seq: u64,
    /// When, ms since the epoch.
    pub ts: i64,
    pub handle: String,
    pub what: Option<WaitFor>,
    pub kind: Option<EventKind>,
    /// The event's own line; of `auto_mode_refused`, what was refused this turn and what
    /// its asker can do ([`crate::AutoModeRefused::told`]).
    pub summary: String,
    /// Its last words: a turn's whole, as its harness's own record gives them where it keeps
    /// one, up to [`WORDS_MAX`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub words: Option<String>,
    /// The words were cut: longer than [`WORDS_MAX`], or kept only as their first 4096
    /// characters (a turn told before this build kept them whole).
    #[serde(default)]
    pub words_cut: bool,
    /// Where the words were read from, as its event says: `record` (its harness's own record
    /// of its turns), or `screen` (its screen's last lines, 2,048 characters at most: Pi's and
    /// a command's always, and any harness's whose record had no words of the turn as it was
    /// told). None for a turn told by a daemon before this one said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub words_from: Option<String>,
    /// The words of a turn whose end was given before (`seq`), told again: its record wrote
    /// them after its screen had shown it at rest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub corrects: Option<u64>,
    /// The approval it asks, as its harness reported it: the tool, its input whole, the
    /// choices (`oa approve TREE HANDLE APPROVAL_ID CHOICE`), and where the words came from
    /// (`words_from`: `hook`, its harness's own word; `screen`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approval: Option<ApprovalBox>,
    /// The question it asks (`oa answer TREE HANDLE QUESTION_ID TEXT`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question: Option<QuestionBox>,
    /// The call auto mode's check refused it, as Claude Code said it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<RefusedCall>,
    /// Of a box: whether it stands still (none answered it since).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub still_standing: Option<bool>,
    /// Of an end: its program's exit code.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<i32>,
    /// Of a state it can't go on from: that state, with its detail.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub became: Option<AgentState>,
    /// Its state now, in a word or two.
    #[serde(default)]
    pub state_now: String,
    /// How many messages of the caller's to it are kept for it still, not yet given.
    #[serde(default)]
    pub kept_from_you: u32,
}
