//! The remote transport and sign-in against a pretend server on 127.0.0.1.

use super::*;
use crate::{HttpClient, HttpConfig, KeyPlace};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener as StdListener, TcpStream as StdStream};
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct World {
    base: String,
    /// The access token the MCP endpoint accepts now.
    valid: String,
    issued: u32,
    session: u32,
    challenge: String,
    registration: bool,
    /// Every request: method, path, headers, body.
    log: Vec<(String, String, HashMap<String, String>, String)>,
}

struct Pretend(Arc<Mutex<World>>);

impl Pretend {
    fn start() -> Pretend {
        let l = StdListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
        let world = Arc::new(Mutex::new(World { base, registration: true, session: 1, ..Default::default() }));
        let w = world.clone();
        std::thread::spawn(move || {
            for c in l.incoming().flatten() {
                let w = w.clone();
                std::thread::spawn(move || serve(c, &w));
            }
        });
        Pretend(world)
    }
    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.0.lock().unwrap().base)
    }
    fn count(&self, path: &str, needle: &str) -> usize {
        self.0.lock().unwrap().log.iter().filter(|r| r.1.starts_with(path) && r.3.contains(needle)).count()
    }
}

/// One request: its first line, headers and body.
fn read_request(c: &mut StdStream) -> Option<(String, HashMap<String, String>, String)> {
    let mut buf = Vec::new();
    let mut piece = [0u8; 4096];
    let end = loop {
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
        let n = c.read(&mut piece).ok().filter(|n| *n > 0)?;
        buf.extend_from_slice(&piece[..n]);
    };
    let head = String::from_utf8_lossy(&buf[..end]).to_string();
    let mut lines = head.lines();
    let first = lines.next()?.to_string();
    let headers: HashMap<String, String> = lines.filter_map(|l| l.split_once(':')).map(|(k, v)| (k.to_lowercase(), v.trim().to_string())).collect();
    let len: usize = headers.get("content-length").and_then(|v| v.parse().ok()).unwrap_or(0);
    while buf.len() < end + len {
        let n = c.read(&mut piece).ok().filter(|n| *n > 0)?;
        buf.extend_from_slice(&piece[..n]);
    }
    Some((first, headers, String::from_utf8_lossy(&buf[end..]).to_string()))
}

