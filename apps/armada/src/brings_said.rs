//! What an agent's start found its own folder's settings bring that runs as the account (and
//! Codex's or Copilot's own settings), in the person's language: its start's line
//! (ARMADA-HOST-21). The same sentences as the daemon's (`FolderBrings::sentences`), each
//! here a literal of its own so every catalog has it.

use olo_armada_proto::{BRINGS_NAMED, BroughtKind as K, FolderBrings, UnreadWhy, Whose};
use olo_kit::words::{count, fill};

/// Names as a list says them: the first few, then "and N more".
fn names(all: Vec<String>) -> String {
    let shown = all.iter().take(BRINGS_NAMED).cloned().collect::<Vec<_>>().join(", ");
    match all.len().saturating_sub(BRINGS_NAMED) {
        0 => shown,
        more => olo_kit::tr!("{} and {} more", shown, more).to_owned(),
    }
}

/// Of `b`, `whose`'s of `kinds` (held off or not, where `held` says), by name.
fn listed(b: &FolderBrings, whose: Whose, kinds: &[olo_armada_proto::BroughtKind], held: Option<bool>) -> Vec<String> {
    b.of(whose, kinds).filter(|i| held.is_none_or(|h| i.held_off == h)).map(|i| b.name_of(i)).collect()
}

/// The row's word for it, folded: where a hook is brought and programs run, how many, and
/// whose settings run them. None where no hook is brought.
pub fn row_part(b: &FolderBrings) -> Option<String> {
    if !b.has_hooks() {
        return None;
    }
    let (folder, account) = (b.programs(Whose::Folder) as u64, b.programs(Whose::Account) as u64);
    Some(match (folder, account) {
        (0, 0) => return None,
        // (Short: after its state in a narrow row, the count must show; the agent tab says
        // them whole. "starting · Folder settings run 3…" lost it at 1×, and
        // "2 folder/account…" its noun.)
        (n, 0) => count(n, "1 folder program", "{n} folder programs"),
        (0, n) => count(n, "1 account program", "{n} account programs"),
        (f, a) => count(f + a, "1 program brought", "{n} programs brought"),
    })
}

