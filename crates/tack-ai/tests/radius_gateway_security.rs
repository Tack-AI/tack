//! Radius credentials are issuer-bound: neither refresh nor access tokens may
//! cross from the gateway that issued them to another configured gateway.
#![allow(clippy::unwrap_used, unsafe_code, clippy::await_holding_lock)]

use std::ffi::OsString;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use tack_ai::oauth::providers::radius::assert_credential_gateway;
use tack_ai::oauth::{BrowserFlow, OAuthCredential, oauth_flow};
use tack_ai::{Context, InputKind, Model, ModelCost, StopReason, StreamOptions, provider_for};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

static ENV_LOCK: Mutex<()> = Mutex::new(());

struct EnvRestore(Option<OsString>);

impl Drop for EnvRestore {
    fn drop(&mut self) {
        match &self.0 {
            Some(value) => unsafe { std::env::set_var("RADIUS_GATEWAY_URL", value) },
            None => unsafe { std::env::remove_var("RADIUS_GATEWAY_URL") },
        }
    }
}

fn set_gateway(value: &str) -> EnvRestore {
    let previous = std::env::var_os("RADIUS_GATEWAY_URL");
    unsafe { std::env::set_var("RADIUS_GATEWAY_URL", value) };
    EnvRestore(previous)
}

async fn read_request(socket: &mut tokio::net::TcpStream) -> String {
    let mut bytes = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        let count = socket.read(&mut chunk).await.unwrap();
        if count == 0 {
            break;
        }
        bytes.extend_from_slice(&chunk[..count]);
        let request = String::from_utf8_lossy(&bytes);
        if let Some(head_end) = request.find("\r\n\r\n") {
            let content_length = request[..head_end]
                .lines()
                .find_map(|line| {
                    line.to_ascii_lowercase()
                        .strip_prefix("content-length:")
                        .and_then(|value| value.trim().parse::<usize>().ok())
                })
                .unwrap_or(0);
            if request.len() - head_end - 4 >= content_length {
                break;
            }
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// One token endpoint which records whether/how it was called.
async fn token_server(
    response: Value,
) -> (
    String,
    Arc<AtomicUsize>,
    Arc<Mutex<Vec<String>>>,
    JoinHandle<()>,
) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let calls = Arc::new(AtomicUsize::new(0));
    let requests = Arc::new(Mutex::new(Vec::new()));
    let server_calls = calls.clone();
    let server_requests = requests.clone();
    let handle = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        server_calls.fetch_add(1, Ordering::SeqCst);
        let request = read_request(&mut socket).await;
        server_requests.lock().unwrap().push(request);
        let body = response.to_string();
        let response = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        );
        socket.write_all(response.as_bytes()).await.unwrap();
    });
    (format!("http://{address}"), calls, requests, handle)
}

fn browser_flow() -> BrowserFlow {
    BrowserFlow {
        authorize_url: String::new(),
        redirect_uri: "http://127.0.0.1:1456/oauth/callback".to_string(),
        state: "state".to_string(),
        verifier: "verifier".to_string(),
        callback_port: 1456,
        callback_path: "/oauth/callback".to_string(),
    }
}

fn radius_model(base_url: &str) -> Model {
    Model {
        rank: None,
        label: None,
        id: "claude-test".to_string(),
        name: "Claude Test".to_string(),
        api: "tack-messages".to_string(),
        provider: "radius".to_string(),
        base_url: base_url.to_string(),
        reasoning: false,
        thinking_level_map: None,
        input: vec![InputKind::Text],
        cost: ModelCost::default(),
        context_window: 200_000,
        max_tokens: 8192,
        sampling_params: None,
        headers: None,
        compat: None,
    }
}

#[tokio::test]
async fn browser_login_records_the_canonical_issuing_origin() {
    let _lock = ENV_LOCK.lock().unwrap();
    let (gateway, _, requests, server) = token_server(json!({
        "access_token": "access-from-login",
        "refresh_token": "refresh-from-login",
        "expires_in": 3600,
        "scope": "gateway offline_access"
    }))
    .await;
    let _restore = set_gateway(&format!("{gateway}/"));

    let credential = oauth_flow("radius")
        .unwrap()
        .exchange_code(&reqwest::Client::new(), &browser_flow(), "code")
        .await
        .unwrap();
    server.await.unwrap();

    assert_eq!(credential.access, "access-from-login");
    assert_eq!(credential.extras["gateway"], json!(gateway));
    assert_eq!(credential.extras["scope"], json!("gateway offline_access"));
    let requests = requests.lock().unwrap();
    assert_eq!(requests.len(), 1);
    assert!(requests[0].starts_with("POST /v1/oauth/token "));
    assert!(requests[0].contains("grant_type=authorization_code"));
}

