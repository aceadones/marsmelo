//! End to end against a local mock "GitHub": check, download, verify, install into a temp folder.
//! Never touches the real network, /Applications or the real data folder.

use mm_update::release::Arch;
use mm_update::verify::sha256_bytes;
use mm_update::{ApplyOptions, Progress, UpdateError, Updater};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

struct Route {
    body: Vec<u8>,
    etag: Option<String>,
}

struct Mock {
    base: String,
    hits: Arc<Mutex<HashMap<String, usize>>>,
    if_none_match: Arc<Mutex<Vec<Option<String>>>>,
}

impl Mock {
    fn hits(&self, path: &str) -> usize {
        *self.hits.lock().unwrap().get(path).unwrap_or(&0)
    }
}

fn fake_app(dir: &Path, version: &str, marker: &str) -> PathBuf {
    let app = dir.join("Marsmelo.app");
    std::fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
    std::fs::write(
        app.join("Contents/Info.plist"),
        format!("<plist><dict><key>CFBundleShortVersionString</key><string>{version}</string></dict></plist>"),
    )
    .unwrap();
    std::fs::write(app.join("Contents/MacOS/marker"), marker).unwrap();
    app
}

/// Zip the app the same way release.yml does.
fn zip_app(app: &Path, out: &Path) -> Vec<u8> {
    let st = std::process::Command::new("/usr/bin/ditto")
        .args(["-c", "-k", "--keepParent"])
        .arg(app)
        .arg(out)
        .status()
        .unwrap();
    assert!(st.success());
    std::fs::read(out).unwrap()
}

fn release_json(base: &str, version: &str, zip_name: &str) -> String {
    serde_json::json!({
        "tag_name": format!("v{version}"), "name": format!("v{version}"),
        "body": "## What's new\n- faster", "html_url": "https://example.invalid/r",
        "published_at": "2026-12-16T00:00:00Z", "draft": false, "prerelease": false,
        "assets": [
            {"name": zip_name, "browser_download_url": format!("{base}/{zip_name}"), "size": 1},
            {"name": "SHA256SUMS", "browser_download_url": format!("{base}/SHA256SUMS"), "size": 1}
        ]
    })
    .to_string()
}

struct World {
    _tmp: tempfile::TempDir,
    data: PathBuf,
    apps: PathBuf,
    mock: Mock,
}

/// A mock release `version` whose zip holds a real fake app, and SHA256SUMS that is right or wrong.
async fn world(version: &str, good_sum: bool, etag: bool) -> World {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    let apps = tmp.path().join("Applications");
    std::fs::create_dir_all(&apps).unwrap();
    let new_app = fake_app(&tmp.path().join("built"), version, "new");
    let zip_name = format!("Marsmelo-v{version}-macos-arm64.app.zip");
    let zip = zip_app(&new_app, &tmp.path().join(&zip_name));
    let sum = if good_sum { sha256_bytes(&zip) } else { "0".repeat(64) };
    let mock = serve_release(version, &zip_name, zip, format!("{sum}  {zip_name}\n"), etag).await;
    World { _tmp: tmp, data, apps, mock }
}

async fn serve_release(version: &str, zip_name: &str, zip: Vec<u8>, sums: String, etag: bool) -> Mock {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let json = release_json(&base, version, zip_name);
    let routes: Arc<HashMap<String, Route>> = Arc::new(
        [
            ("/latest".to_string(), Route { body: json.into_bytes(), etag: etag.then(|| "\"v1\"".to_string()) }),
            (format!("/{zip_name}"), Route { body: zip, etag: None }),
            ("/SHA256SUMS".to_string(), Route { body: sums.into_bytes(), etag: None }),
        ]
        .into_iter()
        .collect(),
    );
    let hits = Arc::new(Mutex::new(HashMap::new()));
    let inm = Arc::new(Mutex::new(vec![]));
    let (h2, i2) = (hits.clone(), inm.clone());
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else { return };
            let (routes, hits, inm) = (routes.clone(), h2.clone(), i2.clone());
            tokio::spawn(async move {
                let mut buf = vec![0u8; 8192];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).into_owned();
                let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
                let header = |name: &str| {
                    req.lines().find_map(|l| {
                        let (k, v) = l.split_once(':')?;
                        k.eq_ignore_ascii_case(name).then(|| v.trim().to_string())
                    })
                };
                *hits.lock().unwrap().entry(path.clone()).or_insert(0) += 1;
                if path == "/latest" {
                    inm.lock().unwrap().push(header("if-none-match"));
                }
                let resp: Vec<u8> = match routes.get(&path) {
                    Some(r) if r.etag.is_some() && header("if-none-match") == r.etag => {
                        b"HTTP/1.1 304 Not Modified\r\nConnection: close\r\n\r\n".to_vec()
                    }
                    Some(r) => {
                        let mut h = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n", r.body.len());
                        if let Some(e) = &r.etag {
                            h += &format!("ETag: {e}\r\n");
                        }
                        h += "\r\n";
                        let mut v = h.into_bytes();
                        v.extend_from_slice(&r.body);
                        v
                    }
                    None => b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
                };
                let _ = sock.write_all(&resp).await;
                let _ = sock.shutdown().await;
            });
        }
    });
    Mock { base, hits, if_none_match: inm }
}

