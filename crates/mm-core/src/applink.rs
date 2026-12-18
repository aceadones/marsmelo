//! The link between `marsmelo mcp` and the running Marsmelo app.
//!
//! The MCP server is a separate process (a coding agent starts it), but the things a person
//! looks at live in the app: the countdown pill with its Cancel and Confirm buttons, and the
//! overlay that draws highlights. This module is the small local channel between the two: a
//! Unix socket in Marsmelo's data folder (readable only by you), one JSON line per request.
//!
//! - `confirm` asks the app to show its pill and answers once the person decided. If the
//!   asking side goes away (a Stop, a closed pipe), the pill is taken down and nothing runs.
//! - `draw` and `clear` put shapes on the overlay, or wipe them.
//!
//! Without the app there is nobody to confirm, so [`SocketLink`] says so and risky steps are
//! refused rather than guessed.

use crate::agent::Emit;
use crate::events::Event;
use crate::Runtime;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
#[cfg(unix)]
use tokio::net::{UnixListener, UnixStream};
#[cfg(windows)]
use nosock::{UnixListener, UnixStream};

/// Windows has no Unix sockets. Until the app link gets a named-pipe version, these stand-ins never
/// connect and never listen, so every MCP step that needs a click in the app is refused ("the app is
/// not running") instead of going ahead without one. That is the safe way to fail.
#[cfg(windows)]
mod nosock {
    use std::io;
    use std::path::Path;
    use std::pin::Pin;
    use std::task::{Context, Poll};
    use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

    fn unsupported() -> io::Error {
        io::Error::new(io::ErrorKind::Unsupported, "the app link is not available on Windows yet")
    }

    pub struct UnixStream(());
    impl UnixStream {
        pub async fn connect(_path: impl AsRef<Path>) -> io::Result<UnixStream> {
            Err(unsupported())
        }
        pub fn into_split(self) -> (Half, Half) {
            (Half, Half)
        }
    }
    pub struct Half;
    impl AsyncRead for Half {
        fn poll_read(self: Pin<&mut Self>, _: &mut Context<'_>, _: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
            Poll::Ready(Err(unsupported()))
        }
    }
    impl AsyncWrite for Half {
        fn poll_write(self: Pin<&mut Self>, _: &mut Context<'_>, _: &[u8]) -> Poll<io::Result<usize>> {
            Poll::Ready(Err(unsupported()))
        }
        fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
            Poll::Ready(Err(unsupported()))
        }
        fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
            Poll::Ready(Err(unsupported()))
        }
    }
    impl AsyncRead for UnixStream {
        fn poll_read(self: Pin<&mut Self>, _: &mut Context<'_>, _: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
            Poll::Ready(Err(unsupported()))
        }
    }
    impl AsyncWrite for UnixStream {
        fn poll_write(self: Pin<&mut Self>, _: &mut Context<'_>, _: &[u8]) -> Poll<io::Result<usize>> {
            Poll::Ready(Err(unsupported()))
        }
        fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
            Poll::Ready(Err(unsupported()))
        }
        fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
            Poll::Ready(Err(unsupported()))
        }
    }

    pub struct UnixListener(());
    impl UnixListener {
        pub fn bind(_path: impl AsRef<Path>) -> io::Result<UnixListener> {
            Err(unsupported())
        }
        pub async fn accept(&self) -> io::Result<(UnixStream, ())> {
            Err(unsupported())
        }
    }
}

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Where the app listens: next to the database, in the data folder.
pub fn socket_path(data_dir: &Path) -> PathBuf {
    data_dir.join("app.sock")
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Request {
    Hello,
    Draw { shapes: Vec<Value> },
    ClearDraw,
    Confirm(ConfirmRequest),
}

/// One question for the person: show the pill with this text and wait.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ConfirmRequest {
    pub id: u32,
    pub reason: String,
    pub seconds: u32,
    /// Wait for a click on Confirm instead of going ahead when the countdown ends.
    pub needs_click: bool,
    /// Short verb for the pill: "Sending".
    pub action: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Reply {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approved: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// What the person decided.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Confirmation {
    Approved,
    Declined,
    /// Nobody could be asked (the app is not running, or it is busy). The step must not run.
    Unavailable(String),
}

/// What `marsmelo mcp` needs from the app. A test supplies its own.
pub trait AppLink: Send + Sync + 'static {
    /// Is the app there to answer?
    fn reachable(&self) -> BoxFuture<'_, bool>;
    /// Ask the person. Dropping the returned future withdraws the question.
    fn confirm(&self, req: ConfirmRequest) -> BoxFuture<'_, Confirmation>;
    /// Put shapes (as `draw::Shape` JSON) on the overlay.
    fn draw(&self, shapes: Vec<Value>) -> BoxFuture<'_, Result<(), String>>;
    /// Remove every drawing.
    fn clear(&self) -> BoxFuture<'_, Result<(), String>>;
}

