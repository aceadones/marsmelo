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
    serve(|base| {
        vec![
            ("/latest".to_string(), Route { body: release_json(base, version, zip_name).into_bytes(), etag: etag.then(|| "\"v1\"".to_string()) }),
            (format!("/{zip_name}"), Route { body: zip, etag: None }),
            ("/SHA256SUMS".to_string(), Route { body: sums.into_bytes(), etag: None }),
        ]
    })
    .await
}

/// A mock server; `routes` gets the base URL so bodies can point back at it.
async fn serve(routes: impl FnOnce(&str) -> Vec<(String, Route)>) -> Mock {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let routes: Arc<HashMap<String, Route>> = Arc::new(routes(&base).into_iter().collect());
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
                if path == "/latest" || path == "/list" {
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
    st.cache_mut(mm_update::Channel::Stable).latest.as_mut().unwrap().version = "0.3.0".into();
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


// ---------------------------------------------------------------- channels

fn list_entry(base: &str, tag: &str, draft: bool, prerelease: bool) -> serde_json::Value {
    serde_json::json!({
        "tag_name": tag, "name": tag, "body": format!("notes for {tag}"), "html_url": "https://example.invalid/r",
        "published_at": "2026-12-16T00:00:00Z", "draft": draft, "prerelease": prerelease,
        "assets": [{"name": format!("Marsmelo-{tag}-macos-arm64.app.zip"), "browser_download_url": format!("{base}/x"), "size": 1}]
    })
}

/// `/latest` answers with the newest stable, `/list` with a mix of stable, prerelease and draft releases.
async fn channel_world(tags: &[(&str, bool, bool)], latest_stable: &str) -> (tempfile::TempDir, Mock) {
    let tags: Vec<(String, bool, bool)> = tags.iter().map(|(t, d, p)| (t.to_string(), *d, *p)).collect();
    let latest = latest_stable.to_string();
    let mock = serve(move |base| {
        let list: Vec<_> = tags.iter().map(|(t, d, p)| list_entry(base, t, *d, *p)).collect();
        vec![
            ("/latest".into(), Route { body: list_entry(base, &latest, false, false).to_string().into_bytes(), etag: Some("\"stable-1\"".into()) }),
            ("/list".into(), Route { body: serde_json::Value::Array(list).to_string().into_bytes(), etag: Some("\"beta-1\"".into()) }),
        ]
    })
    .await;
    (tempfile::tempdir().unwrap(), mock)
}

fn chan_updater(dir: &Path, mock: &Mock, current: &str, ch: mm_update::Channel) -> Updater {
    Updater::new(dir, current)
        .unwrap()
        .with_api_url(&format!("{}/latest", mock.base))
        .with_list_url(&format!("{}/list", mock.base))
        .with_channel(ch)
}

const MIX: &[(&str, bool, bool)] = &[
    ("v0.4.0", true, false), // draft: never offered
    ("v0.3.0-beta.10", false, true),
    ("v0.3.0-beta.2", false, true),
    ("v0.2.1", false, false),
    ("v0.2.0", false, false),
];

#[tokio::test]
async fn stable_ignores_prereleases_and_beta_takes_the_newest_of_all() {
    use mm_update::Channel::{Beta, Stable};
    let (tmp, mock) = channel_world(MIX, "v0.2.1").await;
    let s = chan_updater(tmp.path(), &mock, "0.2.0", Stable).check(true).await;
    assert_eq!(s.latest.as_ref().unwrap().version, "0.2.1");
    assert!(s.update_available && !s.latest.unwrap().prerelease);
    assert_eq!(mock.hits("/list"), 0, "Stable only reads /latest");

    let tmp2 = tempfile::tempdir().unwrap();
    let s = chan_updater(tmp2.path(), &mock, "0.2.0", Beta).check(true).await;
    let r = s.latest.unwrap();
    assert_eq!(r.version, "0.3.0-beta.10", "beta.10 > beta.2, and the draft v0.4.0 is skipped");
    assert!(r.prerelease && s.update_available && s.channel == Beta);
    assert_eq!(r.assets[0].name, "Marsmelo-v0.3.0-beta.10-macos-arm64.app.zip", "asset names carry the full tag");
}

#[tokio::test]
async fn a_newer_stable_beats_older_betas_and_a_final_beats_its_betas() {
    use mm_update::Channel::Beta;
    let (tmp, mock) = channel_world(&[("v0.3.0-beta.3", false, true), ("v0.3.0", false, false), ("v0.2.0", false, false)], "v0.3.0").await;
    let s = chan_updater(tmp.path(), &mock, "0.3.0-beta.2", Beta).check(true).await;
    assert_eq!(s.latest.as_ref().unwrap().version, "0.3.0");
    assert!(s.update_available, "0.3.0 is newer than your 0.3.0-beta.2");
}

#[tokio::test]
async fn switching_to_stable_never_downgrades() {
    use mm_update::Channel::Stable;
    let (tmp, mock) = channel_world(MIX, "v0.2.1").await;
    let u = chan_updater(tmp.path(), &mock, "0.3.0-beta.2", Stable);
    let s = u.check(true).await;
    assert_eq!(s.latest.as_ref().unwrap().version, "0.2.1");
    assert!(!s.update_available && !s.should_notify(), "0.2.1 is older than the beta you run");
    let note = s.note.expect("explains why nothing is offered");
    assert!(note.contains("newer beta than stable") && note.contains("v0.3.0-beta.2"), "{note}");
    // And apply refuses it as well.
    let rel = s.latest.unwrap();
    let o = ApplyOptions { arch: Arch::Arm64, app_path: tmp.path().join("Marsmelo.app"), cli_path: None, force: false };
    assert!(matches!(u.apply(&rel, &o, &|| false, &|_| {}).await.unwrap_err(), UpdateError::NotNewer { .. }));
    // Once stable passes the beta, it is offered.
    let u = chan_updater(tmp.path(), &mock, "0.2.0-beta.1", Stable);
    let s = u.check(true).await;
    assert!(s.update_available && s.note.is_none());
}

#[tokio::test]
async fn each_channel_has_its_own_etag_and_cache() {
    use mm_update::Channel::{Beta, Stable};
    let (tmp, mock) = channel_world(MIX, "v0.2.1").await;
    let stable = chan_updater(tmp.path(), &mock, "0.2.0", Stable);
    let beta = chan_updater(tmp.path(), &mock, "0.2.0", Beta);
    assert_eq!(stable.check(true).await.latest.unwrap().version, "0.2.1");
    assert_eq!(beta.check(true).await.latest.unwrap().version, "0.3.0-beta.10");
    // Second round: each sends only its own validator, gets a 304, and keeps its own answer.
    assert_eq!(stable.check(true).await.latest.unwrap().version, "0.2.1");
    assert_eq!(beta.check(true).await.latest.unwrap().version, "0.3.0-beta.10");
    let sent = mock.if_none_match.lock().unwrap().clone();
    assert_eq!(
        sent,
        vec![None, None, Some("\"stable-1\"".to_string()), Some("\"beta-1\"".to_string())],
        "never the other channel's ETag"
    );
    let st = stable.state();
    assert_eq!(st.cache(Stable).latest.unwrap().version, "0.2.1");
    assert_eq!(st.cache(Beta).latest.unwrap().version, "0.3.0-beta.10");
    assert_eq!(st.cache(Stable).etag.as_deref(), Some("\"stable-1\""));
    assert_eq!(st.cache(Beta).etag.as_deref(), Some("\"beta-1\""));
}

#[tokio::test]
async fn switching_channel_does_not_wait_for_the_six_hour_limit() {
    use mm_update::Channel::{Beta, Stable};
    let (tmp, mock) = channel_world(MIX, "v0.2.1").await;
    let clock = Arc::new(AtomicI64::new(1_000_000));
    let (c1, c2) = (clock.clone(), clock.clone());
    let stable = chan_updater(tmp.path(), &mock, "0.2.0", Stable).with_clock(Arc::new(move || c1.load(Ordering::SeqCst)));
    let beta = chan_updater(tmp.path(), &mock, "0.2.0", Beta).with_clock(Arc::new(move || c2.load(Ordering::SeqCst)));
    assert!(stable.check(false).await.update_available);
    clock.fetch_add(60, Ordering::SeqCst);
    // The stable check was a minute ago, but beta has never been asked.
    assert_eq!(beta.check(false).await.latest.unwrap().version, "0.3.0-beta.10");
    assert_eq!(mock.hits("/list"), 1);
}

#[tokio::test]
async fn an_old_update_json_becomes_the_stable_cache() {
    let tmp = tempfile::tempdir().unwrap();
    let old = serde_json::json!({
        "last_ok": 123, "last_attempt": 123, "etag": "\"old\"",
        "latest": {"tag":"v0.2.0","version":"0.2.0","name":"v0.2.0","body":"","url":"","published_at":"","assets":[]},
        "skipped": "0.1.5"
    });
    std::fs::write(tmp.path().join("update.json"), old.to_string()).unwrap();
    let st = mm_update::state::load(tmp.path());
    let c = st.cache(mm_update::Channel::Stable);
    assert_eq!((c.last_ok, c.etag.as_deref(), c.latest.unwrap().version.as_str()), (123, Some("\"old\""), "0.2.0"));
    assert_eq!(st.skipped.as_deref(), Some("0.1.5"));
    assert!(st.cache(mm_update::Channel::Beta).latest.is_none());
}
