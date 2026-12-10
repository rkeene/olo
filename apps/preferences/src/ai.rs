//! AI: Olo's AI features, each on or off, with its model (OpenAI's,
//! through the Token Pool's Codex or Copilot accounts) and effort:
//! the command palette's /ask, the emoji picker's suggestions and
//! Weather's, Calendar's and Mail's assistants; and
//! the task agent's command and Claude Code's model and effort.

use olo_kit::SharedString;
use olo_protocol::{AI_EFFORTS, AI_MODELS, AiFeature, CLAUDE_MODELS, Settings, shortcuts};

use crate::form::Ui;

/// A box of the panel: a feature of Olo's, or of an app, that a model
/// does. An app's pane shows its own ([`ui_of`]): the same settings, where
/// the app's others are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Models,
    Ask,
    Emoji,
    Weather,
    Calendar,
    Mail,
    Screens,
    ClaudeCode,
}

/// What the Token Pool's accounts are spent on, as its pane shows it:
/// every box of the panel but Agent Screens' history, which spends
/// nothing (and with it the page was taller than the smallest screen
/// has room for, however its boxes were put in two columns: 782 and 824
/// points, the lint's, 2026-12-02).
pub const SPENT: &[Part] = &[Part::Models, Part::Ask, Part::Emoji, Part::ClaudeCode, Part::Weather, Part::Calendar, Part::Mail];

/// How many boxes a page has one under another: more go in two columns.
const COLUMN: usize = 4;

/// The size of a page of `parts` in an app's pane ([`ui_of`]): one
/// column, wide enough for a box's note to read in a few lines; or two,
/// narrower together than the panel's three (1092 points, which a pane's
/// sidebar beside them takes past the smallest screen's room), and as
/// tall as the taller of them is with the pool's seven boxes.
pub fn page_size(parts: &[Part]) -> (u32, u32) {
    if parts.len() > COLUMN { (900, 706) } else { (520, 240) }
}

pub fn ui(ui: &mut Ui) {
    // (Three columns, each a kind: what answers where you type (the
    // models, /ask, emoji); the apps' assistants (Weather, Calendar, Mail);
    // agents (their screens, Claude Code).)
    const COLUMNS: [&[Part]; 3] = [&[Part::Models, Part::Ask, Part::Emoji], &[Part::Weather, Part::Calendar, Part::Mail], &[Part::Screens, Part::ClaudeCode]];
    let columns = COLUMNS.into_iter().map(|parts| ui.collect(|ui| boxes(ui, parts, false))).collect();
    ui.add_columns_of(columns);
}

/// A page of the boxes `parts`, in an app's pane: one under another, or
/// in two columns where they are more than one holds, what Olo itself
/// does with a model beside the apps' assistants. One alone is the app's
/// own, and named for what it is there, not for the app (Mail's pane has
/// "Assistant", not a box called "Mail").
pub fn ui_of(ui: &mut Ui, parts: &[Part]) {
    if parts.len() > COLUMN {
        let (assistants, olo): (Vec<Part>, Vec<Part>) = parts.iter().partition(|part| matches!(part, Part::Weather | Part::Calendar | Part::Mail));
        let columns = vec![ui.collect(|ui| boxes(ui, &olo, false)), ui.collect(|ui| boxes(ui, &assistants, false))];
        ui.add_columns_of(columns);
    } else {
        boxes(ui, parts, parts.len() == 1);
    }
}