/// The real link: the app's socket.
pub struct SocketLink {
    path: PathBuf,
}

impl SocketLink {
    pub fn new(data_dir: &Path) -> Self {
        SocketLink { path: socket_path(data_dir) }
    }

    async fn connect(&self) -> Result<UnixStream, String> {
        match tokio::time::timeout(Duration::from_millis(800), UnixStream::connect(&self.path)).await {
            Ok(Ok(s)) => Ok(s),
            _ => Err("The Marsmelo app is not running. Open it, then try again.".into()),
        }
    }

    async fn ask(&self, req: &Request) -> Result<Reply, String> {
        let mut s = self.connect().await?;
        send_line(&mut s, req).await.map_err(|e| e.to_string())?;
        let mut lines = BufReader::new(s).lines();
        let line = tokio::time::timeout(Duration::from_secs(5), lines.next_line())
            .await
            .map_err(|_| "The Marsmelo app did not answer.".to_string())?
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "The Marsmelo app closed the link.".to_string())?;
        serde_json::from_str(&line).map_err(|e| e.to_string())
    }
}

async fn send_line<T: Serialize>(s: &mut UnixStream, v: &T) -> std::io::Result<()> {
    let mut line = serde_json::to_vec(v).map_err(std::io::Error::other)?;
    line.push(b'\n');
    s.write_all(&line).await?;
    s.flush().await
}

impl AppLink for SocketLink {
    fn reachable(&self) -> BoxFuture<'_, bool> {
        Box::pin(async { self.ask(&Request::Hello).await.is_ok_and(|r| r.ok) })
    }

    fn confirm(&self, req: ConfirmRequest) -> BoxFuture<'_, Confirmation> {
        Box::pin(async move {
            let mut s = match self.connect().await {
                Ok(s) => s,
                Err(e) => return Confirmation::Unavailable(e),
            };
            if let Err(e) = send_line(&mut s, &Request::Confirm(req)).await {
                return Confirmation::Unavailable(e.to_string());
            }
            // The answer can take as long as the person does. `s` is closed if this future is dropped.
            let mut lines = BufReader::new(s).lines();
            match lines.next_line().await {
                Ok(Some(line)) => match serde_json::from_str::<Reply>(&line) {
                    Ok(r) if r.ok => {
                        if r.approved == Some(true) {
                            Confirmation::Approved
                        } else {
                            Confirmation::Declined
                        }
                    }
                    Ok(r) => Confirmation::Unavailable(r.error.unwrap_or_else(|| "The Marsmelo app could not ask you.".into())),
                    Err(e) => Confirmation::Unavailable(e.to_string()),
                },
                _ => Confirmation::Unavailable("The Marsmelo app closed the link before you answered.".into()),
            }
        })
    }

    fn draw(&self, shapes: Vec<Value>) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async move { self.ask(&Request::Draw { shapes }).await.and_then(reply_ok) })
    }

    fn clear(&self) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async { self.ask(&Request::ClearDraw).await.and_then(reply_ok) })
    }
}

fn reply_ok(r: Reply) -> Result<(), String> {
    if r.ok { Ok(()) } else { Err(r.error.unwrap_or_else(|| "the app refused".into())) }
}