#[tokio::test]
async fn legacy_refresh_is_allowed_and_backfills_the_issuing_origin() {
    let _lock = ENV_LOCK.lock().unwrap();
    let (gateway, _, requests, server) = token_server(json!({
        "access_token": "new-access",
        "expires_in": 3600,
        "scope": "gateway offline_access"
    }))
    .await;
    // A path and trailing slash do not change the issuer origin.
    let _restore = set_gateway(&format!("{gateway}/tenant/"));
    let flow = oauth_flow("radius").unwrap();
    let mut legacy = OAuthCredential::new("old-access".into(), "old-refresh".into(), 0);
    legacy.extras.insert("custom".into(), json!("preserved"));

    // Unmarked credentials retain their old access-token behavior until the
    // first successful refresh binds them to an issuer.
    assert_eq!(flow.to_auth(&legacy).api_key.as_deref(), Some("old-access"));
    let fresh = flow
        .refresh(&reqwest::Client::new(), &legacy)
        .await
        .unwrap();
    server.await.unwrap();

    assert_eq!(fresh.access, "new-access");
    assert_eq!(fresh.refresh, "old-refresh");
    assert_eq!(fresh.extras["gateway"], json!(gateway));
    assert_eq!(fresh.extras["custom"], json!("preserved"));
    let requests = requests.lock().unwrap();
    assert_eq!(requests.len(), 1);
    assert!(requests[0].starts_with("POST /tenant/v1/oauth/token "));
    assert!(requests[0].contains("refresh_token=old-refresh"));
}

#[tokio::test]
async fn another_issuers_tokens_are_rejected_before_any_network_request() {
    let _lock = ENV_LOCK.lock().unwrap();
    let (gateway, calls, requests, server) = token_server(json!({
        "access_token": "must-not-be-used",
        "refresh_token": "must-not-be-used",
        "expires_in": 3600
    }))
    .await;
    let _restore = set_gateway(&gateway);
    let flow = oauth_flow("radius").unwrap();
    let mut credential = OAuthCredential::new("secret-access".into(), "secret-refresh".into(), 0);
    credential
        .extras
        .insert("gateway".into(), json!("https://other-radius.example"));

    let error = flow
        .refresh(&reqwest::Client::new(), &credential)
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("https://other-radius.example"), "{error}");
    assert!(error.contains("Sign in to Radius again"), "{error}");
    assert!(!error.contains("secret-access"));
    assert!(!error.contains("secret-refresh"));

    // The legacy infallible to_auth shape fails closed: it exposes no access
    // token, and the Radius provider surfaces the re-login error before even
    // gateway config discovery.
    let auth = flow.to_auth(&credential);
    assert_eq!(auth.api_key, None);
    assert!(auth.headers["x-tack-internal-oauth-error"].contains("Sign in to Radius again"));
    let model = radius_model(&gateway);
    let result = provider_for(&model)
        .unwrap()
        .complete(
            &model,
            &Context {
                messages: vec![tack_ai::Message::user("hello")],
                ..Default::default()
            },
            StreamOptions {
                api_key: auth.api_key,
                headers: auth.headers,
                ..Default::default()
            },
        )
        .await;
    assert_eq!(result.stop_reason, StopReason::Error);
    let error = result.error_message.unwrap_or_default();
    assert!(error.contains("Sign in to Radius again"), "{error}");
    assert!(!error.contains("secret-access"));
    assert!(!error.contains("secret-refresh"));
    assert_eq!(calls.load(Ordering::SeqCst), 0, "gateway was contacted");
    assert!(requests.lock().unwrap().is_empty());
    server.abort();
}

#[test]
fn issuer_comparison_uses_origin_not_spelling_or_path() {
    let mut credential = OAuthCredential::new("a".into(), "r".into(), 0);
    credential
        .extras
        .insert("gateway".into(), json!("https://radius.example"));
    assert_credential_gateway(&credential, "https://radius.example:443/tenant/").unwrap();
    let error = assert_credential_gateway(&credential, "http://radius.example/").unwrap_err();
    assert!(error.to_string().contains("Sign in to Radius again"));
}
