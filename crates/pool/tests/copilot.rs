use std::sync::{Arc, Mutex};

use axum::{
    Router,
    body::Body,
    http::{HeaderMap, StatusCode},
    response::Response,
    routing::{get, post},
};
use olo_token_pool::{
    authority::Authority,
    gateway::Shared,
    intercept,
    model::{Account, Credential, Provider, Window, now},
    store::Saved,
    upstream::Upstreams,
};
use serde_json::json;

fn saved(token: &str) -> Saved {
    let mut saved = Saved::default();
    saved.accounts.push(Account::new("copilot-test".into(), "Copilot test".into(), Provider::Copilot));
    saved.credentials.insert("copilot-test".into(), Credential { access: token.into(), refresh: None, expires_at: None, account_id: None });
    saved
}

#[ignore = "live: isolated Token Pool gateway and HTTP providers"]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn desktop_ai_uses_copilot_without_a_codex_account() {
    let response = || async {
        Response::builder().header("content-type", "text/event-stream").body(Body::from(
            "data: {\"type\":\"response.output_text.delta\",\"delta\":\"{\\\"answer\\\":\\\"Sunny\\\"}\"}\n\n\
             data: {\"type\":\"response.completed\",\"response\":{\"status\":\"completed\",\"output\":[{\"type\":\"message\",\"content\":[{\"type\":\"output_text\",\"text\":\"{\\\"answer\\\":\\\"Sunny\\\"}\"}]}]}}\n\n"
        )).unwrap()
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let upstream = listener.local_addr().unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let app = Router::new().route("/responses", post(response)).route("/backend-api/codex/responses", post(response)).layer(axum::middleware::from_fn({
        let seen = seen.clone();
        move |req: axum::extract::Request, next: axum::middleware::Next| {
            let seen = seen.clone();
            async move {
                seen.lock().unwrap().push((req.uri().path().to_owned(), req.headers()["authorization"].to_str().unwrap().to_owned()));
                next.run(req).await
            }
        }
    }));
    let upstream_task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let ask = olo_ai::Ask {
        system: "Forecast".into(),
        content: vec![olo_ai::text_block("What is the weather?")],
        schema: json!({"type":"object","properties":{"answer":{"type":"string"}},"required":["answer"],"additionalProperties":false}),
        max_tokens: 100,
        history: vec![],
    };
    let body = olo_ai::openai_body(&Default::default(), &ask);
    for (codex, exhausted, enabled, expected) in [(false, false, true, Some("copilot")), (true, false, true, Some("codex")), (true, true, true, Some("copilot")), (false, false, false, None)] {
        let mut saved = saved("copilot");
        saved.accounts[0].enabled = enabled;
        if codex {
            let mut account = Account::new("codex".into(), "Codex".into(), Provider::Codex);
            if exhausted {
                account.windows.push(Window { name: "five_hour".into(), label: "5-hour".into(), used: 100.0, resets_at: Some(now() + 3600), models: vec![] });
            }
            saved.accounts.push(account);
            saved.credentials.insert("codex".into(), Credential { access: "codex".into(), refresh: None, expires_at: None, account_id: None });
        }
        let shared = Shared::new(saved, None, Upstreams::fake(&format!("http://{upstream}")), || {});
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let app = olo_token_pool::gateway::router(shared, addr.port());
        let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let client = reqwest::Client::new();
        let response = client.post(format!("http://{addr}/ai/v1/responses")).json(&body).send().await.unwrap();
        let status = response.status();
        let text = response.text().await.unwrap();
        if let Some(provider) = expected {
            assert_eq!(status, StatusCode::OK, "{text}");
            assert_eq!(olo_ai::openai_answer(&text).unwrap(), json!({"answer":"Sunny"}));
            let requests = seen.lock().unwrap();
            let (path, auth) = requests.last().unwrap();
            assert_eq!(auth, &format!("Bearer {provider}"));
            assert_eq!(path, if provider == "codex" { "/backend-api/codex/responses" } else { "/responses" });
        } else {
            assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{text}");
        }
        let denied = client.post(format!("http://{addr}/ai/v1/responses")).header("origin", "https://example.com").json(&body).send().await.unwrap();
        assert_eq!(denied.status(), StatusCode::FORBIDDEN);
        task.abort();
    }
    upstream_task.abort();
}

