use super::State;

fn rule(row: &str) -> bool {
    let row = row.trim();
    row.len() >= 4 && row.chars().all(|c| c == '─')
}

pub(super) fn field(screen: &str) -> Option<(usize, usize)> {
    let lines: Vec<_> = screen.lines().collect();
    field_lines(&lines)
}

pub(super) fn field_lines(lines: &[&str]) -> Option<(usize, usize)> {
    let mark = lines.iter().rposition(|line| line.trim_start().starts_with('❯'))?;
    let top = lines[..mark].iter().rposition(|line| !line.trim().is_empty())?;
    if !rule(lines[top]) {
        return None;
    }
    let bottom = mark + 1 + lines[mark + 1..].iter().position(|line| rule(line))?;
    let footer = &lines[bottom + 1..];
    if footer.iter().any(|line| rule(line) || line.contains("enter to select") || line.trim_start().starts_with('❯')) {
        return None;
    }
    footer.iter().any(|line| line.contains("/ commands") || line.contains("ctrl+c interrupt")).then_some((top, bottom))
}

pub(super) fn text(screen: &str) -> Option<String> {
    let (top, bottom) = field(screen)?;
    let lines: Vec<_> = screen.lines().collect();
    let mut rows = lines[top + 1..bottom].iter().map(|line| line.trim()).skip_while(|line| line.is_empty());
    let first = rows.next()?.strip_prefix('❯')?.trim_start();
    let text = std::iter::once(first).chain(rows).collect::<Vec<_>>().join("\n");
    Some(text.trim_end().to_owned())
}

pub(super) fn classify(screen: &str) -> State {
    let lines: Vec<_> = screen.lines().collect();
    if let Some((_, bottom)) = field(screen) {
        return if lines[bottom + 1..].iter().any(|line| line.contains("ctrl+c interrupt")) { State::Working } else { State::Idle };
    }
    let foot: Vec<_> = lines.iter().rev().map(|line| line.trim().trim_matches('│').trim()).filter(|line| !line.is_empty()).take(10).collect();
    if foot.iter().any(|line| line.contains("enter to select") || line.contains("enter to confirm")) && foot.iter().any(|line| line.starts_with('❯')) {
        State::Blocked
    } else if foot.iter().any(|line| line.contains("ctrl+c interrupt")) {
        State::Working
    } else {
        State::Idle
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Agent, at_prompt, field_empty, field_text, identify};

    #[test]
    fn copilot_prompt_work_and_drafts_are_distinguished_from_choosers() {
        let screen = |draft: &str, footer: &str| format!("Reply complete.\n────────────────────\n❯ {draft}\n────────────────────\n{footer}\n");
        let idle = screen("", "← open sidebar · Interactive · Manual Approval · / commands · ? help · tab next tab");
        assert_eq!(identify("copilot", "/opt/copilot", &["copilot".into()]), Some(Agent::Copilot));
        assert_eq!(identify("node", "/usr/bin/node", &["node".into(), "/usr/bin/copilot-cli".into()]), Some(Agent::Copilot));
        assert_eq!(crate::classify(Agent::Copilot, &idle), State::Idle);
        assert!(at_prompt(Agent::Copilot, &idle) && field_empty(Agent::Copilot, &idle));
        let draft = screen("please run /login\n  ctrl+c interrupt", "Interactive · Manual Approval · / commands · ? help");
        assert_eq!(crate::classify(Agent::Copilot, &draft), State::Idle);
        assert!(!field_empty(Agent::Copilot, &draft));
        assert_eq!(field_text(Agent::Copilot, &draft).as_deref(), Some("please run /login\nctrl+c interrupt"));
        let working = screen("", "● Working ctrl+c interrupt");
        assert_eq!(crate::classify(Agent::Copilot, &working), State::Working);
        assert_eq!(crate::classify(Agent::Copilot, "● Working ctrl+c interrupt"), State::Working);
        let trust = "╭────────────────────╮\n│ Confirm folder trust │\n│ Do you trust the files in this folder? │\n│ ❯ 1. Yes │\n│   2. Yes, and remember this folder for future sessions │\n│   3. No (Esc) │\n│ ↑/↓ to navigate · enter to select · esc to cancel │\n╰────────────────────╯";
        assert_eq!(crate::classify(Agent::Copilot, trust), State::Blocked);
        assert!(!at_prompt(Agent::Copilot, trust) && !field_empty(Agent::Copilot, trust));
        assert!(crate::approvable_for(Agent::Copilot, trust).is_none());
    }
}