/// The boxes `parts`, one under another; `alone`, each named for what it
/// is in its app's own pane.
fn boxes(ui: &mut Ui, parts: &[Part], alone: bool) {
    let s = ui.s.clone();
    let named = |own: &'static str, there: &'static str| if alone { there } else { own };
    for part in parts {
        match part {
            Part::Models => ui.bbox("Models", |ui| {
                ui.note("AI features use OpenAI’s models through the Token Pool’s Codex or GitHub Copilot accounts.");
            }),
            Part::Ask => ui.bbox("Ask", |ui| {
                feature(ui, "ask", &s.ai.ask, "Answer questions in the command palette", |s| &mut s.ai.ask);
                ui.note("In the command palette, type /ask and a question: the answer shows there with code to copy (its number, then Return). Space asks a follow-up.");
            }),
            Part::Emoji => {
                let keys = shortcuts::by_id("emoji-picker").map(|i| shortcuts::keys_for(i, &s.keyboard.profile)).unwrap_or_default();
                let how = match keys.first() {
                    Some(k) => olo_kit::tr!("In the emoji picker ({}), describe what you want to say and press ⌘↩ for five emoji that say it.", k.label(s.keyboard.profile.platform)),
                    None => olo_kit::words::tr("In the emoji picker, describe what you want to say and press ⌘↩ for five emoji that say it.").into(),
                };
                ui.bbox("Emoji", |ui| {
                    feature(ui, "emoji", &s.ai.emoji, "Suggest emoji for a description", |s| &mut s.ai.emoji);
                    ui.note(how);
                });
            }
            Part::Weather => ui.bbox(named("Weather", "Assistant"), |ui| {
                feature(ui, "weather", &s.ai.weather, "Answer questions about the forecast", |s| &mut s.ai.weather);
                ui.note("Weather’s assistant is handed the whole forecast for the place you’re looking at, every layer hour by hour, to answer from.");
            }),
            Part::Calendar => ui.bbox(named("Calendar", "Assistant"), |ui| {
                feature(ui, "calendar", &s.ai.calendar, "Answer questions about your calendars", |s| &mut s.ai.calendar);
                ui.note("Calendar’s assistant is handed the events of the calendars you show. It can propose new events and changes; nothing is written until you approve it.");
            }),
            Part::Mail => ui.bbox(named("Mail", "Assistant"), |ui| {
                feature(ui, "mail", &s.ai.mail, "Answer questions about your mail", |s| &mut s.ai.mail);
                ui.note(
                    "Mail’s assistant is handed what’s kept of your accounts and the conversation open. It can draft replies and propose changes; nothing is sent or changed until you approve it.",
                );
            }),
            Part::Screens => ui.bbox(named("Agent Screens", "History"), |ui| {
                ui.note("Each agent screen keeps what was done on it and the frames it drew, to replay or export as a video. The oldest goes first.");
                let size = HISTORY_MB.iter().position(|&(mb, _)| mb == s.ai.screen_history_mb).unwrap_or(2);
                let sizes: Vec<SharedString> = HISTORY_MB.iter().map(|(_, n)| SharedString::from(*n)).collect();
                ui.menu("screen-history-size", sizes, size, |f| f.label("Keep up to:").divider(94.0), |s, i| s.ai.screen_history_mb = HISTORY_MB[i].0);
                let age = HISTORY_DAYS.iter().position(|&(d, _)| d == s.ai.screen_history_days).unwrap_or(2);
                let ages: Vec<SharedString> = HISTORY_DAYS.iter().map(|(_, n)| SharedString::from(*n)).collect();
                ui.menu("screen-history-age", ages, age, |f| f.label("For:").divider(94.0), |s, i| s.ai.screen_history_days = HISTORY_DAYS[i].0);
            }),
            // (Ben, 2026-11-08: "have the claude code model selectable in the
            // ai prefs, default to opus 5.5 on medium".)
            Part::ClaudeCode => ui.bbox("Agent", |ui| {
                ui.note("Leave the command empty to find Claude Code or GitHub Copilot on PATH. The model and thinking settings below apply to Claude Code.");
                let c = &s.ai.claude_code;
                ui.text("task-agent-command", &c.command, |f| f.name("Command"), |c| c.label("Command:").divider(70.0), |s, v| s.ai.claude_code.command = v);
                let models: Vec<SharedString> = CLAUDE_MODELS.iter().map(|(_, name)| SharedString::from(*name)).collect();
                let m = CLAUDE_MODELS.iter().position(|(id, _)| *id == c.model).unwrap_or(0);
                ui.menu("claude-code-model", models, m, |f| f.label("Model:").divider(70.0), |s, i| s.ai.claude_code.model = CLAUDE_MODELS[i].0.into());
                let efforts: Vec<SharedString> = AI_EFFORTS.iter().map(|(_, name)| SharedString::from(*name)).collect();
                let e = AI_EFFORTS.iter().position(|(id, _)| *id == c.effort).unwrap_or(1);
                ui.menu("claude-code-effort", efforts, e, |f| f.label("Thinking:").divider(70.0), |s, i| s.ai.claude_code.effort = AI_EFFORTS[i].0.into());
            }),
        }
    }
}

/// Put what `parts` show back to `from` (`panel::Page::reset`), and no
/// other feature's.
pub fn reset(parts: &[Part], settings: &mut Settings, from: &Settings) {
    let (a, f) = (&mut settings.ai, &from.ai);
    for part in parts {
        match part {
            Part::Models => {}
            Part::Ask => a.ask.clone_from(&f.ask),
            Part::Emoji => a.emoji.clone_from(&f.emoji),
            Part::Weather => a.weather.clone_from(&f.weather),
            Part::Calendar => a.calendar.clone_from(&f.calendar),
            Part::Mail => a.mail.clone_from(&f.mail),
            Part::Screens => (a.screen_history_mb, a.screen_history_days) = (f.screen_history_mb, f.screen_history_days),
            Part::ClaudeCode => a.claude_code.clone_from(&f.claude_code),
        }
    }
}

/// How much of each agent screen's history to keep, and for how long.
const HISTORY_MB: [(u32, &str); 5] = [(128, "128 MB a screen"), (256, "256 MB a screen"), (512, "512 MB a screen"), (1024, "1 GB a screen"), (2048, "2 GB a screen")];
const HISTORY_DAYS: [(u32, &str); 5] = [(1, "A day"), (7, "A week"), (30, "A month"), (90, "Three months"), (0, "For ever")];

/// A feature's switch, model and effort; `of` finds it in the settings.
fn feature(ui: &mut Ui, id: &str, f: &AiFeature, label: &str, of: fn(&mut Settings) -> &mut AiFeature) {
    ui.check(olo_kit::words::of_text(label), f.enabled, move |s, v| of(s).enabled = v);
    ui.enabled_if(f.enabled, |ui| {
        let models: Vec<SharedString> = AI_MODELS.iter().map(|(_, name)| SharedString::from(*name)).collect();
        let m = AI_MODELS.iter().position(|(id, _)| *id == f.model_id()).unwrap_or(0);
        ui.menu(&format!("{id}-model"), models, m, |f| f.label("Model:").divider(70.0), move |s, i| of(s).model = AI_MODELS[i].0.into());
        let efforts: Vec<SharedString> = AI_EFFORTS.iter().map(|(_, name)| SharedString::from(*name)).collect();
        let e = AI_EFFORTS.iter().position(|(id, _)| *id == f.effort).unwrap_or(1);
        ui.menu(&format!("{id}-effort"), efforts, e, |f| f.label("Thinking:").divider(70.0), move |s, i| of(s).effort = AI_EFFORTS[i].0.into());
    });
}