fn updater(w: &World, current: &str) -> Updater {
    Updater::new(&w.data, current).unwrap().with_api_url(&format!("{}/latest", w.mock.base))
}

fn opts(w: &World) -> ApplyOptions {
    ApplyOptions { arch: Arch::Arm64, app_path: w.apps.join("Marsmelo.app"), cli_path: None, force: false }
}

fn marker(app: &Path) -> String {
    std::fs::read_to_string(app.join("Contents/MacOS/marker")).unwrap()
}

#[tokio::test]
async fn check_download_verify_install_then_confirm_on_next_launch() {
    let w = world("0.2.0", true, false).await;
    let old = fake_app(&w.apps, "0.1.0", "old");
    let u = updater(&w, "0.1.0");

    let s = u.check(true).await;
    assert!(s.update_available && s.should_notify() && !s.offline);
    let rel = s.latest.unwrap();
    assert_eq!(rel.version, "0.2.0");

    let phases = Arc::new(Mutex::new(vec![]));
    let p2 = phases.clone();
    let applied = u
        .apply(&rel, &opts(&w), &|| false, &move |p| p2.lock().unwrap().push(p))
        .await
        .unwrap();
    assert_eq!(applied.version, "0.2.0");
    assert_eq!(marker(&old), "new", "the app was replaced");
    assert_eq!(marker(&applied.backup), "old", "and the old one is kept for rollback");
    let ph = phases.lock().unwrap().clone();
    let pos = |f: &dyn Fn(&Progress) -> bool| ph.iter().position(f).unwrap();
    assert!(pos(&|p| matches!(p, Progress::Downloading { .. })) < pos(&|p| *p == Progress::Verifying));
    assert!(pos(&|p| *p == Progress::Verifying) < pos(&|p| *p == Progress::Installing));
    assert!(u.state().last_receipt.unwrap().ok);

    // The old version asking again must not consume the card; the new version launching does.
    assert!(updater(&w, "0.1.0").confirm_launch().is_none());
    assert!(applied.backup.exists());
    let card = updater(&w, "0.2.0").confirm_launch().expect("what's new card");
    assert_eq!(card.version, "0.2.0");
    assert!(card.notes.contains("faster"));
    assert!(!applied.backup.exists(), "backup is dropped once the new version launched");
    assert!(updater(&w, "0.2.0").confirm_launch().is_none(), "the card shows once");
}

#[tokio::test]
async fn rollback_restores_the_previous_app() {
    let w = world("0.2.0", true, false).await;
    let app = fake_app(&w.apps, "0.1.0", "old");
    let u = updater(&w, "0.1.0");
    let rel = u.check(true).await.latest.unwrap();
    u.apply(&rel, &opts(&w), &|| false, &|_| {}).await.unwrap();
    assert_eq!(marker(&app), "new");
    assert_eq!(u.rollback().unwrap(), "0.1.0");
    assert_eq!(marker(&app), "old");
    assert!(u.state().pending.is_none());
    assert!(u.cached_status().skipped, "the version you rolled back from is not pushed again");
}

#[tokio::test]
async fn checksum_mismatch_is_refused_and_changes_nothing() {
    let w = world("0.2.0", false, false).await;
    let app = fake_app(&w.apps, "0.1.0", "old");
    let u = updater(&w, "0.1.0");
    let rel = u.check(true).await.latest.unwrap();
    let err = u.apply(&rel, &opts(&w), &|| false, &|_| {}).await.unwrap_err();
    assert!(matches!(err, UpdateError::ChecksumMismatch { .. }), "{err}");
    assert_eq!(marker(&app), "old");
    assert!(!mm_update::install::backup_path(&app).exists());
    assert!(u.state().pending.is_none());
    let r = u.state().last_receipt.unwrap();
    assert!(!r.ok && r.message.contains("checksum"));
    let leftovers = std::fs::read_dir(w.data.join("updates")).map(|d| d.count()).unwrap_or(0);
    assert_eq!(leftovers, 0, "the bad download was deleted");
}

