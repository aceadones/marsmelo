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
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use hmac::{Hmac, Mac};
use sha2::Sha256;
use std::io;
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
    data_dir.join("app-link/app.sock")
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

const MAX_LINE: u64 = 256 * 1024;

#[derive(Serialize, Deserialize)]
struct Authenticated<T> {
    pid: u32,
    nonce: String,
    body: T,
    mac: String,
}

fn mac_for<T: Serialize>(token: &str, direction: &str, pid: u32, nonce: &str, body: &T) -> io::Result<Hmac<Sha256>> {
    let mut mac = Hmac::<Sha256>::new_from_slice(token.as_bytes()).map_err(io::Error::other)?;
    mac.update(&serde_json::to_vec(&(direction, pid, nonce, body)).map_err(io::Error::other)?);
    Ok(mac)
}

impl<T: Serialize> Authenticated<T> {
    fn new(token: &str, direction: &str, nonce: String, body: T) -> io::Result<Self> {
        let pid = std::process::id();
        let mac = hex::encode(mac_for(token, direction, pid, &nonce, &body)?.finalize().into_bytes());
        Ok(Self { pid, nonce, body, mac })
    }

    fn verify(&self, token: &str, direction: &str, pid: u32) -> io::Result<()> {
        if self.pid != pid || self.nonce.len() != 64 { return Err(denied("App-link peer identity does not match")); }
        let tag = hex::decode(&self.mac).map_err(io::Error::other)?;
        mac_for(token, direction, pid, &self.nonce, &self.body)?.verify_slice(&tag).map_err(|_| denied("App-link authentication failed"))
    }
}

fn denied(message: &str) -> io::Error { io::Error::new(io::ErrorKind::PermissionDenied, message) }

#[cfg(unix)]
fn private_dir(path: &Path, create: bool) -> io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    if create {
        match std::fs::DirBuilder::new().mode(0o700).create(path) {
            Ok(()) => {},
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {},
            Err(e) => return Err(e),
        }
    }
    let m = std::fs::symlink_metadata(path)?;
    if !m.is_dir() || m.mode() & 0o077 != 0 || m.uid() != unsafe { libc::geteuid() } {
        return Err(denied("App-link directory is not private"));
    }
    Ok(())
}

fn token_for(socket: &Path, create: bool) -> io::Result<String> {
    #[cfg(unix)]
    {
        use std::io::{Read, Write};
        use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
        let dir = socket.parent().ok_or_else(|| denied("Invalid app-link path"))?;
        private_dir(dir.parent().ok_or_else(|| denied("Invalid app-link root"))?, false)?;
        private_dir(dir, create)?;
        let path = dir.join("token");
        if create {
            match std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path) {
                Ok(mut file) => { file.write_all(mm_sys::data_reset::random_nonce().as_bytes())?; file.sync_all()?; },
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {},
                Err(e) => return Err(e),
            }
        }
        let file = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path)?;
        let m = file.metadata()?;
        if !m.is_file() || m.nlink() != 1 || m.mode() & 0o077 != 0 || m.uid() != unsafe { libc::geteuid() } { return Err(denied("Insecure app-link token")); }
        let mut token = String::new();
        file.take(65).read_to_string(&mut token)?;
        if token.len() != 64 || !token.bytes().all(|b| b.is_ascii_hexdigit()) { return Err(denied("Invalid app-link token")); }
        Ok(token)
    }
    #[cfg(not(unix))]
    { let _ = (socket, create); Err(denied("App link unavailable")) }
}

fn peer_pid(stream: &UnixStream) -> io::Result<u32> {
    #[cfg(unix)]
    {
        let cred = stream.peer_cred()?;
        if cred.uid() != unsafe { libc::geteuid() } { return Err(denied("App-link peer has a different user ID")); }
        cred.pid().and_then(|pid| u32::try_from(pid).ok()).filter(|pid| *pid != 0).ok_or_else(|| denied("App-link peer PID unavailable"))
    }
    #[cfg(not(unix))]
    { let _ = stream; Err(denied("App link unavailable")) }
}