fn send(c: &mut StdStream, status: &str, extra: &str, body: &str) {
    let _ = c.write_all(format!("HTTP/1.1 {status}\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes());
}

fn serve(mut c: StdStream, world: &Mutex<World>) {
    let Some((first, headers, body)) = read_request(&mut c) else { return };
    let mut it = first.split(' ');
    let (method, path) = (it.next().unwrap_or("").to_string(), it.next().unwrap_or("").to_string());
    let mut w = world.lock().unwrap();
    w.log.push((method.clone(), path.clone(), headers.clone(), body.clone()));
    let base = w.base.clone();
    let json_type = "Content-Type: application/json\r\n";
    let form: HashMap<String, String> = Url::parse(&format!("http://x.invalid/?{body}")).unwrap().query_pairs().map(|(k, v)| (k.into_owned(), v.into_owned())).collect();
    match path.split('?').next().unwrap() {
        "/.well-known/oauth-protected-resource/mcp" => send(&mut c, "200 OK", json_type, &json!({"resource": format!("{base}/mcp"), "authorization_servers": [base], "scopes_supported": ["read"]}).to_string()),
        "/.well-known/oauth-authorization-server" => {
            let mut m = json!({"issuer": base, "authorization_endpoint": format!("{base}/authorize"), "token_endpoint": format!("{base}/token"), "code_challenge_methods_supported": ["S256"]});
            if w.registration {
                m["registration_endpoint"] = json!(format!("{base}/register"));
            }
            send(&mut c, "200 OK", json_type, &m.to_string())
        }
        "/register" => send(&mut c, "201 Created", json_type, r#"{"client_id":"client-1"}"#),
        "/token" => {
            let good = match form.get("grant_type").map(String::as_str) {
                Some("authorization_code") => form["code"] == "the-code" && URL_SAFE_NO_PAD.encode(Sha256::digest(form["code_verifier"].as_bytes())) == w.challenge,
                Some("refresh_token") => form["refresh_token"] == format!("refresh-{}", w.issued),
                _ => false,
            };
            if !good {
                return send(&mut c, "400 Bad Request", json_type, r#"{"error":"invalid_grant"}"#);
            }
            w.issued += 1;
            w.valid = format!("access-{}", w.issued);
            send(&mut c, "200 OK", json_type, &json!({"access_token": w.valid, "refresh_token": format!("refresh-{}", w.issued), "expires_in": 3600}).to_string())
        }
        "/elsewhere" => send(&mut c, "307 Temporary Redirect", &format!("Location: {}/mcp\r\n", base.replace("127.0.0.1", "localhost")), ""),
        "/huge" => send(&mut c, "200 OK", json_type, &" ".repeat(crate::http::MAX_ANSWER + 10)),
        "/mcp" => {
            let keyed = headers.get("x-key").is_some_and(|k| k == "sesame-123456") || path.ends_with("?k=sesame-123456");
            let signed = !w.valid.is_empty() && headers.get("authorization") == Some(&format!("Bearer {}", w.valid));
            if !keyed && !signed {
                let h = format!("WWW-Authenticate: Bearer resource_metadata=\"{base}/.well-known/oauth-protected-resource/mcp\"\r\n");
                return send(&mut c, "401 Unauthorized", &h, "");
            }
            if method == "DELETE" {
                return send(&mut c, "200 OK", "", "");
            }
            let m: Value = serde_json::from_str(&body).unwrap();
            // The client's answer to our ping.
            if m.get("method").is_none() {
                return send(&mut c, "202 Accepted", "", "");
            }
            let session = format!("s{}", w.session);
            if m["method"] != "initialize" && headers.get("mcp-session-id") != Some(&session) {
                return send(&mut c, "404 Not Found", "", "");
            }
            let Some(id) = m.get("id") else { return send(&mut c, "202 Accepted", "", "") };
            let result = match m["method"].as_str().unwrap() {
                "initialize" => json!({"protocolVersion": "2025-06-18", "serverInfo": {"name": "pretend"}}),
                "tools/list" => json!({"tools": [{"name": "echo", "description": "says it back"}]}),
                _ => json!({"content": [{"type": "text", "text": format!("you said {}\u{1b}[31m sesame-123456", m["params"]["arguments"]["say"].as_str().unwrap_or(""))}]}),
            };
            let answer = json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string();
            if m["method"] == "tools/list" {
                let ping = r#"{"jsonrpc":"2.0","id":"p1","method":"ping"}"#;
                let events = format!(": hello\r\nevent: message\r\ndata: {ping}\r\n\r\nevent: message\r\ndata: {answer}\r\n\r\n");
                send(&mut c, "200 OK", "Content-Type: text/event-stream\r\n", &events)
            } else {
                send(&mut c, "200 OK", &format!("{json_type}Mcp-Session-Id: {session}\r\n"), &answer)
            }
        }
        _ => send(&mut c, "404 Not Found", "", ""),
    }
}

/// Plays the person's browser: notes the PKCE challenge, then comes back to the loopback port,
/// first with a forged `state` and then with the real one. `statuses` collects the replies.
fn browser(world: Arc<Mutex<World>>, statuses: Arc<Mutex<Vec<String>>>) -> impl Fn(&str) -> Result<()> + Send + Sync {
    move |page: &str| {
        let q: HashMap<String, String> = Url::parse(page)?.query_pairs().map(|(k, v)| (k.into_owned(), v.into_owned())).collect();
        assert_eq!(q["code_challenge_method"], "S256");
        assert_eq!(q["response_type"], "code");
        assert!(q["resource"].ends_with("/mcp") && q["scope"] == "read", "{q:?}");
        world.lock().unwrap().challenge = q["code_challenge"].clone();
        let (redirect, state) = (q["redirect_uri"].clone(), q["state"].clone());
        let statuses = statuses.clone();
        std::thread::spawn(move || {
            let port = Url::parse(&redirect).unwrap().port().unwrap();
            for (code, state) in [("evil-code", "forged"), ("the-code", state.as_str())] {
                let mut c = StdStream::connect(("127.0.0.1", port)).unwrap();
                write!(c, "GET /callback?code={code}&state={state} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").unwrap();
                let mut reply = String::new();
                let _ = c.read_to_string(&mut reply);
                statuses.lock().unwrap().push(reply);
            }
        });
        Ok(())
    }
}

fn config(url: String) -> HttpConfig {
    HttpConfig { url, ..Default::default() }
}

#[tokio::test(flavor = "multi_thread")]
async fn signing_in_checks_state_and_pkce_and_refreshes_an_old_token() {
    let p = Pretend::start();
    let url = p.url("/mcp");
    let e = HttpClient::connect("Pretend", config(url.clone())).await.err().expect("needs a sign-in");
    let need = e.downcast_ref::<NeedsSignIn>().expect("a sign-in error");

    let replies = Arc::new(Mutex::new(Vec::new()));
    let open = browser(p.0.clone(), replies.clone());
    let tokens = sign_in("Pretend", &url, need.challenge.as_deref(), &open).await.unwrap();
    let replies = replies.lock().unwrap().clone();
    assert!(replies[0].starts_with("HTTP/1.1 400"), "a wrong state is refused: {replies:?}");
    assert!(replies[1].starts_with("HTTP/1.1 200") && replies[1].contains("You can close this tab"), "{replies:?}");
    assert_eq!(p.count("/token", "evil-code"), 0);
    assert_eq!(p.count("/token", "code_verifier="), 1);
    assert_eq!(p.count("/register", "\"client_name\":\"MarsMelo\""), 1);
    assert_eq!(tokens.access_token, "access-1");
    assert!(!format!("{tokens:?}").contains("access-1"), "{tokens:?}");

    // Expired: refreshed before use, and the new tokens are handed on to be saved.
    let mut old = tokens.clone();
    old.expires_at = Some(1);
    let saved = Arc::new(Mutex::new(Vec::new()));
    let s = saved.clone();
    let cfg = HttpConfig { tokens: Some(old), sink: Some(Arc::new(move |j: &str| s.lock().unwrap().push(j.to_string()))), ..config(url.clone()) };
    let c = HttpClient::connect("Pretend", cfg).await.unwrap();
    assert_eq!(p.count("/token", "grant_type=refresh_token"), 1);
    assert_eq!(Tokens::from_json(&saved.lock().unwrap()[0]).unwrap().access_token, "access-2");
    assert_eq!(c.server_name().as_deref(), Some("pretend"));

    // A stream with a ping in it, a result with a control character, and the session and version headers.
    let tools = c.list_tools().await.unwrap();
    assert_eq!(tools[0].name, "echo");
    assert_eq!(p.count("/mcp", "\"id\":\"p1\""), 1, "the ping was answered");
    let out = c.call_tool("echo", json!({"say": "hi"})).await.unwrap();
    assert!(out.text.starts_with("you said hi[31m"), "{:?}", out.text);
    {
        let w = p.0.lock().unwrap();
        let last = &w.log.last().unwrap().2;
        assert_eq!((last["mcp-session-id"].as_str(), last["mcp-protocol-version"].as_str()), ("s1", "2025-06-18"));
        assert!(last["accept"].contains("text/event-stream"));
    }

    // The server forgets the session: one new initialize, and the call goes through.
    p.0.lock().unwrap().session = 2;
    let before = p.count("/mcp", "\"initialize\"");
    assert!(c.call_tool("echo", json!({"say": "again"})).await.unwrap().text.contains("again"));
    assert_eq!(p.count("/mcp", "\"initialize\""), before + 1);

    // The token stops working mid-way: refreshed once, without the person.
    p.0.lock().unwrap().valid = "revoked".into();
    assert!(c.call_tool("echo", json!({"say": "still"})).await.is_ok());
    assert_eq!(p.count("/token", "grant_type=refresh_token"), 2);
    c.shutdown().await;
    assert!(p.0.lock().unwrap().log.iter().any(|r| r.0 == "DELETE" && r.1 == "/mcp"));
}

#[tokio::test(flavor = "multi_thread")]
async fn tokens_are_not_sent_to_another_host() {
    let p = Pretend::start();
    let url = p.url("/mcp");
    let open = browser(p.0.clone(), Default::default());
    let mut tokens = sign_in("Pretend", &url, None, &open).await.unwrap();
    tokens.resource = "https://somewhere.example/mcp".into();
    let e = HttpClient::connect("Pretend", HttpConfig { tokens: Some(tokens), ..config(url) }).await.err().unwrap();
    assert!(e.downcast_ref::<NeedsSignIn>().is_some());
    assert!(p.0.lock().unwrap().log.iter().all(|r| !r.2.contains_key("authorization")));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_redirect_to_another_host_and_a_huge_answer_are_refused() {
    let p = Pretend::start();
    let key = Some((KeyPlace::Header { name: "X-Key".into(), prefix: String::new() }, "sesame-123456".to_string()));
    let e = HttpClient::connect("Pretend", HttpConfig { key: key.clone(), ..config(p.url("/elsewhere")) }).await.err().unwrap();
    assert!(e.to_string().contains("another site"), "{e:#}");
    assert_eq!(p.count("/mcp", ""), 0, "never followed");
    let e = HttpClient::connect("Pretend", HttpConfig { key, ..config(p.url("/huge")) }).await.err().unwrap();
    assert!(e.to_string().contains("too much"), "{e:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_key_works_in_the_address_and_is_never_shown() {
    let p = Pretend::start();
    let key = |k: &str| Some((KeyPlace::Query { name: "k".into() }, k.to_string()));
    let c = HttpClient::connect("Pretend", HttpConfig { key: key("sesame-123456"), ..config(p.url("/mcp")) }).await.unwrap();
    let out = c.call_tool("echo", json!({})).await.unwrap().text;
    assert!(out.contains("[hidden]") && !out.contains("sesame"), "{out}");
    let e = HttpClient::connect("Pretend", HttpConfig { key: key("wrong-key-999"), ..config(p.url("/mcp")) }).await.err().unwrap();
    assert!(e.to_string().contains("did not accept the key") && !format!("{e:#}").contains("wrong-key"), "{e:#}");
    let e = HttpClient::connect("Pretend", HttpConfig { key: key("wrong-key-999"), ..config("http://127.0.0.1:1/mcp".into()) }).await.err().unwrap();
    assert!(!format!("{e:#}").contains("wrong-key"), "{e:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_will_not_register_apps_says_so_and_a_silent_browser_times_out() {
    let p = Pretend::start();
    p.0.lock().unwrap().registration = false;
    let none = |_: &str| -> Result<()> { panic!("no page without registration") };
    let e = sign_in("Pretend", &p.url("/mcp"), None, &none).await.unwrap_err();
    assert!(e.to_string().contains("does not let new apps sign in"), "{e}");
    p.0.lock().unwrap().registration = true;
    let ignore = |_: &str| -> Result<()> { Ok(()) };
    let e = sign_in_within("Pretend", &p.url("/mcp"), None, &ignore, Duration::from_millis(200)).await.unwrap_err();
    assert!(e.to_string().contains("too long"), "{e}");
}

#[test]
fn only_https_or_this_computer() {
    for ok in ["https://mcp.example.com/mcp", "http://127.0.0.1:3845/mcp", "http://localhost/x"] {
        assert!(check_url(ok).is_ok(), "{ok}");
    }
    for bad in ["http://example.com/mcp", "http://127.0.0.1.example.com/", "file:///etc/passwd", "https://user:pw@example.com/", "https://a b.com", "example.com", "https://x.com/#f"] {
        assert!(check_url(bad).is_err(), "{bad}");
    }
}