#[tokio::test]
async fn never_updates_during_a_run() {
    let w = world("0.2.0", true, false).await;
    let app = fake_app(&w.apps, "0.1.0", "old");
    let u = updater(&w, "0.1.0");
    let rel = u.check(true).await.latest.unwrap();

    // Busy from the start: nothing is even downloaded.
    let err = u.apply(&rel, &opts(&w), &|| true, &|_| {}).await.unwrap_err();
    assert!(matches!(err, UpdateError::Busy));
    assert_eq!(w.mock.hits("/SHA256SUMS"), 0);

    // A task starts while the download is running: refused right before the swap.
    let calls = Arc::new(AtomicUsize::new(0));
    let c2 = calls.clone();
    let err = u.apply(&rel, &opts(&w), &move || c2.fetch_add(1, Ordering::SeqCst) >= 1, &|_| {}).await.unwrap_err();
    assert!(matches!(err, UpdateError::Busy));
    assert_eq!(marker(&app), "old");
    assert!(!mm_update::install::backup_path(&app).exists());
}

#[tokio::test]
async fn refuses_a_release_that_is_not_newer() {
    let w = world("0.2.0", true, false).await;
    fake_app(&w.apps, "0.2.0", "same");
    let u = updater(&w, "0.2.0");
    let s = u.check(true).await;
    assert!(!s.update_available);
    let err = u.apply(&s.latest.unwrap(), &opts(&w), &|| false, &|_| {}).await.unwrap_err();
    assert!(matches!(err, UpdateError::NotNewer { .. }));
}

#[tokio::test]
async fn skipping_a_version_hides_it_until_a_newer_one() {
    let w = world("0.2.0", true, false).await;
    let u = updater(&w, "0.1.0");
    assert!(u.check(true).await.should_notify());
    u.skip("v0.2.0");
    let s = u.check(true).await;
    assert!(s.update_available && s.skipped && !s.should_notify());
    // A newer release is not covered by the skip.
    let mut st = u.state();
    st.latest.as_mut().unwrap().version = "0.3.0".into();
    mm_update::state::save(&w.data, &st);
    assert!(u.cached_status().should_notify());
    u.unskip();
    assert!(!u.state().skipped.is_some());
}

#[tokio::test]
async fn automatic_checks_are_rate_limited_and_use_the_etag() {
    let w = world("0.2.0", true, true).await;
    let clock = Arc::new(AtomicI64::new(1_000_000));
    let c2 = clock.clone();
    let u = updater(&w, "0.1.0").with_clock(Arc::new(move || c2.load(Ordering::SeqCst)));

    assert!(u.check(false).await.update_available);
    assert_eq!(w.mock.hits("/latest"), 1);

    clock.fetch_add(3600, Ordering::SeqCst); // one hour later: too soon
    assert!(u.check(false).await.update_available, "answered from the cache");
    assert_eq!(w.mock.hits("/latest"), 1);

    clock.fetch_add(6 * 3600, Ordering::SeqCst); // seven hours: ask again, with the ETag
    let s = u.check(false).await;
    assert!(s.update_available && !s.offline);
    assert_eq!(w.mock.hits("/latest"), 2);
    let sent = w.mock.if_none_match.lock().unwrap().clone();
    assert_eq!(sent, vec![None, Some("\"v1\"".to_string())], "second request is conditional, got a 304");

    // "Check now" ignores the limit.
    u.check(true).await;
    assert_eq!(w.mock.hits("/latest"), 3);
}

#[tokio::test]
async fn offline_is_quiet_and_retried_after_a_short_wait() {
    let tmp = tempfile::tempdir().unwrap();
    let clock = Arc::new(AtomicI64::new(5_000_000));
    let c2 = clock.clone();
    // Nothing listens on port 9 (discard) of localhost.
    let u = Updater::new(tmp.path(), "0.1.0")
        .unwrap()
        .with_api_url("http://127.0.0.1:9/latest")
        .with_clock(Arc::new(move || c2.load(Ordering::SeqCst)));
    let s = u.check(false).await;
    assert!(s.offline && !s.update_available && !s.should_notify());
    // Right after a failure the background loop stays quiet...
    assert!(!u.check(false).await.offline);
    // ...and tries again after 15 minutes.
    clock.fetch_add(16 * 60, Ordering::SeqCst);
    assert!(u.check(false).await.offline);
}

#[tokio::test]
async fn a_second_update_cannot_start_while_one_runs() {
    let w = world("0.2.0", true, false).await;
    fake_app(&w.apps, "0.1.0", "old");
    let u = updater(&w, "0.1.0");
    let rel = u.check(true).await.latest.unwrap();
    std::fs::write(w.data.join("update.lock"), "").unwrap();
    let err = u.apply(&rel, &opts(&w), &|| false, &|_| {}).await.unwrap_err();
    assert!(matches!(err, UpdateError::Locked));
}