fn verify_server(pid: u32) -> io::Result<()> {
    #[cfg(test)]
    if pid == std::process::id() { return Ok(()); }
    #[cfg(target_os = "macos")]
    let path = {
        use std::os::unix::ffi::OsStrExt;
        let mut buf = [0u8; 4096];
        let n = unsafe { libc::proc_pidpath(pid as i32, buf.as_mut_ptr().cast(), buf.len() as u32) };
        if n <= 0 { return Err(denied("Cannot resolve app-link peer executable")); }
        let end = buf.iter().position(|b| *b == 0).unwrap_or(buf.len());
        PathBuf::from(std::ffi::OsStr::from_bytes(&buf[..end]))
    };
    #[cfg(target_os = "linux")]
    let path = std::fs::read_link(format!("/proc/{pid}/exe"))?;
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        let mut bundles = vec![PathBuf::from("/Applications/Marsmelo.app")];
        #[cfg(target_os = "macos")]
        if let Some(app) = mm_input::system::running_bundle_path("app.marsmelo.desktop") { bundles.push(app); }
        if let Some(home) = std::env::var_os("HOME") { bundles.push(PathBuf::from(home).join("Applications/Marsmelo.app")); }
        if let Some(app) = std::env::var_os("MARSMELO_APP") { bundles.push(PathBuf::from(app)); }
        if bundles.iter().any(|b| b.join("Contents/MacOS/marsmelo-app").canonicalize().is_ok_and(|expected| expected == path)) { return Ok(()); }
        if cfg!(debug_assertions) && path.file_name().is_some_and(|name| name == "marsmelo-app") { return Ok(()); }
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    let _ = pid;
    Err(denied("App-link peer is not the installed Marsmelo app"))
}

async fn receive<T: DeserializeOwned, R: tokio::io::AsyncBufRead + Unpin>(reader: &mut R) -> io::Result<T> {
    let mut line = String::new();
    if reader.take(MAX_LINE).read_line(&mut line).await? == 0 || !line.ends_with('\n') { return Err(denied("Incomplete app-link message")); }
    serde_json::from_str(&line).map_err(io::Error::other)
}

/// The real link: the app's socket.
pub struct SocketLink { path: PathBuf }

impl SocketLink {
    pub fn new(data_dir: &Path) -> Self { SocketLink { path: socket_path(data_dir) } }

    async fn ask(&self, req: Request) -> Result<Reply, String> {
        let mut s = tokio::time::timeout(Duration::from_millis(800), UnixStream::connect(&self.path)).await
            .ok().and_then(Result::ok).ok_or_else(|| "The Marsmelo app is not running. Open it, then try again.".to_string())?;
        let pid = peer_pid(&s).map_err(|e| e.to_string())?;
        verify_server(pid).map_err(|e| e.to_string())?;
        let token = token_for(&self.path, false).map_err(|e| e.to_string())?;
        let nonce = mm_sys::data_reset::random_nonce();
        let wait = if matches!(req, Request::Confirm(_)) { 120 } else { 5 };
        let req = Authenticated::new(&token, "request", nonce.clone(), req).map_err(|e| e.to_string())?;
        send_line(&mut s, &req).await.map_err(|e| e.to_string())?;
        let reply: Authenticated<Reply> = tokio::time::timeout(Duration::from_secs(wait), receive(&mut BufReader::new(s))).await
            .map_err(|_| "The Marsmelo app did not answer.".to_string())?.map_err(|e| e.to_string())?;
        reply.verify(&token, "reply", pid).map_err(|e| e.to_string())?;
        if reply.nonce != nonce { return Err("App-link reply is for another request".into()); }
        Ok(reply.body)
    }
}

async fn send_line<T: Serialize>(s: &mut UnixStream, v: &T) -> io::Result<()> {
    let mut line = serde_json::to_vec(v).map_err(io::Error::other)?;
    line.push(b'\n');
    s.write_all(&line).await?;
    s.flush().await
}

