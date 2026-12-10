//! GitHub.com Copilot CLI subscriptions. Authentication stays with GitHub:
//! model requests use the same GitHub token as the client's quota read.

use axum::http::HeaderMap;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    sync::Mutex,
};

use crate::model::Window;
use crate::upstream::{Rejection, retry_after, timestamp};

pub const HOST: &str = "api.individual.githubcopilot.com";

/// Discovery remains on the client's own sign-in. Keep only the models
/// GitHub explicitly prices at zero for that sign-in, never its token.
#[derive(Default)]
pub(crate) struct Catalog(Mutex<HashMap<[u8; 32], HashSet<String>>>);

impl Catalog {
    fn key(headers: &HeaderMap) -> Option<[u8; 32]> {
        Some(Sha256::digest(headers.get("authorization")?.as_bytes()).into())
    }

    pub fn remember(&self, headers: &HeaderMap, report: &Value) {
        let Some(key) = Self::key(headers) else { return };
        let Some(models) = report["data"].as_array() else { return };
        let free = models
            .iter()
            .filter(|model| {
                let billing = &model["billing"];
                if let Some(multiplier) = billing["multiplier"].as_f64() {
                    return multiplier == 0.0;
                }
                billing["token_prices"].as_object().is_some_and(|tiers| {
                    let prices: Vec<_> = tiers.values().filter_map(Value::as_object).flat_map(|tier| tier.iter()).filter(|(name, _)| name.ends_with("_price")).collect();
                    !prices.is_empty() && prices.iter().all(|(_, value)| value.as_f64() == Some(0.0))
                })
            })
            .filter_map(|m| m["id"].as_str().map(str::to_owned))
            .collect();
        let mut catalog = self.0.lock().unwrap();
        // Bound discovery state even when local clients change identities.
        if catalog.len() >= 32 && !catalog.contains_key(&key) {
            catalog.clear();
        }
        catalog.insert(key, free);
    }

    pub fn free_request(&self, headers: &HeaderMap, body: &[u8]) -> bool {
        let Some(key) = Self::key(headers) else { return false };
        let Ok(request) = serde_json::from_slice::<Value>(&crate::gateway::plain(headers, body)) else { return false };
        request["model"].as_str().is_some_and(|model| self.0.lock().unwrap().get(&key).is_some_and(|free| free.contains(model)))
    }
}

pub fn supported_usage(d: &Value) -> Result<(), String> {
    if d["endpoints"]["api"].as_str().map(|s| s.trim_end_matches('/')) != Some("https://api.individual.githubcopilot.com") || !d["copilot_plan"].as_str().is_some_and(|s| s.starts_with("individual_"))
    {
        return Err("The Token Pool currently supports personal GitHub.com Copilot subscriptions only.".into());
    }
    Ok(())
}

fn premium(remaining: f64, reset: Option<i64>) -> Option<Window> {
    remaining.is_finite().then(|| Window { name: "premium_interactions".into(), label: "Monthly".into(), used: (100.0 - remaining).clamp(0.0, 100.0), resets_at: reset, models: Vec::new() })
}

pub fn parse_usage(d: &Value) -> (Vec<Window>, Option<String>) {
    let quota = &d["quota_snapshots"]["premium_interactions"];
    let reset = timestamp(&d["quota_reset_date_utc"]).or_else(|| d["quota_reset_date"].as_str().and_then(|date| timestamp(&Value::String(format!("{date}T00:00:00Z")))));
    let remaining = if quota["unlimited"].as_bool() == Some(true) { Some(100.0) } else { quota["percent_remaining"].as_f64() };
    let plan = d["copilot_plan"].as_str().map(|plan| match plan.strip_prefix("individual_").unwrap_or(plan) {
        "pro_plus" => "pro+".to_owned(),
        name => name.to_owned(),
    });
    (remaining.and_then(|r| premium(r, reset)).into_iter().collect(), plan)
}

pub fn header_windows(h: &HeaderMap, status: u16, at: i64) -> (Vec<Window>, Option<Rejection>) {
    let raw = h.get("x-quota-snapshot-premium_interactions").and_then(|h| h.to_str().ok()).unwrap_or("");
    let field = |key| raw.split('&').filter_map(|s| s.split_once('=')).find_map(|(k, v)| (k == key).then_some(v));
    let reset = field("rst").and_then(|s| timestamp(&Value::String(s.replace("%3A", ":").replace("%3a", ":"))));
    let window = field("rem").and_then(|s| s.parse().ok()).and_then(|r| premium(r, reset));
    // A burst limit is not monthly exhaustion. Only move to another
    // account when GitHub's own quota snapshot says this one is spent.
    let rejection = window
        .as_ref()
        .filter(|w| matches!(status, 402 | 429) && w.used >= 100.0)
        .map(|w| Rejection { until: w.resets_at.filter(|&t| t > at).or_else(|| retry_after(h, at)).unwrap_or(at + 60), model_only: false });
    (window.into_iter().collect(), rejection)
}

/// A GitHub OAuth token has no locally known expiry or renewable grant.
pub fn credential(token: String) -> Result<crate::model::Credential, String> {
    let token = token.trim();
    if token.is_empty() || token.len() > (1 << 20) || token.chars().any(char::is_whitespace) {
        return Err("GitHub Copilot's saved token is empty or invalid. Sign in with copilot login, then try again.".into());
    }
    Ok(crate::model::Credential { access: token.to_owned(), refresh: None, expires_at: None, account_id: None })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::now;
    use serde_json::json;

    #[test]
    fn reads_monthly_allowance_from_github_and_live_responses() {
        let (windows, plan) = parse_usage(&json!({
            "copilot_plan": "individual_pro",
            "quota_reset_date": "2027-01-01",
            "quota_snapshots": {"premium_interactions": {"percent_remaining": 56.2, "unlimited": false}}
        }));
        assert_eq!(plan.as_deref(), Some("pro"));
        assert!((windows[0].used - 43.8).abs() < 0.001);
        assert_eq!(windows[0].resets_at, Some(1798761600));
        let mut h = HeaderMap::new();
        h.insert("x-quota-snapshot-premium_interactions", "rem=56.2&rst=2027-01-01T00%3A00%3A00Z&totRem=11255.0".parse().unwrap());
        let (live, rejection) = header_windows(&h, 200, now());
        assert_eq!(live, windows);
        assert!(rejection.is_none());
        assert!(header_windows(&h, 429, now()).1.is_none(), "a burst limit must not exhaust the month's quota");
        h.insert("x-quota-snapshot-premium_interactions", "rem=0&rst=2027-01-01T00%3A00%3A00Z".parse().unwrap());
        assert_eq!(header_windows(&h, 402, 100).1.unwrap().until, 1798761600);
        assert!(parse_usage(&json!({"quota_snapshots":{"premium_interactions":{"unlimited":true}}})).0[0].used == 0.0);
        assert!(parse_usage(&json!({})).0.is_empty());
    }
}