// ------------------------------------------------------------------ the app's side

/// Listen on the socket until the process ends. `emit` is the app's own event sink, so
/// everything that arrives looks exactly like something Marsmelo did itself: the same pill,
/// the same overlay, the same Stop.
pub async fn serve(rt: Arc<Runtime>, emit: Emit, path: PathBuf) -> std::io::Result<()> {
    // A leftover socket from a crash would block the bind; a live one means another app is running.
    if path.exists() {
        if UnixStream::connect(&path).await.is_ok() {
            return Err(std::io::Error::new(std::io::ErrorKind::AddrInUse, "another Marsmelo is already listening"));
        }
        let _ = std::fs::remove_file(&path);
    }
    let listener = UnixListener::bind(&path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    }
    loop {
        let (conn, _) = listener.accept().await?;
        let (rt, emit) = (rt.clone(), emit.clone());
        tokio::spawn(async move {
            let _ = handle(rt, emit, conn).await;
        });
    }
}

async fn handle(rt: Arc<Runtime>, emit: Emit, conn: UnixStream) -> std::io::Result<()> {
    let (r, mut w) = conn.into_split();
    let mut r = BufReader::new(r);
    let mut line = String::new();
    // A request is one line; bound it so a stray client cannot make us buffer for ever.
    if (&mut r).take(256 * 1024).read_line(&mut line).await? == 0 {
        return Ok(());
    }
    let reply = match serde_json::from_str::<Request>(line.trim()) {
        Err(e) => Reply { ok: false, error: Some(format!("bad request: {e}")), ..Default::default() },
        Ok(Request::Hello) => Reply { ok: true, ..Default::default() },
        Ok(Request::Draw { shapes }) => {
            for shape in shapes.into_iter().take(40) {
                emit(Event::Draw { shape });
            }
            Reply { ok: true, ..Default::default() }
        }
        Ok(Request::ClearDraw) => {
            emit(Event::DrawClear { id: None });
            Reply { ok: true, ..Default::default() }
        }
        Ok(Request::Confirm(req)) => {
            // The other side hanging up means "never mind": watch the socket while we wait.
            let hung_up = async {
                let mut b = [0u8; 1];
                loop {
                    match r.read(&mut b).await {
                        Ok(0) | Err(_) => return,
                        Ok(_) => {}
                    }
                }
            };
            match rt.ask_person(&req, &emit, hung_up).await {
                Ok(approved) => Reply { ok: true, approved: Some(approved), ..Default::default() },
                Err(e) => Reply { ok: false, error: Some(e), ..Default::default() },
            }
        }
    };
    let mut out = serde_json::to_vec(&reply).map_err(std::io::Error::other)?;
    out.push(b'\n');
    let _ = w.write_all(&out).await;
    let _ = w.flush().await;
    Ok(())
}