impl AppLink for SocketLink {
    fn reachable(&self) -> BoxFuture<'_, bool> {
        Box::pin(async { self.ask(Request::Hello).await.is_ok_and(|r| r.ok) })
    }

    fn confirm(&self, req: ConfirmRequest) -> BoxFuture<'_, Confirmation> {
        Box::pin(async move {
            match self.ask(Request::Confirm(req)).await {
                Ok(r) if r.ok && r.approved == Some(true) => Confirmation::Approved,
                Ok(r) if r.ok => Confirmation::Declined,
                Ok(r) => Confirmation::Unavailable(r.error.unwrap_or_else(|| "The Marsmelo app could not ask you.".into())),
                Err(e) => Confirmation::Unavailable(e),
            }
        })
    }

    fn draw(&self, shapes: Vec<Value>) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async move { self.ask(Request::Draw { shapes }).await.and_then(reply_ok) })
    }

    fn clear(&self) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async { self.ask(Request::ClearDraw).await.and_then(reply_ok) })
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
    let token = token_for(&path, true)?;
    #[cfg(unix)]
    let _server_lock = {
        use std::os::unix::fs::OpenOptionsExt;
        let file = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).mode(0o600).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path.with_file_name("server.lock"))?;
        if !file.metadata()?.is_file() { return Err(denied("Invalid app-link server lock")); }
        file.try_lock().map_err(io::Error::other)?;
        file
    };
    // A leftover socket from a crash would block the bind; a live one means another app is running.
    if path.exists() {
        if UnixStream::connect(&path).await.is_ok() {
            return Err(std::io::Error::new(std::io::ErrorKind::AddrInUse, "another Marsmelo is already listening"));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::FileTypeExt;
            if !std::fs::symlink_metadata(&path)?.file_type().is_socket() { return Err(denied("Invalid app-link socket")); }
        }
        std::fs::remove_file(&path)?;
    }
    let listener = UnixListener::bind(&path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    }
    let slots = Arc::new(tokio::sync::Semaphore::new(16));
    loop {
        let (conn, _) = listener.accept().await?;
        let Ok(pid) = peer_pid(&conn) else { continue; };
        let Ok(permit) = slots.clone().try_acquire_owned() else { continue; };
        let (rt, emit, token) = (rt.clone(), emit.clone(), token.clone());
        tokio::spawn(async move {
            let _permit = permit;
            let _ = handle(rt, emit, conn, &token, pid).await;
        });
    }
}

async fn handle(rt: Arc<Runtime>, emit: Emit, conn: UnixStream, token: &str, pid: u32) -> io::Result<()> {
    let (r, mut w) = conn.into_split();
    let mut r = BufReader::new(r);
    let request: Authenticated<Request> = tokio::time::timeout(Duration::from_secs(5), receive(&mut r)).await.map_err(io::Error::other)??;
    request.verify(token, "request", pid)?;
    let nonce = request.nonce;
    let reply = match request.body {
        Request::Hello => Reply { ok: true, ..Default::default() },
        Request::Draw { shapes } => {
            for shape in shapes.into_iter().take(40) {
                emit(Event::Draw { shape });
            }
            Reply { ok: true, ..Default::default() }
        }
        Request::ClearDraw => {
            emit(Event::DrawClear { id: None });
            Reply { ok: true, ..Default::default() }
        }
        Request::Confirm(mut req) => {
            req.needs_click = true;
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
            match tokio::time::timeout(Duration::from_secs(115), rt.ask_person(&req, &emit, hung_up)).await.unwrap_or(Ok(false)) {
                Ok(approved) => Reply { ok: true, approved: Some(approved), ..Default::default() },
                Err(e) => Reply { ok: false, error: Some(e), ..Default::default() },
            }
        }
    };
    let reply = Authenticated::new(token, "reply", nonce, reply)?;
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
        #[cfg(not(test))]
        {
            let message = format!("{}\nRequested by an MCP client.", req.reason);
            let inbox = slot.inbox.clone();
            let approved = ask_in_box(move |gone| mm_sys::native_confirm_unless("Approve Marsmelo action?", &message, || gone() || inbox.stopped()), hung_up).await;
            let approved = approved && !slot.inbox.stopped();
            drop(slot);
            let _ = emit;
            Ok(approved)
        }
        #[cfg(test)]
        let inbox = slot.inbox.clone();
        #[cfg(test)]
        { inbox.expect(req.id);
        emit(Event::Confirm { id: req.id, reason: req.reason.clone(), seconds: req.seconds.max(1), needs_click: req.needs_click, action: req.action.clone() });
        let go = tokio::select! {
            go = inbox.countdown(req.id, req.seconds.max(1), req.needs_click) => go,
            _ = hung_up => false,
        };
        emit(Event::ConfirmResolved { id: req.id, approved: go });
        drop(slot);
        Ok(go) }
    }
}