#[ignore = "live: isolated Token Pool proxy and HTTP provider"]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn copilot_routes_models_and_fails_over_without_changing_client_discovery() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let model_seen = seen.clone();
    let discovery_seen = seen.clone();
    let catalog = json!({"data": [
        {"id":"free-zero", "billing":{"token_prices":{"batch_size":0,"default":{"input_price":0,"output_price":0}}}},
        {"id":"not-free", "billing":{"token_prices":{"default":{"input_price":0,"output_price":1}}}}
    ]});
    let discovery_catalog = catalog.clone();
    let app = Router::new()
        .route(
            "/copilot_internal/user",
            get(|| async {
                axum::Json(json!({
                    "copilot_plan":"business", "endpoints":{"api":"https://api.business.githubcopilot.com"}
                }))
            }),
        )
        .route(
            "/models",
            get(move |h: HeaderMap| {
                discovery_seen.lock().unwrap().push(h["authorization"].to_str().unwrap().to_owned());
                let catalog = discovery_catalog.clone();
                async { axum::Json(catalog) }
            }),
        )
        .route(
            "/v1/messages",
            post(move |h: HeaderMap| {
                let auth = h["authorization"].to_str().unwrap().to_owned();
                model_seen.lock().unwrap().push(auth.clone());
                async move {
                    if auth == "Bearer exhausted" {
                        Response::builder()
                            .status(StatusCode::PAYMENT_REQUIRED)
                            .header("x-quota-snapshot-premium_interactions", "rem=0&rst=2099-01-01T00%3A00%3A00Z")
                            .body(Body::from(r#"{"error":{"message":"Premium allowance exhausted"}}"#))
                            .unwrap()
                    } else {
                        Response::builder()
                            .header("content-type", "text/event-stream")
                            .header("x-quota-snapshot-premium_interactions", "rem=75&rst=2099-01-01T00%3A00%3A00Z")
                            .body(Body::from(
                                "data: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":7}}}\n\ndata: {\"type\":\"message_delta\",\"usage\":{\"output_tokens\":3}}\n\n",
                            ))
                            .unwrap()
                    }
                }
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let upstream = listener.local_addr().unwrap();
    let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let mut saved = saved("exhausted");
    saved.accounts[0].windows = vec![Window { name: "premium_interactions".into(), label: "Monthly".into(), used: 0.0, resets_at: Some(now() + 3600), models: vec![] }];
    let mut next = Account::new("next".into(), "Next".into(), Provider::Copilot);
    next.windows = vec![Window { resets_at: Some(now() + 7200), ..saved.accounts[0].windows[0].clone() }];
    saved.accounts.push(next);
    saved.credentials.insert("next".into(), Credential { access: "available".into(), refresh: None, expires_at: None, account_id: None });
    let shared = Shared::new(saved, None, Upstreams::fake(&format!("http://{upstream}")), || {});
    let ca = Arc::new(Authority::ephemeral());
    let proxy = intercept::serve(shared.clone(), ca.clone(), 0, intercept::Who::Anyone).await.unwrap();
    let client = reqwest::Client::builder()
        .proxy(reqwest::Proxy::https(format!("http://{proxy}")).unwrap())
        .add_root_certificate(reqwest::Certificate::from_pem(ca.copilot_pem().unwrap().as_bytes()).unwrap())
        .build()
        .unwrap();
    let discovery = client.get("https://api.individual.githubcopilot.com/models").bearer_auth("client").send().await.unwrap();
    assert_eq!(discovery.status(), StatusCode::OK);
    assert_eq!(discovery.json::<serde_json::Value>().await.unwrap(), catalog);
    let r = client
        .post("https://api.individual.githubcopilot.com/v1/messages")
        .bearer_auth("client")
        .header("content-encoding", "gzip")
        .body({
            use std::io::Write;
            let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
            gzip.write_all(br#"{"model":"claude-sonnet-4.5","stream":true,"messages":[]}"#).unwrap();
            gzip.finish().unwrap()
        })
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    assert_eq!(r.headers()["x-olo-pool-account"], "Next");
    assert!(r.text().await.unwrap().contains("message_delta"));
    assert_eq!(*seen.lock().unwrap(), ["Bearer client", "Bearer exhausted", "Bearer available"]);
    assert_eq!(shared.snapshot().account("next").unwrap().windows[0].used, 25.0);
    {
        let mut pool = shared.pool.lock().unwrap();
        for account in &mut pool.saved.accounts {
            account.windows[0].used = 100.0;
        }
    }
    let free = client.post("https://api.individual.githubcopilot.com/v1/messages").bearer_auth("client").body(r#"{"model":"free-zero","messages":[]}"#).send().await.unwrap();
    assert_eq!(free.status(), StatusCode::OK, "zero-price models must work even when premium allowance is spent");
    assert!(free.headers().get("x-olo-pool-account").is_none());
    let _ = free.bytes().await.unwrap();
    assert_eq!(seen.lock().unwrap().last().unwrap(), "Bearer client");
    let paid = client.post("https://api.individual.githubcopilot.com/v1/messages").bearer_auth("client").body(r#"{"model":"not-free","messages":[]}"#).send().await.unwrap();
    assert!(!paid.status().is_success(), "nonzero output pricing must not bypass exhausted allowance");
    let unknown = client.post("https://api.individual.githubcopilot.com/v1/messages").bearer_auth("different-identity").body(r#"{"model":"free-zero","messages":[]}"#).send().await.unwrap();
    assert!(!unknown.status().is_success(), "free-model discovery belongs to its original account");
    for account in &mut shared.pool.lock().unwrap().saved.accounts {
        account.enabled = false;
    }
    let free = client.post("https://api.individual.githubcopilot.com/v1/messages").bearer_auth("client").body(r#"{"model":"free-zero","messages":[]}"#).send().await.unwrap();
    assert_eq!(free.status(), StatusCode::OK, "free models use the client's account even when the pool has no available account");
    let _ = free.bytes().await.unwrap();
    let paid = client.post("https://api.individual.githubcopilot.com/v1/messages").bearer_auth("client").body(r#"{"model":"not-free","messages":[]}"#).send().await.unwrap();
    assert_eq!(paid.status(), StatusCode::SERVICE_UNAVAILABLE);
    let credential = Credential { access: "test".into(), refresh: None, expires_at: None, account_id: None };
    assert!(
        olo_token_pool::upstream::usage(&reqwest::Client::new(), &Upstreams::fake(&format!("http://{upstream}")), Provider::Copilot, &credential, None).await.is_err(),
        "business accounts must not be routed to the personal API"
    );
    shared.set_paused(Provider::Copilot, true);
    let r = client.post("https://api.individual.githubcopilot.com/v1/messages").bearer_auth("own-sign-in").body("{}").send().await.unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    let _ = r.bytes().await.unwrap();
    assert_eq!(seen.lock().unwrap().last().unwrap(), "Bearer own-sign-in");
    task.abort();
}

/// Explicit opt-in only: OLO_COPILOT_CLI names an installed client. Uses
/// its existing login without changing it or the computer's pool settings.
#[cfg(feature = "desktop")]
#[ignore = "live: existing GitHub Copilot sign-in and a real model request"]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn installed_copilot_uses_an_isolated_pool() {
    olo_pqc::tls::install_default();
    let cli = std::env::var_os("OLO_COPILOT_CLI").expect("set OLO_COPILOT_CLI to explicitly opt in");
    let imported = olo_token_pool::import::this_computer(Provider::Copilot).found.unwrap();
    let dir = tempfile::Builder::new().prefix("olo-copilot-live-").tempdir_in("/var/tmp").unwrap();
    let ca = Arc::new(Authority::open_in(dir.path()).unwrap());
    let shared = Shared::new(saved(&imported.credential.access), None, Upstreams::default(), || {});
    let proxy = intercept::serve(shared.clone(), ca, 0, intercept::Who::Clients(olo_token_pool::peer::program)).await.unwrap();
    std::fs::write(dir.path().join("settings.json"), r#"{"disableAllHooks":true,"telemetry":false}"#).unwrap();
    std::fs::write(dir.path().join("mcp-config.json"), r#"{"mcpServers":{}}"#).unwrap();
    let child = tokio::process::Command::new(cli)
        .args(["--no-auto-update", "--disable-builtin-mcps", "--no-custom-instructions", "--available-tools", "--silent", "-p", "Reply with exactly OLO_COPILOT_OK. Do not use any tools."])
        .current_dir(dir.path())
        .env("COPILOT_HOME", dir.path())
        .env("COPILOT_PLUGIN_DIR_ONLY", "true")
        .env("COPILOT_GITHUB_TOKEN", &imported.credential.access)
        .env("HTTPS_PROXY", format!("http://{proxy}"))
        .env("NODE_EXTRA_CA_CERTS", dir.path().join("pool-copilot-ca.pem"))
        .kill_on_drop(true)
        .output();
    let result = tokio::time::timeout(std::time::Duration::from_secs(90), child).await.unwrap().unwrap();
    assert!(result.status.success(), "Copilot failed: {}", String::from_utf8_lossy(&result.stderr));
    assert_eq!(String::from_utf8_lossy(&result.stdout).trim(), "OLO_COPILOT_OK");
    let snapshot = shared.snapshot();
    assert!(snapshot.served.iter().any(|r| r.account_id == "copilot-test" && r.request.status == 200), "Copilot's request bypassed the pool");
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = olo_token_pool::gateway::router(shared, addr.port());
    let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let ask = olo_ai::Ask {
        system: "Reply with the requested JSON and do not use tools.".into(),
        content: vec![olo_ai::text_block("Set answer to OLO_AI_OK.")],
        schema: json!({"type":"object","properties":{"answer":{"type":"string"}},"required":["answer"],"additionalProperties":false}),
        max_tokens: 100,
        history: vec![],
    };
    let response = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(90))
        .build()
        .unwrap()
        .post(format!("http://{addr}/ai/v1/responses"))
        .header("user-agent", "olo-ai/test")
        .json(&olo_ai::openai_body(&Default::default(), &ask))
        .send()
        .await
        .unwrap();
    let status = response.status();
    let text = response.text().await.unwrap();
    assert_eq!(status, StatusCode::OK, "{text}");
    assert_eq!(olo_ai::openai_answer(&text).unwrap(), json!({"answer":"OLO_AI_OK"}));
    task.abort();
}
