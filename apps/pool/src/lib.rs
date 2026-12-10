//! Token Pool's window and what it shows, as a library: the app's own
//! window (`olo-pool`: this computer's pool) and Olo Rex Client's window
//! of a host's pool are the same one ([`ui::PoolWindow`]), each acting on
//! its pool its own way ([`ui::Act`]).

pub mod aggregate;
pub mod browser;
pub mod host_builds;
pub mod manual;
pub mod remote;
pub mod sync;
pub mod ui;

use olo_token_pool::model::Provider;

pub const APP_ID: &str = "olo.pool";
/// What the pool serves, in the order the app shows it.
pub const PROVIDERS: [Provider; 3] = Provider::SERVED;

pub fn client_index(p: Provider) -> usize {
    PROVIDERS.iter().position(|&q| q == p).unwrap_or(0)
}

/// "14:05", or "Tue 14:05" beyond today.
pub fn clock(t: i64) -> String {
    use chrono::{Local, TimeZone};
    let Some(at) = Local.timestamp_opt(t, 0).single() else { return String::new() };
    if at.date_naive() == Local::now().date_naive() { at.format("%H:%M").to_string() } else { at.format("%a %H:%M").to_string() }
}

/// "2h 10m", "3d 4h", "45s".
pub fn span(secs: i64) -> String {
    let s = secs.max(0);
    match s {
        0..60 => format!("{s}s"),
        60..3600 => format!("{}m", s / 60),
        3600..86_400 => format!("{}h {}m", s / 3600, s % 3600 / 60),
        _ => format!("{}d {}h", s / 86_400, s % 86_400 / 3600),
    }
}

/// "340k", "1.2M".
pub fn tokens(n: u64) -> String {
    match n {
        0..1000 => n.to_string(),
        1000..1_000_000 => format!("{}k", n / 1000),
        _ => format!("{:.1}M", n as f64 / 1e6),
    }
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

pub fn plan_name(plan: &str) -> String {
    let mut c = plan.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect::<String>()).unwrap_or_default()
}

/// "850ms", "3.2s", "2m 5s".
pub fn duration(ms: u64) -> String {
    match ms {
        0..1000 => format!("{ms}ms"),
        1000..60_000 => format!("{:.1}s", ms as f64 / 1000.0),
        _ => format!("{}m {}s", ms / 60_000, ms % 60_000 / 1000),
    }
}