/// Show a question box and wait for the answer. When the asking side goes away, or this wait is given up,
/// the box is told so (`gone`) and closes: an old question left on the screen would be answered for nothing.
#[cfg_attr(test, allow(dead_code))]
async fn ask_in_box(show: impl FnOnce(&dyn Fn() -> bool) -> bool + Send + 'static, hung_up: impl Future<Output = ()>) -> bool {
    use std::sync::atomic::{AtomicBool, Ordering};
    struct Gone(Arc<AtomicBool>);
    impl Drop for Gone {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }
    let gone = Gone(Arc::default());
    let flag = gone.0.clone();
    tokio::select! {
        answer = tokio::task::spawn_blocking(move || show(&|| flag.load(Ordering::SeqCst))) => answer.unwrap_or(false),
        _ = hung_up => false,
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_question_box_closes_when_nobody_waits_for_the_answer_any_more() {
        // A box that stays until it is told that nobody waits, like the real one.
        let shown = |closed: std::sync::mpsc::Sender<()>| move |gone: &dyn Fn() -> bool| {
            let t = std::time::Instant::now();
            while !gone() && t.elapsed() < Duration::from_secs(5) {
                std::thread::sleep(Duration::from_millis(5));
            }
            if gone() { let _ = closed.send(()); }
            false
        };
        let soon = || tokio::time::sleep(Duration::from_millis(50));
        let (tx, closed) = std::sync::mpsc::channel();
        assert!(!ask_in_box(shown(tx), soon()).await, "the agent went away");
        assert!(closed.recv_timeout(Duration::from_secs(1)).is_ok(), "the box must close");
        let (tx, closed) = std::sync::mpsc::channel();
        assert!(tokio::time::timeout(Duration::from_millis(50), ask_in_box(shown(tx), std::future::pending())).await.is_err());
        assert!(closed.recv_timeout(Duration::from_secs(1)).is_ok(), "also after the 115 seconds are over");
        assert!(ask_in_box(|_| true, std::future::pending()).await, "a yes is a yes");
    }
    use crate::events::Control;

    #[test]
    fn authentication_binds_token_peer_direction_and_body() {
        let token = mm_sys::data_reset::random_nonce();
        let mut msg = Authenticated::new(&token, "request", mm_sys::data_reset::random_nonce(), Request::Hello).unwrap();
        let pid = std::process::id();
        assert!(msg.verify(&token, "request", pid).is_ok());
        assert!(msg.verify("wrong", "request", pid).is_err());
        assert!(msg.verify(&token, "reply", pid).is_err());
        assert!(msg.verify(&token, "request", pid + 1).is_err());
        msg.body = Request::ClearDraw;
        assert!(msg.verify(&token, "request", pid).is_err());
    }
    #[test]
    fn per_install_token_is_private_and_persistent() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("token");
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        let socket = socket_path(&dir);
        let token = token_for(&socket, true).unwrap();
        assert_eq!(token_for(&socket, false).unwrap(), token);
        let path = socket.with_file_name("token");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(token_for(&socket, false).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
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
        let rt = Runtime::open_without_keychain(&dir).unwrap();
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