impl Runtime {
    /// Show the confirmation pill for someone else's step and wait for the decision.
    /// Takes the run slot while it waits (so no task starts underneath the question); if a task
    /// is already running, the answer is an error and the step does not run.
    /// `hung_up` ends the wait early with a "no" (the asker went away).
    pub async fn ask_person(self: &Arc<Self>, req: &ConfirmRequest, emit: &Emit, hung_up: impl Future<Output = ()>) -> Result<bool, String> {
        let slot = self.try_reserve().map_err(|_| "Marsmelo is busy with another task, so it cannot ask you right now.".to_string())?;
        let inbox = slot.inbox.clone();
        inbox.expect(req.id);
        emit(Event::Confirm { id: req.id, reason: req.reason.clone(), seconds: req.seconds.max(1), needs_click: req.needs_click, action: req.action.clone() });
        let go = tokio::select! {
            go = inbox.countdown(req.id, req.seconds.max(1), req.needs_click) => go,
            _ = hung_up => false,
        };
        emit(Event::ConfirmResolved { id: req.id, approved: go });
        drop(slot);
        Ok(go)
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::events::Control;
    use std::sync::Mutex;

    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mm-applink-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    struct App {
        rt: Arc<Runtime>,
        events: Arc<Mutex<Vec<Event>>>,
        link: SocketLink,
    }

    async fn app(tag: &str) -> App {
        let dir = temp_dir(tag);
        let rt = Runtime::open(&dir).unwrap();
        let events = Arc::new(Mutex::new(vec![]));
        let sink = events.clone();
        let emit: Emit = Arc::new(move |e| sink.lock().unwrap().push(e));
        tokio::spawn(serve(rt.clone(), emit, socket_path(&dir)));
        // Wait for the socket to appear.
        for _ in 0..100 {
            if socket_path(&dir).exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        App { rt, events, link: SocketLink::new(&dir) }
    }

    fn req(id: u32) -> ConfirmRequest {
        ConfirmRequest { id, reason: "This will send: \"Send\"".into(), seconds: 30, needs_click: true, action: "Sending".into() }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn hello_and_drawing_reach_the_apps_event_sink() {
        let a = app("draw").await;
        assert!(a.link.reachable().await);
        a.link.draw(vec![serde_json::json!({"id": "d1", "kind": "circle"})]).await.unwrap();
        a.link.clear().await.unwrap();
        let evs = a.events.lock().unwrap();
        assert!(matches!(&evs[0], Event::Draw { shape } if shape["id"] == "d1"));
        assert!(matches!(&evs[1], Event::DrawClear { id: None }));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_confirmation_waits_for_the_person_and_reports_their_answer() {
        let a = app("approve").await;
        let rt = a.rt.clone();
        let link = Arc::new(a.link);
        let l2 = link.clone();
        let asked = tokio::spawn(async move { l2.confirm(req(7)).await });
        // The pill is up and the question is open: not decided yet.
        for _ in 0..100 {
            if a.events.lock().unwrap().iter().any(|e| matches!(e, Event::Confirm { id: 7, needs_click: true, .. })) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(a.events.lock().unwrap().iter().any(|e| matches!(e, Event::Confirm { id: 7, .. })));
        assert!(!asked.is_finished());
        // The Confirm button is the app's ordinary control.
        assert!(rt.control(Control::Approve { id: 7 }));
        assert_eq!(asked.await.unwrap(), Confirmation::Approved);
        assert!(a.events.lock().unwrap().iter().any(|e| matches!(e, Event::ConfirmResolved { id: 7, approved: true })));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn cancel_declines_and_a_dropped_question_takes_the_pill_down() {
        let a = app("cancel").await;
        let rt = a.rt.clone();
        let link = Arc::new(a.link);
        let l2 = link.clone();
        let asked = tokio::spawn(async move { l2.confirm(req(8)).await });
        tokio::time::sleep(Duration::from_millis(150)).await;
        assert!(rt.control(Control::Cancel { id: 8 }));
        assert_eq!(asked.await.unwrap(), Confirmation::Declined);

        // Withdrawn by the asker: the app resolves it as declined and frees the slot.
        let l3 = link.clone();
        let t = tokio::spawn(async move { l3.confirm(req(9)).await });
        tokio::time::sleep(Duration::from_millis(150)).await;
        t.abort();
        for _ in 0..100 {
            if a.events.lock().unwrap().iter().any(|e| matches!(e, Event::ConfirmResolved { id: 9, approved: false })) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(a.events.lock().unwrap().iter().any(|e| matches!(e, Event::ConfirmResolved { id: 9, approved: false })));
        assert!(!rt.is_running(), "the run slot is free again");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_busy_app_and_a_missing_app_both_refuse() {
        let a = app("busy").await;
        let _slot = a.rt.try_reserve().unwrap(); // the app is in the middle of its own task
        match a.link.confirm(req(1)).await {
            Confirmation::Unavailable(m) => assert!(m.contains("busy")),
            other => panic!("{other:?}"),
        }
        let nowhere = SocketLink::new(&temp_dir("nowhere"));
        assert!(!nowhere.reachable().await);
        assert!(matches!(nowhere.confirm(req(1)).await, Confirmation::Unavailable(m) if m.contains("not running")));
        assert!(nowhere.draw(vec![]).await.is_err());
    }
}