/// Its sentences, the folder's then the account's.
pub fn sentences(b: &FolderBrings) -> Vec<String> {
    let mut said = Vec::new();
    let mut put = |list: Vec<String>, sentence: fn(u64) -> String| {
        if !list.is_empty() {
            let n = list.len() as u64;
            said.push(fill(&sentence(n), &[&names(list)]));
        }
    };
    put(listed(b, Whose::Folder, &[K::Hook, K::Helper], None), |n| count(n, "This folder’s settings run 1 program: {}", "This folder’s settings run {n} programs: {}"));
    put(listed(b, Whose::Folder, &[K::HookUrl], None), |n| count(n, "This folder’s settings send hooks to 1 host: {}", "This folder’s settings send hooks to {n} hosts: {}"));
    put(listed(b, Whose::Folder, &[K::McpServer], Some(true)), |n| {
        count(n, "This folder’s settings name 1 MCP server, held off at its start: {}", "This folder’s settings name {n} MCP servers, held off at its start: {}")
    });
    put(listed(b, Whose::Folder, &[K::McpServer], Some(false)), |n| count(n, "This folder’s settings start 1 MCP server: {}", "This folder’s settings start {n} MCP servers: {}"));
    put(listed(b, Whose::Folder, &[K::McpNamed], Some(false)), |n| count(n, "This folder’s .mcp.json names 1 MCP server: {}", "This folder’s .mcp.json names {n} MCP servers: {}"));
    put(listed(b, Whose::Folder, &[K::Plugin], Some(true)), |n| {
        count(n, "This folder’s settings turn on 1 plugin, held off at its start: {}", "This folder’s settings turn on {n} plugins, held off at its start: {}")
    });
    put(listed(b, Whose::Folder, &[K::Plugin], Some(false)), |n| count(n, "This folder’s settings turn on 1 plugin: {}", "This folder’s settings turn on {n} plugins: {}"));
    put(listed(b, Whose::Folder, &[K::Marketplace], None), |n| count(n, "This folder’s settings add 1 plugin marketplace: {}", "This folder’s settings add {n} plugin marketplaces: {}"));
    put(listed(b, Whose::Folder, &[K::ProviderEnv], None), |_| olo_kit::tr!("This folder’s settings change where it signs in or sends its requests: {}").to_owned());
    put(listed(b, Whose::Folder, &[K::Env], None), |n| count(n, "This folder’s settings set 1 environment variable: {}", "This folder’s settings set {n} environment variables: {}"));
    put(listed(b, Whose::Folder, &[K::InstructionsFile], None), |_| olo_kit::tr!("This folder’s settings replace Codex’s instructions with a file: {}").to_owned());
    if b.of(Whose::Folder, &[K::McpNamed]).any(|i| i.held_off) {
        said.push(olo_kit::tr!("Its folder’s MCP servers (.mcp.json): held off, with the account’s").to_owned());
    }
    let counted = |kind| u64::from(b.counted(Whose::Folder, kind));
    if counted(K::Allow) > 0 {
        said.push(count(counted(K::Allow), "This folder’s settings allow 1 kind of command unasked", "This folder’s settings allow {n} kinds of command unasked"));
    }
    if counted(K::Directories) > 0 {
        said.push(count(counted(K::Directories), "This folder’s settings give it 1 more folder", "This folder’s settings give it {n} more folders"));
    }
    if counted(K::Rules) > 0 {
        said.push(count(counted(K::Rules), "This folder has 1 Codex rules file", "This folder has {n} Codex rules files"));
    }
    if b.of(Whose::Folder, &[K::Bypass]).next().is_some() {
        said.push(olo_kit::tr!("This folder’s settings start it with no permission checks").to_owned());
    }
    if b.of(Whose::Folder, &[K::HooksOff]).next().is_some() {
        said.push(olo_kit::tr!("This folder’s settings turn every hook off, Olo Agent Armada’s too").to_owned());
    }
    if b.of(Whose::Folder, &[K::Instructions]).next().is_some() {
        said.push(olo_kit::tr!("Its folder’s developer instructions stand; Olo Agent Armada’s rules go with its first message").to_owned());
    }
    for u in &b.unread {
        let why = match (u.why, u.line) {
            (UnreadWhy::TooLarge, _) => olo_kit::tr!("too large; not read").to_owned(),
            (UnreadWhy::NotJson, Some(line)) => olo_kit::tr!("not JSON (line {})", line).to_owned(),
            (UnreadWhy::NotJson, None) => olo_kit::tr!("not JSON").to_owned(),
            (UnreadWhy::NotToml, Some(line)) => olo_kit::tr!("not TOML (line {})", line).to_owned(),
            (UnreadWhy::NotToml, None) => olo_kit::tr!("not TOML").to_owned(),
            (UnreadWhy::NotAFile, _) => olo_kit::tr!("not a regular file").to_owned(),
            (UnreadWhy::Unreadable | UnreadWhy::Unknown, _) => olo_kit::tr!("couldn’t be opened").to_owned(),
        };
        said.push(olo_kit::tr!("{} couldn’t be read: {}", u.file, why).to_owned());
    }
    let mut put = |list: Vec<String>, sentence: fn(u64) -> String| {
        if !list.is_empty() {
            let n = list.len() as u64;
            said.push(fill(&sentence(n), &[&names(list)]));
        }
    };
    put(listed(b, Whose::Account, &[K::Hook, K::Helper], None), |n| count(n, "The account’s own settings run 1 program: {}", "The account’s own settings run {n} programs: {}"));
    put(listed(b, Whose::Account, &[K::HookUrl], None), |n| count(n, "The account’s own settings send hooks to 1 host: {}", "The account’s own settings send hooks to {n} hosts: {}"));
    put(listed(b, Whose::Account, &[K::McpServer], Some(true)), |n| {
        count(n, "The account’s own settings name 1 MCP server, held off at its start: {}", "The account’s own settings name {n} MCP servers, held off at its start: {}")
    });
    put(listed(b, Whose::Account, &[K::McpServer], Some(false)), |n| count(n, "The account’s own settings name 1 MCP server: {}", "The account’s own settings name {n} MCP servers: {}"));
    put(listed(b, Whose::Account, &[K::Plugin], Some(true)), |n| {
        count(n, "The account’s own settings turn on 1 plugin, held off at its start: {}", "The account’s own settings turn on {n} plugins, held off at its start: {}")
    });
    put(listed(b, Whose::Account, &[K::Plugin], Some(false)), |n| count(n, "The account’s own settings turn on 1 plugin: {}", "The account’s own settings turn on {n} plugins: {}"));
    put(listed(b, Whose::Account, &[K::Marketplace], None), |n| count(n, "The account’s own settings add 1 plugin marketplace: {}", "The account’s own settings add {n} plugin marketplaces: {}"));
    put(listed(b, Whose::Account, &[K::ProviderEnv], None), |_| olo_kit::tr!("The account’s own settings change where it signs in or sends its requests: {}").to_owned());
    put(listed(b, Whose::Account, &[K::Env], None), |n| count(n, "The account’s own settings set 1 environment variable: {}", "The account’s own settings set {n} environment variables: {}"));
    if b.of(Whose::Account, &[K::HooksOff]).next().is_some() {
        said.push(olo_kit::tr!("The account’s own settings turn every hook off").to_owned());
    }
    if b.of(Whose::Account, &[K::Instructions]).next().is_some() {
        said.push(olo_kit::tr!("The account’s custom instructions apply").to_owned());
    }
    said
}

/// Why a Codex agent's run went without Olo Agent Armada's hooks, as its start's line says
/// it: the first sentence under its name.
pub fn unhooked(why: olo_armada_proto::CodexUnhooked) -> String {
    use olo_armada_proto::CodexUnhooked as U;
    let flag = "--dangerously-bypass-hook-trust";
    match why {
        U::NotSaid => olo_kit::tr!("Started without Olo Agent Armada’s hooks: its Codex didn’t say it takes {}, so its messages are typed and its boxes read from its screen", flag).to_owned(),
        U::Refused => olo_kit::tr!("Started without Olo Agent Armada’s hooks: its Codex refused {} as it started, so its messages are typed and its boxes read from its screen", flag).to_owned(),
        U::Unrun => olo_kit::tr!("Started without Olo Agent Armada’s hooks: its Codex couldn’t be run to ask whether it takes {}, so its messages are typed and its boxes read from its screen", flag).to_owned(),
        U::Other => olo_kit::tr!("Started without Olo Agent Armada’s hooks, so its messages are typed and its boxes read from its screen").to_owned(),
    }
}

/// What the agent tab's head says of its start, under its name: why a Codex run went without
/// Olo Agent Armada's hooks, then what its folder's settings (and the account's) bring that
/// runs as the account. Empty where there is nothing to say.
pub fn head(with: &olo_armada_proto::StartedWith) -> Vec<String> {
    let mut said: Vec<String> = with.codex_unhooked.map(unhooked).into_iter().collect();
    said.extend(with.brings.as_deref().map(sentences).unwrap_or_default());
    said
}
