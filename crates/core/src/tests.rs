// 기존 통합 시험은 공통 장치와 픽스처를 공유하므로 이 변경에서 일괄 분리하지 않는다.
use std::collections::BTreeMap;
use std::collections::VecDeque;
use std::fs;
use std::io::{BufRead, Cursor};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use kaleidoscope_contract::registry::{
    DeviceEvent, DeviceLayout, DeviceUploadRequest, PairPollReply, PairPollRequest, PairStartReply,
    PairStartRequest, RegistryApp, ShareUpload,
};
use kaleidoscope_contract::{
    App, AppVersion, CoreEvent, CoreReply, CoreRequest, ErrorCode, JsonValue, LinkStatus, Rect,
    ShellSnapshot,
};
use serde_json::{json, Value};
use tempfile::TempDir;

use crate::registry_client::{RegistryClient, RegistryError};
use crate::storage::LinkFile;
use crate::{Core, CoreConfig, CoreError, Host};

mod app_comments_tests;
mod app_fingerprint_tests;
mod app_icon_media_tests;
mod default_folder_tests;
mod client_blobs_tests;
mod client_files_tests;
mod client_http_request_tests;
mod media_stream_tests;
mod media_save_tests;
mod media_cache_tests;
mod connection_snapshot_race_tests;
mod file_write_tests;
mod layout_sync_tests;
mod pc_tests;
mod preferences_tests;
mod process_tests;
mod profiler_concurrency_tests;
mod profiler_tests;
mod realtime_public_tests;
mod realtime_tests;
mod server_switch_tests;
mod share_capture_tests;
mod source_stream_tests;
mod shared_state_recovery_tests;
mod startup_readiness_tests;
mod state_slim_tests;
mod shell_actions_tests;
mod shell_import_tests;
mod store_allow_tests;
mod store_runtime_tests;
mod store_update_tests;
mod wallpaper_tests;
mod window_control_tests;

const MD_EDITOR: &str = include_str!("../../../apps/md-editor.json");
const MD_EDITOR_V3: &str = include_str!("tests/fixtures/md-editor-v3.json");
const MD_VIEWER: &str = include_str!("../../contract/fixtures/md-viewer.json");
const WEB_BROWSER: &str = include_str!("../../../apps/web-browser.json");

struct CaptureTestHost {
    png: Mutex<Vec<u8>>,
    web_captures: AtomicUsize,
    shell_captures: AtomicUsize,
    freeze_calls: AtomicUsize,
    unfreeze_calls: AtomicUsize,
}

impl Host for CaptureTestHost {
    fn pick_folder(&self) -> Option<PathBuf> {
        None
    }
    fn web(&self) -> Option<&dyn crate::WebHost> {
        Some(self)
    }
}

impl crate::WebHost for CaptureTestHost {
    fn attach(&self, _: &str, _: &str) -> Result<kaleidoscope_contract::WebPage, CoreError> {
        unreachable!()
    }
    fn place(&self, _: &str, _: Option<Rect>) -> Result<(), CoreError> {
        Ok(())
    }
    fn navigate(&self, _: &str, _: &str) -> Result<(), CoreError> {
        Ok(())
    }
    fn history(
        &self,
        _: &str,
        _: kaleidoscope_contract::WebHistoryAction,
    ) -> Result<(), CoreError> {
        Ok(())
    }
    fn capture(&self, _: &str) -> Result<Option<Vec<u8>>, CoreError> {
        self.web_captures.fetch_add(1, Ordering::SeqCst);
        Ok(Some(self.png.lock().unwrap().clone()))
    }
    fn capture_shell(&self) -> Result<Option<(Vec<u8>, f64)>, CoreError> {
        self.shell_captures.fetch_add(1, Ordering::SeqCst);
        Ok(Some((self.png.lock().unwrap().clone(), 1.0)))
    }
    fn detach(&self, _: &str) -> Result<(), CoreError> {
        Ok(())
    }
    fn freeze(&self) -> Result<bool, CoreError> {
        self.freeze_calls.fetch_add(1, Ordering::SeqCst);
        Ok(true)
    }
    fn unfreeze(&self) -> Result<(), CoreError> {
        self.unfreeze_calls.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

fn test_png(width: u32, height: u32) -> Vec<u8> {
    test_png_with_blue(width, height, 80)
}

fn test_png_with_blue(width: u32, height: u32, blue: u8) -> Vec<u8> {
    let image = image::RgbaImage::from_fn(width, height, |x, y| {
        image::Rgba([x as u8, y as u8, blue, 255])
    });
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(image)
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    bytes.into_inner()
}

#[derive(Default)]
struct FakeHost {
    selected: Mutex<Option<PathBuf>>,
    roots: Mutex<Vec<crate::PcRoot>>,
    opened_urls: Mutex<Vec<String>>,
    applied_themes: Mutex<Vec<kaleidoscope_contract::ThemePreference>>,
}

impl FakeHost {
    fn choose(&self, path: Option<PathBuf>) {
        *self.selected.lock().unwrap() = path;
    }
}

impl Host for FakeHost {
    fn apply_theme(&self, theme: kaleidoscope_contract::ThemePreference) {
        self.applied_themes.lock().unwrap().push(theme);
    }
    fn pick_folder(&self) -> Option<PathBuf> {
        self.selected.lock().unwrap().clone()
    }
    fn pc_roots(&self) -> Vec<crate::PcRoot> {
        self.roots.lock().unwrap().clone()
    }
    fn open_url(&self, url: &str) -> std::io::Result<()> {
        self.opened_urls.lock().unwrap().push(url.to_owned());
        Ok(())
    }
}

#[test]
fn external_links_only_open_http_or_https() {
    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let core = open_core(temp.path(), vec![], &host);
    core.handle(CoreRequest::ExternalOpen {
        window_id: None,
        url: "https://example.com/".into(),
    })
    .unwrap();
    assert_eq!(
        host.opened_urls.lock().unwrap().as_slice(),
        &["https://example.com/"]
    );
    for url in [
        "file:///tmp/test",
        "javascript:alert(1)",
        "data:text/plain,a",
    ] {
        expect_error(
            core.handle(CoreRequest::ExternalOpen {
                window_id: None,
                url: url.into(),
            }),
            ErrorCode::InvalidRequest,
        );
    }
    assert_eq!(host.opened_urls.lock().unwrap().len(), 1);
}

#[test]
fn theme_is_device_wide_and_survives_restart_and_server_switch() {
    use kaleidoscope_contract::{ServerMode, ThemePreference};
    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let core = open_core(temp.path(), vec![], &host);
    assert_eq!(snapshot(&core).theme, ThemePreference::System);
    core.handle(CoreRequest::ThemeSet { theme: ThemePreference::Dark }).unwrap();
    assert_eq!(snapshot(&core).theme, ThemePreference::Dark);
    assert_eq!(core.theme(), ThemePreference::Dark);
    assert_eq!(host.applied_themes.lock().unwrap().as_slice(), &[ThemePreference::Dark]);

    // 서버를 바꾸면 서버별 상태는 갈아 끼우지만 테마는 그대로다.
    let remote = LinkFile {
        revoked: false,
        format: 1,
        mode: ServerMode::Remote,
        server_url: "https://remote.example".into(),
        device_id: "device".into(),
        device_name: "시험".into(),
        token: "token".into(),
    };
    crate::server_switch::activate(&core.inner, remote, 0).unwrap();
    assert_eq!(snapshot(&core).theme, ThemePreference::Dark);
    drop(core);

    let reopened = open_core(temp.path(), vec![], &host);
    assert_eq!(snapshot(&reopened).theme, ThemePreference::Dark);
}

fn open_core(data_dir: &Path, definitions: Vec<String>, host: &Arc<FakeHost>) -> Core {
    Core::open(
        CoreConfig {
            media_origin: None,
            cache_dir: None,
            embedded_server: None,
            data_dir: data_dir.to_path_buf(),
            seed_definitions: definitions,
            server_url: "http://127.0.0.1:4219".into(),
            device_name: "test-device".into(),
        },
        host.clone(),
    )
    .unwrap()
}

#[test]
fn startup_removes_the_legacy_local_agent_directory() {
    let temp = TempDir::new().unwrap();
    let legacy = temp.path().join("local-agent");
    fs::create_dir_all(&legacy).unwrap();
    fs::write(legacy.join("old-record.json"), "old conversation").unwrap();

    let _core = open_core(temp.path(), vec![], &Arc::new(FakeHost::default()));

    assert!(!legacy.exists());
}

#[test]
fn link_start_reads_http_200_body_as_response_read_failure() {
    use std::io::Write;
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let worker = thread::spawn(move || {
        let (mut connection, _) = listener.accept().unwrap();
        let mut reader = std::io::BufReader::new(connection.try_clone().unwrap());
        let mut line = String::new();
        loop {
            line.clear();
            reader.read_line(&mut line).unwrap();
            if line == "\r\n" {
                break;
            }
        }
        connection
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\nConnection: close\r\n\r\n{}")
            .unwrap();
    });
    let temp = TempDir::new().unwrap();
    let core = Core::open(
        CoreConfig {
            media_origin: None,
            cache_dir: None,
            embedded_server: None,
            data_dir: temp.path().to_path_buf(),
            seed_definitions: vec![],
            server_url: format!("http://{address}"),
            device_name: "test-device".into(),
        },
        Arc::new(FakeHost::default()),
    )
    .unwrap();

    let error = core
        .handle(CoreRequest::LinkStart { server_url: None })
        .unwrap_err();

    assert_eq!(
        error.id.as_deref(),
        Some("CONN_LINK_START_RESPONSE_READ_FAILED")
    );
    assert_ne!(error.id.as_deref(), Some("CONN_LINK_START_REJECTED"));
    worker.join().unwrap();
}

fn test_definition(raw: &str) -> String {
    let definition: Value = serde_json::from_str(raw).unwrap();
    let id = definition["id"].as_str().unwrap();
    raw.replacen(
        &format!("\"id\": \"{id}\""),
        &format!("\"id\": \"test-{id}\""),
        1,
    )
}

fn seeded_core(data_dir: &Path, host: &Arc<FakeHost>) -> Core {
    open_core(data_dir, vec![test_definition(MD_EDITOR)], host)
}

fn snapshot(core: &Core) -> ShellSnapshot {
    match core.handle(CoreRequest::StateGet {}).unwrap() {
        CoreReply::StateGet { snapshot, .. } => snapshot,
        reply => panic!("unexpected reply: {reply:?}"),
    }
}

#[test]
fn builtin_apps_exist_without_a_registry_and_reject_local_import() {
    let temp = TempDir::new().unwrap();
    let core = open_core(temp.path(), vec![], &Arc::new(FakeHost::default()));
    let apps = snapshot(&core).shared.apps;
    for (id, version) in [
        ("profiler", 7),
        ("agent", 20),
        ("explorer", 5),
        ("md-editor", 6),
        ("html-report", 4),
        ("web-browser", 3),
        ("calculator", 4),
        ("weather", 5),
        ("store", 10),
    ] {
        assert!(apps
            .iter()
            .any(|app| app.id == id && app.current_version == version));
    }
    assert_eq!(apps.len(), 9);
    let error = core
        .handle(CoreRequest::AppImport {
            definition_json: MD_EDITOR.into(),
        })
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidAppDefinition);
}

#[test]
fn store_install_restores_window_whose_app_cache_was_removed() {
    let temp = TempDir::new().unwrap();
    let core = open_core(temp.path(), vec![], &Arc::new(FakeHost::default()));
    let (_, desktop) = active_ids(&core);
    let source_window = open_window(&core, &desktop, "agent");
    let received = {
        let mut state = core.inner.state.lock().unwrap();
        let mut app = state.shared.apps.iter().find(|item| item.id == "agent").unwrap().clone();
        app.id = "market".into();
        app.current_version = 1;
        app.origin = Some(kaleidoscope_contract::store::StoreOrigin {
            store_url: "https://example.com/store".into(), store_app_id: "market".into(),
            release: 1, digest: "digest".into(),
        });
        app.installed_version = Some(1);
        let definition = kaleidoscope_contract::validate::parse_app_definition(
            include_str!("../../../tests/fixtures/store-apps/market.json")
        ).unwrap();
        let version = AppVersion { app_id: "market".into(), version: 1, definition, created_at: "now".into() };
        let mut window = state.shared.windows.iter().find(|item| item.id == source_window).unwrap().clone();
        window.id = "market-window".into();
        window.app_id = "market".into();
        window.app_version = 3;
        window.state.insert("asset".into(), json!("ETH"));
        state.shared.windows.push(window);
        RegistryApp { app, version, fingerprint: None }
    };
    let (tx, rx) = mpsc::channel();
    core.subscribe(Box::new(move |event| {
        if let CoreEvent::StateChanged { snapshot, .. } = event {
            tx.send(snapshot.clone()).unwrap();
        }
    }));
    assert!(crate::registry_events::apply_event(
        &core.inner,
        0,
        DeviceEvent::AppPublished { app: received, open: false, workspace_id: None },
    ));
    let emitted = rx.recv_timeout(Duration::from_secs(1)).unwrap();
    let restored = emitted.shared.windows.iter().find(|item| item.id == "market-window").unwrap();
    assert_eq!(restored.app_version, 1);
    assert_eq!(restored.state.get("asset"), Some(&json!("ETH")));
    assert!(rx.try_recv().is_err());
}

#[test]
fn store_moved_builtin_cache_is_removed_without_closing_windows() {
    let temp = TempDir::new().unwrap();
    let core = open_core(temp.path(), vec![], &Arc::new(FakeHost::default()));
    let (_, desktop) = active_ids(&core);
    let source_window = open_window(&core, &desktop, "agent");
    let mut state = core.inner.state.lock().unwrap();
    let mut app = state.shared.apps.iter().find(|app| app.id == "agent").unwrap().clone();
    app.id = "market".into();
    app.current_version = 3;
    let mut version = state.shared.app_versions.iter().find(|item| item.app_id == "agent").unwrap().clone();
    version.app_id = "market".into();
    version.version = 3;
    let mut window = state.shared.windows.iter().find(|item| item.id == source_window).unwrap().clone();
    window.id = "market-window".into();
    window.app_id = "market".into();
    window.app_version = 3;
    window.state.insert("asset".into(), json!("ETH"));
    state.shared.apps.push(app.clone());
    std::sync::Arc::make_mut(&mut state.shared.app_versions).push(version.clone());
    state.shared.windows.push(window.clone());
    state.device.pc_access.push(kaleidoscope_contract::PcAccess {
        app_id: "market".into(), permission: "test".into(), granted_at: "now".into(),
    });

    crate::app_commands::ensure_builtin(&mut state);
    assert!(!state.shared.apps.iter().any(|item| item.id == "market"));
    assert!(!state.shared.app_versions.iter().any(|item| item.app_id == "market"));
    assert!(state.shared.windows.contains(&window));
    assert!(state.device.pc_access.iter().any(|item| item.app_id == "market"));

    app.origin = Some(kaleidoscope_contract::store::StoreOrigin {
        store_url: "https://example.com/store".into(), store_app_id: "market".into(),
        release: 1, digest: "digest".into(),
    });
    app.installed_version = Some(3);
    state.shared.apps.push(app.clone());
    std::sync::Arc::make_mut(&mut state.shared.app_versions).push(version.clone());
    crate::app_commands::ensure_builtin(&mut state);
    assert!(state.shared.apps.contains(&app));
    assert!(state.shared.app_versions.contains(&version));
    assert!(state.shared.windows.contains(&window));
}

#[test]
fn store_builtin_version_10_upgrades_saved_v7_definition_and_open_window() {
    let temp = TempDir::new().unwrap();
    let core = open_core(temp.path(), vec![], &Arc::new(FakeHost::default()));
    let (_, desktop) = active_ids(&core);
    let window_id = open_window(&core, &desktop, "store");
    let mut state = core.inner.state.lock().unwrap();
    state
        .shared
        .apps
        .iter_mut()
        .find(|app| app.id == "store")
        .unwrap()
        .current_version = 7;
    {
        let version = std::sync::Arc::make_mut(&mut state.shared.app_versions)
            .iter_mut()
            .find(|item| item.app_id == "store")
            .unwrap();
        version.version = 7;
        version.definition.single_window = false;
        version.definition.requires.blocks =
            kaleidoscope_contract::SINGLE_WINDOW_BLOCK_SET_VERSION - 1;
    }
    state
        .shared
        .windows
        .iter_mut()
        .find(|window| window.id == window_id)
        .unwrap()
        .app_version = 7;

    crate::app_commands::ensure_builtin(&mut state);

    let app = state.shared.apps.iter().find(|app| app.id == "store").unwrap();
    assert_eq!(app.current_version, 10);
    let store_versions: Vec<_> = state
        .shared
        .app_versions
        .iter()
        .filter(|item| item.app_id == "store")
        .collect();
    assert_eq!(store_versions.len(), 1);
    assert_eq!(store_versions[0].version, 10);
    assert!(store_versions[0].definition.single_window);
    let window = state
        .shared
        .windows
        .iter()
        .find(|window| window.id == window_id)
        .unwrap();
    assert_eq!(window.app_version, 10);
}

#[test]
fn retired_builtin_is_removed_from_existing_device_state() {
    let temp = TempDir::new().unwrap();
    let folder = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    host.choose(Some(folder.path().into()));
    let core = open_core(temp.path(), vec![], &host);
    core.handle(CoreRequest::AppImport {
        definition_json: MD_VIEWER.into(),
    })
    .unwrap();
    let (_, desktop) = active_ids(&core);
    let window = open_window(&core, &desktop, "md-viewer");
    core.handle(CoreRequest::FilesPickFolder {
        window_id: window.clone(),
        permission: "docs".into(),
    })
    .unwrap();
    assert!(snapshot(&core)
        .device
        .grants
        .iter()
        .any(|grant| grant.window_id == window));
    drop(core);
    let reopened = open_core(temp.path(), vec![], &host);
    let snapshot = snapshot(&reopened);
    assert!(!snapshot.shared.apps.iter().any(|app| app.id == "md-viewer"));
    assert!(!snapshot
        .shared
        .app_versions
        .iter()
        .any(|version| version.app_id == "md-viewer"));
    assert!(!snapshot.shared.windows.iter().any(|item| item.id == window));
    assert!(!snapshot
        .device
        .grants
        .iter()
        .any(|grant| grant.window_id == window));
}

#[test]
fn retired_builtin_slackbot_is_removed_independently_of_md_viewer() {
    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let core = open_core(temp.path(), vec![], &host);
    let (_, desktop) = active_ids(&core);
    let source_window = open_window(&core, &desktop, "agent");
    let mut state = core.inner.state.lock().unwrap();
    let mut app = state
        .shared
        .apps
        .iter()
        .find(|app| app.id == "agent")
        .unwrap()
        .clone();
    app.id = "slackbot".into();
    let mut version = state
        .shared
        .app_versions
        .iter()
        .find(|version| version.app_id == "agent")
        .unwrap()
        .clone();
    version.app_id = "slackbot".into();
    let mut window = state
        .shared
        .windows
        .iter()
        .find(|window| window.id == source_window)
        .unwrap()
        .clone();
    window.id = "retired-slackbot-window".into();
    window.app_id = "slackbot".into();
    state.shared.apps.retain(|app| app.id != "slackbot");
    std::sync::Arc::make_mut(&mut state.shared.app_versions)
        .retain(|version| version.app_id != "slackbot");
    state.shared.apps.push(app);
    std::sync::Arc::make_mut(&mut state.shared.app_versions).push(version);
    state.shared.windows.push(window.clone());
    state
        .device
        .pc_access
        .push(kaleidoscope_contract::PcAccess {
            app_id: "slackbot".into(),
            permission: "test".into(),
            granted_at: "now".into(),
        });
    crate::storage::save_state(temp.path(), &state.shared, &state.device).unwrap();
    drop(state);
    drop(core);
    let reopened = open_core(temp.path(), vec![], &host);
    let current = snapshot(&reopened);
    assert!(!current.shared.apps.iter().any(|app| app.id == "slackbot"));
    assert!(!current
        .shared
        .app_versions
        .iter()
        .any(|version| version.app_id == "slackbot"));
    assert!(!current
        .device
        .pc_access
        .iter()
        .any(|access| access.app_id == "slackbot"));
    assert!(!current
        .shared
        .windows
        .iter()
        .any(|item| item.id == window.id));

    let mut state = reopened.inner.state.lock().unwrap();
    let mut md_viewer = state
        .shared
        .apps
        .iter()
        .find(|app| app.id == "agent")
        .unwrap()
        .clone();
    md_viewer.id = "md-viewer".into();
    state.shared.apps.push(md_viewer);
    state.shared.windows.push(window.clone());
    crate::app_commands::remove_retired_windows(&mut state, true);
    assert!(!state.shared.windows.iter().any(|item| item.id == window.id));
    assert!(state
        .sync
        .contains(crate::sync_state::EntityKind::Window, &window.id));
}

#[test]
fn retired_window_deletion_wins_over_the_next_server_snapshot() {
    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let core = open_core(temp.path(), vec![], &host);
    core.handle(CoreRequest::AppImport {
        definition_json: MD_VIEWER.into(),
    })
    .unwrap();
    let (_, desktop) = active_ids(&core);
    let window = open_window(&core, &desktop, "md-viewer");
    let previous = snapshot(&core).shared;
    crate::storage::save_link(temp.path(), &connected_link_file()).unwrap();
    drop(core);
    let reopened = open_core_with_client(temp.path(), vec![], &host, registry_client());
    let mut state = reopened.inner.state.lock().unwrap();
    assert!(state
        .sync
        .contains(crate::sync_state::EntityKind::Window, &window));
    crate::layout_apply::apply_snapshot(
        &mut state,
        "device-id",
        kaleidoscope_contract::registry::LayoutChanges {
            workspaces: previous.workspaces,
            desktops: previous.desktops,
            windows: previous.windows,
            ..Default::default()
        },
    );
    assert!(!state.shared.windows.iter().any(|item| item.id == window));
}

#[test]
fn retired_windows_from_another_device_are_deleted_during_sync() {
    let remote_dir = TempDir::new().unwrap();
    let local_dir = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let remote = open_core(remote_dir.path(), vec![], &host);
    remote
        .handle(CoreRequest::AppImport {
            definition_json: MD_VIEWER.into(),
        })
        .unwrap();
    let (_, desktop) = active_ids(&remote);
    let remote_window = open_window(&remote, &desktop, "md-viewer");
    let layout = snapshot(&remote).shared;
    let local = open_core(local_dir.path(), vec![], &host);
    let mut state = local.inner.state.lock().unwrap();
    state.sync.merged = true;
    crate::layout_apply::apply_snapshot(
        &mut state,
        "device-id",
        kaleidoscope_contract::registry::LayoutChanges {
            workspaces: layout.workspaces,
            desktops: layout.desktops,
            windows: layout.windows.clone(),
            ..Default::default()
        },
    );
    assert!(!state
        .shared
        .windows
        .iter()
        .any(|item| item.id == remote_window));
    assert!(state
        .sync
        .contains(crate::sync_state::EntityKind::Window, &remote_window));
    let mut later = layout.windows[0].clone();
    later.id = "another-retired-window".into();
    crate::layout_apply::apply_changes(
        &mut state,
        kaleidoscope_contract::registry::LayoutChanges {
            windows: vec![later.clone()],
            ..Default::default()
        },
    );
    assert!(!state.shared.windows.iter().any(|item| item.id == later.id));
    assert!(state
        .sync
        .contains(crate::sync_state::EntityKind::Window, &later.id));
}

#[test]
fn builtin_agent_reads_defaults_before_linking() {
    let temp = TempDir::new().unwrap();
    let core = open_core(temp.path(), vec![], &Arc::new(FakeHost::default()));
    let (_, desktop) = active_ids(&core);
    let window = open_window(&core, &desktop, "agent");
    let value = crate::app_storage::read(&core.inner, &window, "agents").unwrap();
    assert!(!value.exists);
    assert_eq!(value.revision, None);
    assert!(!value.content.as_array().unwrap().is_empty());
    let state = snapshot(&core);
    let definition = &state
        .shared
        .app_versions
        .iter()
        .find(|version| version.app_id == "agent" && version.version == 20)
        .unwrap()
        .definition;
    assert_eq!(definition.requires.blocks, 68);
    assert_eq!(
        definition
            .client
            .as_ref()
            .unwrap()
            .process_permissions
            .as_deref(),
        Some(["run".to_owned(), "install".to_owned()].as_slice())
    );
}

#[test]
fn builtin_window_state_survives_restart_at_the_same_version() {
    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let core = open_core(temp.path(), vec![], &host);
    let (_, desktop) = active_ids(&core);
    let window_id = open_window(&core, &desktop, "explorer");
    core.handle(CoreRequest::WindowSetState {
        window_id: window_id.clone(),
        state: BTreeMap::from([
            ("folder".into(), json!("x")),
            ("view".into(), json!("details")),
        ]),
    })
    .unwrap();
    let before = snapshot(&core)
        .shared
        .windows
        .into_iter()
        .find(|w| w.id == window_id)
        .unwrap();
    assert_eq!(before.app_version, 5);
    drop(core);
    let reopened = open_core(temp.path(), vec![], &host);
    let after = snapshot(&reopened)
        .shared
        .windows
        .into_iter()
        .find(|w| w.id == window_id)
        .unwrap();
    assert_eq!(before, after);
    assert_eq!(snapshot(&reopened).shared.apps.len(), 9);
}

#[test]
fn builtin_md_editor_v3_window_migrates_current_file_on_restart() {
    let temp = TempDir::new().unwrap();
    let data_dir = temp.path().join("data");
    let host = Arc::new(FakeHost::default());
    let core = open_core(&data_dir, vec![], &host);
    let (_, desktop) = active_ids(&core);
    let window_id = open_window(&core, &desktop, "md-editor");
    let old_definition: kaleidoscope_contract::AppDefinition =
        serde_json::from_str(MD_EDITOR_V3).unwrap();
    {
        let mut state = core.inner.state.lock().unwrap();
        let app = state
            .shared
            .apps
            .iter_mut()
            .find(|app| app.id == "md-editor")
            .unwrap();
        app.current_version = 3;
        std::sync::Arc::make_mut(&mut state.shared.app_versions)
            .retain(|version| version.app_id != "md-editor");
        std::sync::Arc::make_mut(&mut state.shared.app_versions).push(AppVersion {
            app_id: "md-editor".into(),
            version: 3,
            definition: old_definition,
            created_at: "old-v3".into(),
        });
        let window = state
            .shared
            .windows
            .iter_mut()
            .find(|window| window.id == window_id)
            .unwrap();
        window.app_version = 3;
        window.state = BTreeMap::from([("current_file".into(), json!("notes/a.md"))]);
        crate::storage::save_state(&data_dir, &state.shared, &state.device).unwrap();
    }
    core.shutdown();
    drop(core);

    let reopened = open_core(&data_dir, vec![], &host);
    let snapshot = snapshot(&reopened);
    let app = snapshot
        .shared
        .apps
        .iter()
        .find(|app| app.id == "md-editor")
        .unwrap();
    let window = snapshot
        .shared
        .windows
        .iter()
        .find(|window| window.id == window_id)
        .unwrap();
    assert_eq!(app.current_version, 6);
    assert_eq!(window.app_version, 6);
    assert_eq!(
        window.state.get("source").and_then(Value::as_f64),
        Some(1.0)
    );
    assert_eq!(window.state.get("current_file"), Some(&json!("notes/a.md")));
    assert_eq!(window.state.get("current_document"), Some(&json!(null)));
    reopened.shutdown();
}

#[test]
fn registry_events_remove_personal_apps_but_preserve_builtins() {
    let temp = TempDir::new().unwrap();
    let core = open_core(temp.path(), vec![], &Arc::new(FakeHost::default()));
    let mut personal: Value = serde_json::from_str(MD_VIEWER).unwrap();
    personal["id"] = json!("personal-viewer");
    let mut forged: Value = serde_json::from_str(MD_EDITOR).unwrap();
    forged["name"] = json!("바뀐 이름");
    {
        let mut state = core.inner.state.lock().unwrap();
        assert!(crate::app_commands::import_registry(
            &mut state,
            registry_app(1, &personal.to_string())
        ));
        assert!(!crate::app_commands::import_registry(
            &mut state,
            registry_app(9, &forged.to_string())
        ));
    }
    assert!(crate::registry_events::apply_event(
        &core.inner,
        0,
        DeviceEvent::AppDeleted {
            app_id: "personal-viewer".into()
        }
    ));
    assert!(!snapshot(&core)
        .shared
        .apps
        .iter()
        .any(|app| app.id == "personal-viewer"));
    {
        let mut state = core.inner.state.lock().unwrap();
        assert!(crate::app_commands::import_registry(
            &mut state,
            registry_app(1, &personal.to_string())
        ));
    }
    assert!(crate::registry_events::apply_event(
        &core.inner,
        0,
        DeviceEvent::AppsSnapshot {
            apps: vec![registry_app(9, &forged.to_string())],
            deleted: vec!["personal-viewer".into(), "md-editor".into()]
        }
    ));
    let state = snapshot(&core).shared;
    assert!(!state.apps.iter().any(|app| app.id == "personal-viewer"));
    assert!(state
        .apps
        .iter()
        .any(|app| app.id == "md-editor" && app.current_version == 6 && app.name != "바뀐 이름"));
}

#[test]
fn 대화_삭제는_현재_snapshot과_미전송_없는_작업_정본에서만_판정한다() {
    let temp = TempDir::new().unwrap();
    let core = open_core(temp.path(), vec![], &Arc::new(FakeHost::default()));
    let inner = &core.inner;
    {
        let mut state = inner.state.lock().unwrap();
        state.link = LinkStatus::Connected {
            mode: kaleidoscope_contract::ServerMode::Remote,
            server_url: "test".into(),
            device_name: "test".into(),
        };
    }
    inner.layout_connection_epoch.store(1, Ordering::SeqCst);
    assert!(!crate::conversation_reconcile::safe_to_archive(
        inner, 1, "deleted"
    ));
    inner.conversation_snapshot_epoch.store(1, Ordering::SeqCst);
    assert!(crate::conversation_reconcile::safe_to_archive(
        inner, 1, "deleted"
    ));
    {
        let mut state = inner.state.lock().unwrap();
        let live = state.shared.workspaces[0].id.clone();
        assert!(!state.shared.workspaces.is_empty());
        state
            .sync
            .mark(crate::sync_state::EntityKind::Workspace, &live);
    }
    assert!(!crate::conversation_reconcile::safe_to_archive(
        inner, 1, "deleted"
    ));
    {
        let mut state = inner.state.lock().unwrap();
        state.sync.pending.clear();
        let live = state.shared.workspaces[0].id.clone();
        drop(state);
        assert!(!crate::conversation_reconcile::safe_to_archive(
            inner, 1, &live
        ));
    }
    inner.state.lock().unwrap().shared.workspaces.clear();
    assert!(!crate::conversation_reconcile::safe_to_archive(
        inner, 1, "deleted"
    ));
}

#[test]
fn share_legacy_stored_permission_starts_off_and_does_not_upload() {
    let temp = TempDir::new().unwrap();
    let data_dir = temp.path().join("data");
    let host = Arc::new(FakeHost::default());
    let client = registry_client();
    let core = open_core_with_client(
        &data_dir,
        vec![test_definition(MD_EDITOR)],
        &host,
        Arc::clone(&client),
    );
    let (_, desktop_id) = active_ids(&core);
    let window_id = open_window(&core, &desktop_id, "test-md-editor");
    drop(core);

    let path = data_dir.join("state.json");
    let mut stored: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    stored["desktops"][0]["sharing"] = json!([window_id.clone()]);
    fs::write(&path, serde_json::to_vec(&stored).unwrap()).unwrap();
    assert!(crate::storage::load_shared(&data_dir).unwrap().desktops[0]
        .sharing
        .is_empty());

    let reopened = open_core_with_client(
        &data_dir,
        vec![test_definition(MD_EDITOR)],
        &host,
        Arc::clone(&client),
    );
    mark_connected(&reopened);
    crate::share::on_connected(&reopened.inner);
    assert!(snapshot(&reopened).sharing.is_empty());
    assert!(snapshot(&reopened).shared.desktops[0].sharing.is_empty());
    reopened
        .handle(CoreRequest::ShareView {
            window_id,
            view: kaleidoscope_contract::VisibleView {
                text: "보내면 안 되는 글".into(),
                visual: false,
                occluded: false,
                image_base64: None,
                bounds: Rect {
                    x: 0,
                    y: 0,
                    width: 100,
                    height: 80,
                },
            },
        })
        .unwrap();
    assert!(client.share_puts.lock().unwrap().is_empty());
}

#[test]
fn share_set_updates_snapshot_once_and_share_view_validates_size() {
    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let core = open_core(
        &temp.path().join("data"),
        vec![test_definition(MD_EDITOR)],
        &host,
    );
    let (_, desktop_id) = active_ids(&core);
    let window_id = open_window(&core, &desktop_id, "test-md-editor");
    let (tx, rx) = mpsc::channel();
    core.subscribe(Box::new(move |event| {
        let _ = tx.send(event.clone());
    }));

    core.handle(CoreRequest::ShareSet {
        window_id: window_id.clone(),
        on: true,
    })
    .unwrap();
    assert_eq!(snapshot(&core).sharing, vec![window_id.clone()]);
    assert!(matches!(
        rx.recv_timeout(Duration::from_secs(1)).unwrap(),
        CoreEvent::StateChanged { .. }
    ));
    core.handle(CoreRequest::ShareSet {
        window_id: window_id.clone(),
        on: true,
    })
    .unwrap();
    assert!(rx.try_recv().is_err());

    let oversized_view = || kaleidoscope_contract::VisibleView {
        text: "x".repeat(kaleidoscope_contract::SHARE_TEXT_MAX_BYTES + 1),
        visual: false,
        occluded: false,
        image_base64: None,
        bounds: Rect {
            x: 0,
            y: 0,
            width: 10,
            height: 10,
        },
    };
    expect_error(
        core.handle(CoreRequest::ShareView {
            window_id: "missing-window".into(),
            view: oversized_view(),
        }),
        ErrorCode::NotFound,
    );
    expect_error(
        core.handle(CoreRequest::ShareView {
            window_id: window_id.clone(),
            view: oversized_view(),
        }),
        ErrorCode::InvalidRequest,
    );

    core.handle(CoreRequest::ShareSet {
        window_id: window_id.clone(),
        on: false,
    })
    .unwrap();
    assert!(snapshot(&core).sharing.is_empty());
    assert!(matches!(
        rx.recv_timeout(Duration::from_secs(1)).unwrap(),
        CoreEvent::StateChanged { .. }
    ));
    core.handle(CoreRequest::ShareView {
        window_id,
        view: oversized_view(),
    })
    .unwrap();
}

#[test]
fn shared_view_delivery_baselines_are_separate_for_each_app() {
    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let core = seeded_core(temp.path(), &host);
    let (workspace, desktop) = active_ids(&core);
    let window = open_window(&core, &desktop, "test-md-editor");
    core.handle(CoreRequest::ShareSet {
        window_id: window.clone(),
        on: true,
    })
    .unwrap();
    core.handle(CoreRequest::ShareView {
        window_id: window,
        view: kaleidoscope_contract::VisibleView {
            text: "보이는 내용".into(),
            visual: false,
            occluded: false,
            image_base64: None,
            bounds: Rect {
                x: 0,
                y: 0,
                width: 100,
                height: 100,
            },
        },
    })
    .unwrap();
    let first = crate::share::prepare_text(&core.inner, &workspace, "app-a").unwrap();
    assert!(first.0.contains("새로 같이 봄"));
    crate::share::mark_sent_text(&core.inner, "app-a", first.1);
    assert!(crate::share::prepare_text(&core.inner, &workspace, "app-a")
        .unwrap()
        .0
        .contains("그대로"));
    assert!(crate::share::prepare_text(&core.inner, &workspace, "app-b")
        .unwrap()
        .0
        .contains("새로 같이 봄"));
}

#[test]
fn shared_view_baselines_survive_core_restart() {
    let temp = TempDir::new().unwrap();
    let data_dir = temp.path().join("data");
    let host = Arc::new(CaptureTestHost {
        png: Mutex::new(test_png(8, 8)),
        web_captures: AtomicUsize::new(0),
        shell_captures: AtomicUsize::new(0),
        freeze_calls: AtomicUsize::new(0),
        unfreeze_calls: AtomicUsize::new(0),
    });
    let open = || {
        Core::open(
            CoreConfig {
                media_origin: None,
                cache_dir: None,
                embedded_server: None,
                data_dir: data_dir.clone(),
                seed_definitions: vec![test_definition(MD_EDITOR)],
                server_url: "http://127.0.0.1:4219".into(),
                device_name: "test-device".into(),
            },
            host.clone(),
        )
        .unwrap()
    };
    let core = open();
    let (workspace, desktop_id) = active_ids(&core);
    let window = open_window(&core, &desktop_id, "test-md-editor");
    core.handle(CoreRequest::ShareSet {
        window_id: window.clone(),
        on: true,
    })
    .unwrap();
    core.handle(CoreRequest::ShareView {
        window_id: window.clone(),
        view: kaleidoscope_contract::VisibleView {
            text: "첫 화면".into(),
            visual: true,
            occluded: false,
            image_base64: None,
            bounds: Rect {
                x: 0,
                y: 0,
                width: 8,
                height: 8,
            },
        },
    })
    .unwrap();
    let first = crate::share::prepare_text(&core.inner, &workspace, "thread").unwrap();
    assert!(first.0.contains("새로 같이 봄"));
    crate::share::mark_sent_text(&core.inner, "thread", first.1);
    let (attachments, visuals) =
        crate::share::capture_for_send(&core.inner, &workspace, "thread", 0, 0);
    assert_eq!(attachments.len(), 1);
    crate::share::mark_sent_visuals(&core.inner, "thread", visuals);

    let before_restart = snapshot(&core);
    assert_eq!(before_restart.sharing, vec![window.clone()]);
    assert!(before_restart.shared.desktops[0].sharing.is_empty());
    let context = &before_restart.shared.desktops[0].last_sent_context["thread"][&window];
    assert_eq!(context.app_name.as_deref(), Some("마크다운 편집기"));
    assert_eq!(context.text.as_deref(), Some("첫 화면"));
    assert!(context.visual_hash.is_some());
    drop(core);

    let reopened = open();
    let after_restart = snapshot(&reopened);
    assert!(after_restart.sharing.is_empty());
    assert!(after_restart.shared.desktops[0].sharing.is_empty());
    assert!(
        crate::share::prepare_text(&reopened.inner, &workspace, "thread")
            .unwrap()
            .0
            .contains("같이 보기 끝")
    );

    reopened
        .handle(CoreRequest::ShareSet {
            window_id: window.clone(),
            on: true,
        })
        .unwrap();

    reopened
        .handle(CoreRequest::ShareView {
            window_id: window.clone(),
            view: kaleidoscope_contract::VisibleView {
                text: "첫 화면".into(),
                visual: true,
                occluded: false,
                image_base64: None,
                bounds: Rect {
                    x: 0,
                    y: 0,
                    width: 8,
                    height: 8,
                },
            },
        })
        .unwrap();
    assert!(
        crate::share::prepare_text(&reopened.inner, &workspace, "thread")
            .unwrap()
            .0
            .contains("그대로")
    );
    let (same_attachments, _) =
        crate::share::capture_for_send(&reopened.inner, &workspace, "thread", 0, 0);
    assert_eq!(same_attachments.len(), 1);

    reopened
        .handle(CoreRequest::ShareView {
            window_id: window.clone(),
            view: kaleidoscope_contract::VisibleView {
                text: "바뀐 화면".into(),
                visual: true,
                occluded: false,
                image_base64: None,
                bounds: Rect {
                    x: 0,
                    y: 0,
                    width: 8,
                    height: 8,
                },
            },
        })
        .unwrap();
    let changed = crate::share::prepare_text(&reopened.inner, &workspace, "thread").unwrap();
    assert!(changed.0.contains("바뀜"));
    crate::share::mark_sent_text(&reopened.inner, "thread", changed.1);

    *host.png.lock().unwrap() = test_png_with_blue(8, 8, 200);
    let (changed_attachments, visuals) =
        crate::share::capture_for_send(&reopened.inner, &workspace, "thread", 0, 0);
    assert_eq!(changed_attachments.len(), 1);
    crate::share::mark_sent_visuals(&reopened.inner, "thread", visuals);

    reopened
        .handle(CoreRequest::WindowClose {
            window_id: window.clone(),
        })
        .unwrap();
    let closed = snapshot(&reopened);
    assert!(closed.shared.desktops[0].sharing.is_empty());
    let context = &closed.shared.desktops[0].last_sent_context["thread"][&window];
    assert!(context.app_name.is_some());
    assert!(context.text.is_some());
    assert!(context.visual_hash.is_none());
}

#[test]
fn legacy_share_block_is_removed_from_user_items_only() {
    use kaleidoscope_contract::conversation::{ConversationItem, ConversationItemKind};

    let block = kaleidoscope_data::share::build_share_block(
        &[kaleidoscope_data::share::View {
            window_id: "window-1234".into(),
            app_name: "작업 PAS".into(),
            text: "옛 같이 보기 글".into(),
        }],
        &std::collections::BTreeMap::new(),
    )
    .unwrap()
    .0;
    let text = format!("오 이거 이제 보여?\n\n{block}");
    let mut user = ConversationItem {
        id: "legacy".into(),
        kind: ConversationItemKind::User,
        text: text.clone(),
        at: "now".into(),
        attachments: vec![],
    };
    crate::share::strip_legacy_share_from_item(&mut user);
    assert_eq!(user.text, "오 이거 이제 보여?");

    let mut assistant = ConversationItem {
        kind: ConversationItemKind::Assistant,
        ..user.clone()
    };
    assistant.text = text.clone();
    crate::share::strip_legacy_share_from_item(&mut assistant);
    assert_eq!(assistant.text, text);

    assert_eq!(
        kaleidoscope_data::share::strip_legacy_share_block(
            "앞 <kaleidoscope-share>중간</kaleidoscope-share> 뒤"
        ),
        "앞 <kaleidoscope-share>중간</kaleidoscope-share> 뒤"
    );
}

#[test]
fn share_view_uploads_once_and_unlink_clears_server_but_keeps_local_toggle() {
    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let client = registry_client();
    let core = open_core_with_client(
        &temp.path().join("data"),
        vec![test_definition(MD_EDITOR)],
        &host,
        client.clone(),
    );
    mark_connected(&core);
    let (_, desktop_id) = active_ids(&core);
    let window_id = open_window(&core, &desktop_id, "test-md-editor");
    core.handle(CoreRequest::ShareSet {
        window_id: window_id.clone(),
        on: true,
    })
    .unwrap();
    let view = kaleidoscope_contract::VisibleView {
        text: "visible text".into(),
        visual: false,
        occluded: false,
        image_base64: None,
        bounds: Rect {
            x: 0,
            y: 0,
            width: 200,
            height: 100,
        },
    };
    core.handle(CoreRequest::ShareView {
        window_id: window_id.clone(),
        view: view.clone(),
    })
    .unwrap();
    core.handle(CoreRequest::ShareView {
        window_id: window_id.clone(),
        view,
    })
    .unwrap();
    assert_eq!(client.share_puts.lock().unwrap().len(), 1);
    assert_eq!(
        client.share_puts.lock().unwrap()[0].1.workspace_id,
        active_ids(&core).0
    );

    core.handle(CoreRequest::LinkUnlink {}).unwrap();
    assert_eq!(
        *client.share_deletes.lock().unwrap(),
        vec![window_id.clone()]
    );
    assert_eq!(snapshot(&core).sharing, vec![window_id]);
}

#[test]
fn share_offline_delete_replays_on_reconnect_and_closed_window_is_removed() {
    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let client = registry_client();
    let core = open_core_with_client(
        &temp.path().join("data"),
        vec![test_definition(MD_EDITOR)],
        &host,
        Arc::clone(&client),
    );
    let (_, desktop_id) = active_ids(&core);
    let window_id = open_window(&core, &desktop_id, "test-md-editor");
    core.handle(CoreRequest::ShareSet {
        window_id: window_id.clone(),
        on: true,
    })
    .unwrap();
    core.handle(CoreRequest::ShareSet {
        window_id: window_id.clone(),
        on: false,
    })
    .unwrap();
    assert!(client.share_deletes.lock().unwrap().is_empty());
    mark_connected(&core);
    crate::share::on_connected(&core.inner);
    assert_eq!(
        *client.share_deletes.lock().unwrap(),
        vec![window_id.clone()]
    );

    core.handle(CoreRequest::ShareSet {
        window_id: window_id.clone(),
        on: true,
    })
    .unwrap();
    let view = kaleidoscope_contract::VisibleView {
        text: "latest".into(),
        visual: false,
        occluded: false,
        image_base64: None,
        bounds: Rect {
            x: 0,
            y: 0,
            width: 100,
            height: 80,
        },
    };
    core.handle(CoreRequest::ShareView {
        window_id: window_id.clone(),
        view,
    })
    .unwrap();
    assert_eq!(client.share_puts.lock().unwrap().len(), 1);
    crate::share::on_connected(&core.inner);
    assert_eq!(client.share_puts.lock().unwrap().len(), 2);

    let workspace_id = active_ids(&core).0;
    let desktop = match core
        .handle(CoreRequest::DesktopCreate {
            workspace_id,
            name: "삭제 대상".into(),
        })
        .unwrap()
    {
        CoreReply::DesktopCreate { desktop } => desktop,
        reply => panic!("unexpected reply: {reply:?}"),
    };
    let desktop_window = open_window(&core, &desktop.id, "test-md-editor");
    core.handle(CoreRequest::ShareSet {
        window_id: desktop_window.clone(),
        on: true,
    })
    .unwrap();
    core.handle(CoreRequest::DesktopDelete {
        desktop_id: desktop.id,
    })
    .unwrap();
    assert!(!snapshot(&core).sharing.contains(&desktop_window));
    assert!(client
        .share_deletes
        .lock()
        .unwrap()
        .contains(&desktop_window));

    core.handle(CoreRequest::ShareSet {
        window_id: window_id.clone(),
        on: true,
    })
    .unwrap();
    core.handle(CoreRequest::WindowClose {
        window_id: window_id.clone(),
    })
    .unwrap();
    assert!(snapshot(&core).sharing.is_empty());
    assert_eq!(
        client.share_deletes.lock().unwrap().last(),
        Some(&window_id)
    );
}

#[test]
fn shared_image_is_attached_without_a_web_host() {
    use base64::{engine::general_purpose::STANDARD, Engine};

    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let core = seeded_core(temp.path(), &host);
    let (workspace, desktop) = active_ids(&core);
    let window_id = open_window(&core, &desktop, "test-md-editor");
    core.handle(CoreRequest::ShareSet {
        window_id: window_id.clone(),
        on: true,
    })
    .unwrap();
    let view = serde_json::from_value(json!({
        "text": "그림", "visual": true,
        "bounds": { "x": 0, "y": 0, "width": 4, "height": 4 },
        "image_base64": STANDARD.encode(test_png(4, 4))
    }))
    .unwrap();
    core.handle(CoreRequest::ShareView { window_id, view })
        .unwrap();
    let (attachments, _) = crate::share::capture_for_send(&core.inner, &workspace, "test", 0, 0);
    assert_eq!(attachments.len(), 1);
    assert_eq!(attachments[0].name, "같이 보기 - 마크다운 편집기.png");
    assert_eq!(attachments[0].mime, "image/png");
    assert!(
        image::load_from_memory(&STANDARD.decode(&attachments[0].data_base64).unwrap()).is_ok()
    );
}

#[test]
fn shared_image_accepts_only_png_within_ten_mebibytes() {
    use base64::{engine::general_purpose::STANDARD, Engine};

    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let core = seeded_core(temp.path(), &host);
    let (workspace, desktop) = active_ids(&core);
    let window_id = open_window(&core, &desktop, "test-md-editor");
    core.handle(CoreRequest::ShareSet {
        window_id: window_id.clone(),
        on: true,
    })
    .unwrap();
    let make_view = |encoded: String| kaleidoscope_contract::VisibleView {
        text: "그림".into(),
        visual: true,
        occluded: false,
        image_base64: Some(encoded),
        bounds: Rect {
            x: 0,
            y: 0,
            width: 4,
            height: 4,
        },
    };
    let max_encoded = ((10 * 1024 * 1024 + 2) / 3) * 4;
    expect_error(
        core.handle(CoreRequest::ShareView {
            window_id: window_id.clone(),
            view: make_view("A".repeat(max_encoded + 1)),
        }),
        ErrorCode::InvalidRequest,
    );

    let mut jpeg = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(image::RgbImage::new(1, 1))
        .write_to(&mut jpeg, image::ImageFormat::Jpeg)
        .unwrap();
    core.handle(CoreRequest::ShareView {
        window_id: window_id.clone(),
        view: make_view(STANDARD.encode(jpeg.into_inner())),
    })
    .unwrap();
    assert!(
        crate::share::capture_for_send(&core.inner, &workspace, "test", 0, 0)
            .0
            .is_empty()
    );

    let mut oversized_png = test_png(1, 1);
    oversized_png.resize(10 * 1024 * 1024 + 1, 0);
    core.handle(CoreRequest::ShareView {
        window_id,
        view: make_view(STANDARD.encode(oversized_png)),
    })
    .unwrap();
    assert!(
        crate::share::capture_for_send(&core.inner, &workspace, "test", 0, 0)
            .0
            .is_empty()
    );
}

#[test]
fn shared_image_falls_back_when_native_capture_is_unavailable() {
    use base64::{engine::general_purpose::STANDARD, Engine};

    let temp = TempDir::new().unwrap();
    let host = Arc::new(CaptureTestHost {
        png: Mutex::new(Vec::new()),
        web_captures: AtomicUsize::new(0),
        shell_captures: AtomicUsize::new(0),
        freeze_calls: AtomicUsize::new(0),
        unfreeze_calls: AtomicUsize::new(0),
    });
    let core = Core::open_with_client(
        CoreConfig {
            media_origin: None,
            cache_dir: None,
            embedded_server: None,
            data_dir: temp.path().join("data"),
            seed_definitions: vec![test_definition(MD_EDITOR)],
            server_url: "http://127.0.0.1:4219".into(),
            device_name: "test-device".into(),
        },
        host.clone(),
        registry_client(),
    )
    .unwrap();
    let (workspace, desktop) = active_ids(&core);
    let window_id = open_window(&core, &desktop, "test-md-editor");
    core.handle(CoreRequest::ShareSet {
        window_id: window_id.clone(),
        on: true,
    })
    .unwrap();
    let view = kaleidoscope_contract::VisibleView {
        text: "그림".into(),
        visual: true,
        occluded: false,
        image_base64: Some(STANDARD.encode(test_png_with_blue(4, 4, 17))),
        bounds: Rect {
            x: 0,
            y: 0,
            width: 4,
            height: 4,
        },
    };
    core.handle(CoreRequest::ShareView { window_id, view })
        .unwrap();
    let (attachments, _) = crate::share::capture_for_send(&core.inner, &workspace, "test", 0, 0);
    assert_eq!(host.shell_captures.load(Ordering::SeqCst), 1);
    assert_eq!(attachments.len(), 1);
    let image = image::load_from_memory(&STANDARD.decode(&attachments[0].data_base64).unwrap())
        .unwrap()
        .to_rgba8();
    assert_eq!(image.get_pixel(0, 0).0[2], 17);
}

#[test]
fn occluded_share_uses_isolated_capture_once_even_when_minimized() {
    use base64::{engine::general_purpose::STANDARD, Engine};

    let temp = TempDir::new().unwrap();
    let host = Arc::new(CaptureTestHost {
        png: Mutex::new(test_png_with_blue(8, 8, 29)),
        web_captures: AtomicUsize::new(0),
        shell_captures: AtomicUsize::new(0),
        freeze_calls: AtomicUsize::new(0),
        unfreeze_calls: AtomicUsize::new(0),
    });
    let core = Core::open_with_client(
        CoreConfig {
            media_origin: None,
            cache_dir: None,
            embedded_server: None,
            data_dir: temp.path().join("data"),
            seed_definitions: vec![test_definition(MD_EDITOR)],
            server_url: "http://127.0.0.1:4219".into(),
            device_name: "test-device".into(),
        },
        host.clone(),
        registry_client(),
    )
    .unwrap();
    let (workspace, desktop) = active_ids(&core);
    let window_id = open_window(&core, &desktop, "test-md-editor");
    core.handle(CoreRequest::ShareSet {
        window_id: window_id.clone(),
        on: true,
    })
    .unwrap();
    core.handle(CoreRequest::WindowMinimize {
        window_id: window_id.clone(),
    })
    .unwrap();
    core.handle(CoreRequest::ShareView {
        window_id: window_id.clone(),
        view: kaleidoscope_contract::VisibleView {
            text: "가려진 창".into(),
            visual: true,
            occluded: true,
            image_base64: None,
            bounds: Rect {
                x: 0,
                y: 0,
                width: 4,
                height: 4,
            },
        },
    })
    .unwrap();
    assert!(matches!(
        core.handle(CoreRequest::ShareCapture {
            window_id: window_id.clone(),
        })
        .unwrap(),
        CoreReply::ShareCapture { captured: true }
    ));
    assert_eq!(host.shell_captures.load(Ordering::SeqCst), 1);
    assert_eq!(core.inner.isolated_captures.lock().unwrap().len(), 1);

    assert_eq!(
        core.handle(CoreRequest::ShareFreeze {}).unwrap(),
        CoreReply::ShareFreeze { frozen: true }
    );
    assert!(core.inner.isolated_captures.lock().unwrap().is_empty());
    core.handle(CoreRequest::ShareCapture {
        window_id: window_id.clone(),
    })
    .unwrap();
    assert_eq!(core.inner.isolated_captures.lock().unwrap().len(), 1);

    let (attachments, _) = crate::share::capture_for_send(&core.inner, &workspace, "test", 0, 0);
    assert_eq!(attachments.len(), 1);
    let image = image::load_from_memory(&STANDARD.decode(&attachments[0].data_base64).unwrap())
        .unwrap()
        .to_rgba8();
    assert_eq!(image.get_pixel(0, 0).0[2], 29);
    assert!(core.inner.isolated_captures.lock().unwrap().is_empty());

    let (second, _) = crate::share::capture_for_send(&core.inner, &workspace, "test", 0, 0);
    assert!(second.is_empty());
    assert_eq!(host.shell_captures.load(Ordering::SeqCst), 2);
    assert_eq!(host.freeze_calls.load(Ordering::SeqCst), 1);
}

#[test]
fn occluded_share_skips_native_capture_and_uses_view_image() {
    use base64::{engine::general_purpose::STANDARD, Engine};

    let temp = TempDir::new().unwrap();
    let host = Arc::new(CaptureTestHost {
        png: Mutex::new(Vec::new()),
        web_captures: AtomicUsize::new(0),
        shell_captures: AtomicUsize::new(0),
        freeze_calls: AtomicUsize::new(0),
        unfreeze_calls: AtomicUsize::new(0),
    });
    let core = Core::open_with_client(
        CoreConfig {
            media_origin: None,
            cache_dir: None,
            embedded_server: None,
            data_dir: temp.path().join("data"),
            seed_definitions: vec![test_definition(MD_EDITOR)],
            server_url: "http://127.0.0.1:4219".into(),
            device_name: "test-device".into(),
        },
        host.clone(),
        registry_client(),
    )
    .unwrap();
    let (workspace, desktop) = active_ids(&core);
    let window_id = open_window(&core, &desktop, "test-md-editor");
    core.handle(CoreRequest::ShareSet {
        window_id: window_id.clone(),
        on: true,
    })
    .unwrap();
    core.handle(CoreRequest::ShareView {
        window_id,
        view: kaleidoscope_contract::VisibleView {
            text: "가려진 창".into(),
            visual: true,
            occluded: true,
            image_base64: Some(STANDARD.encode(test_png_with_blue(4, 4, 41))),
            bounds: Rect {
                x: 0,
                y: 0,
                width: 4,
                height: 4,
            },
        },
    })
    .unwrap();
    let (attachments, _) = crate::share::capture_for_send(&core.inner, &workspace, "test", 0, 0);
    assert_eq!(host.shell_captures.load(Ordering::SeqCst), 0);
    assert_eq!(attachments.len(), 1);
    let image = image::load_from_memory(&STANDARD.decode(&attachments[0].data_base64).unwrap())
        .unwrap()
        .to_rgba8();
    assert_eq!(image.get_pixel(0, 0).0[2], 41);
}

#[test]
fn share_freeze_without_native_host_returns_false() {
    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let core = open_core(temp.path(), vec![], &host);
    assert_eq!(
        core.handle(CoreRequest::ShareFreeze {}).unwrap(),
        CoreReply::ShareFreeze { frozen: false }
    );
    assert_eq!(
        core.handle(CoreRequest::ShareUnfreeze {}).unwrap(),
        CoreReply::ShareUnfreeze {}
    );
}

#[test]
fn conversation_capture_respects_visual_baseline() {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let temp = TempDir::new().unwrap();
    let host = Arc::new(CaptureTestHost {
        png: Mutex::new(test_png(8, 8)),
        web_captures: AtomicUsize::new(0),
        shell_captures: AtomicUsize::new(0),
        freeze_calls: AtomicUsize::new(0),
        unfreeze_calls: AtomicUsize::new(0),
    });
    let client = registry_client();
    let core = Core::open_with_client(
        CoreConfig {
            media_origin: None,
            cache_dir: None,
            embedded_server: None,
            data_dir: temp.path().join("data"),
            seed_definitions: vec![test_definition(MD_EDITOR), test_definition(WEB_BROWSER)],
            server_url: "http://127.0.0.1:4219".into(),
            device_name: "test-device".into(),
        },
        host.clone(),
        client.clone(),
    )
    .unwrap();
    mark_connected(&core);
    let (workspace_id, desktop_id) = active_ids(&core);
    let editor = open_window(&core, &desktop_id, "test-md-editor");
    let browser = open_window(&core, &desktop_id, "test-web-browser");
    for id in [&editor, &browser] {
        core.handle(CoreRequest::ShareSet {
            window_id: id.clone(),
            on: true,
        })
        .unwrap();
        core.handle(CoreRequest::ShareView {
            window_id: id.clone(),
            view: kaleidoscope_contract::VisibleView {
                text: "[이미지: 화면]".into(),
                visual: true,
                occluded: false,
                image_base64: Some(STANDARD.encode(test_png_with_blue(4, 4, 17))),
                bounds: Rect {
                    x: 1,
                    y: 1,
                    width: 4,
                    height: 4,
                },
            },
        })
        .unwrap();
    }
    let extra_desktop = match core
        .handle(CoreRequest::DesktopCreate {
            workspace_id: workspace_id.clone(),
            name: "비활성 데스크톱".into(),
        })
        .unwrap()
    {
        CoreReply::DesktopCreate { desktop } => desktop,
        reply => panic!("unexpected reply: {reply:?}"),
    };
    core.handle(CoreRequest::DesktopActivate {
        desktop_id: desktop_id.clone(),
    })
    .unwrap();
    let extra_window = open_window(&core, &extra_desktop.id, "test-md-editor");
    core.handle(CoreRequest::DesktopActivate {
        desktop_id: desktop_id.clone(),
    })
    .unwrap();
    core.handle(CoreRequest::ShareSet {
        window_id: extra_window.clone(),
        on: true,
    })
    .unwrap();
    core.handle(CoreRequest::ShareView {
        window_id: extra_window,
        view: kaleidoscope_contract::VisibleView {
            text: "[이미지: 다른 데스크톱]".into(),
            visual: true,
            occluded: false,
            image_base64: None,
            bounds: Rect {
                x: 1,
                y: 1,
                width: 4,
                height: 4,
            },
        },
    })
    .unwrap();
    let (first, visuals) = crate::share::capture_for_send(&core.inner, &workspace_id, "test", 0, 0);
    assert_eq!(first.len(), 2);
    for attachment in &first {
        let image = image::load_from_memory(&STANDARD.decode(&attachment.data_base64).unwrap())
            .unwrap()
            .to_rgba8();
        assert_eq!(image.get_pixel(0, 0).0[2], 80);
    }
    assert_eq!(host.shell_captures.load(Ordering::SeqCst), 1);
    assert_eq!(host.web_captures.load(Ordering::SeqCst), 1);
    crate::share::mark_sent_visuals(&core.inner, "test", visuals);
    *host.png.lock().unwrap() = test_png_with_blue(8, 8, 81);
    core.handle(CoreRequest::WindowMinimize {
        window_id: editor.clone(),
    })
    .unwrap();
    core.handle(CoreRequest::ShareView {
        window_id: editor,
        view: kaleidoscope_contract::VisibleView {
            text: "[이미지: 화면]".into(),
            visual: true,
            occluded: true,
            image_base64: None,
            bounds: Rect {
                x: 1,
                y: 1,
                width: 4,
                height: 4,
            },
        },
    })
    .unwrap();
    let (after_minimize, _) =
        crate::share::capture_for_send(&core.inner, &workspace_id, "test", 0, 0);
    assert_eq!(after_minimize.len(), 1);
    assert_eq!(host.shell_captures.load(Ordering::SeqCst), 1);
    assert_eq!(host.web_captures.load(Ordering::SeqCst), 2);
}

fn active_ids(core: &Core) -> (String, String) {
    let snapshot = snapshot(core);
    let workspace_id = snapshot.device.active_workspace_id.unwrap();
    let desktop_id = snapshot.device.active_desktop_ids[&workspace_id].clone();
    (workspace_id, desktop_id)
}

fn import(core: &Core, definition: &str) -> CoreReply {
    core.handle(CoreRequest::AppImport {
        definition_json: definition.to_string(),
    })
    .unwrap()
}

fn open_window(core: &Core, desktop_id: &str, app_id: &str) -> String {
    match core
        .handle(CoreRequest::WindowOpen {
            desktop_id: desktop_id.to_string(),
            app_id: app_id.to_string(),
            rect: None,
        })
        .unwrap()
    {
        CoreReply::WindowOpen { window } => window.id,
        reply => panic!("unexpected reply: {reply:?}"),
    }
}

#[test]
fn window_open_uses_app_window_size_or_default() {
    let temp = TempDir::new().unwrap();
    let core = open_core(temp.path(), vec![], &Arc::new(FakeHost::default()));
    let (_, desktop_id) = active_ids(&core);
    let mut definition: Value = serde_json::from_str(&test_definition(MD_EDITOR)).unwrap();
    definition["requires"]["blocks"] = json!(kaleidoscope_contract::ROW_WINDOW_SIZE_BLOCK_SET_VERSION);
    definition["window_size"] = json!({"width":480,"height":360});
    import(&core, &definition.to_string());
    let id = open_window(&core, &desktop_id, "test-md-editor");
    let state = snapshot(&core);
    let rect = &state.shared.windows.iter().find(|window| window.id == id).unwrap().rect;
    assert_eq!((rect.width, rect.height), (480, 360));
    definition.as_object_mut().unwrap().remove("window_size");
    import(&core, &definition.to_string());
    let id = open_window(&core, &desktop_id, "test-md-editor");
    let state = snapshot(&core);
    let rect = &state.shared.windows.iter().find(|window| window.id == id).unwrap().rect;
    assert_eq!((rect.width, rect.height), (880, 600));
}

#[test]
fn single_window_app_reuses_the_open_window_on_the_same_desktop() {
    let temp = TempDir::new().unwrap();
    let core = open_core(temp.path(), vec![], &Arc::new(FakeHost::default()));
    let (workspace_id, desktop_id) = active_ids(&core);
    import(
        &core,
        &json!({
            "id": "single-window-test",
            "name": "싱글 윈도우 시험",
            "requires": {"blocks": kaleidoscope_contract::SINGLE_WINDOW_BLOCK_SET_VERSION, "modules": {}},
            "permissions": [],
            "state": {"text": "처음"},
            "single_window": true,
            "ui": {"type": "button", "label": "실행", "icon": "copy", "variant": "row", "on_click": {"copy_text": "값"}}
        })
        .to_string(),
    );
    let first = open_window(&core, &desktop_id, "single-window-test");
    let rect = Rect {
        x: 12,
        y: 34,
        width: 500,
        height: 400,
    };
    core.handle(CoreRequest::WindowSetRect {
        window_id: first.clone(),
        rect: rect.clone(),
    })
    .unwrap();
    core.handle(CoreRequest::WindowPatchState {
        window_id: first.clone(),
        patch: BTreeMap::from([("text".to_string(), json!("고침"))]),
    })
    .unwrap();
    let editor = open_window(&core, &desktop_id, "md-editor");
    core.handle(CoreRequest::WindowMinimize {
        window_id: first.clone(),
    })
    .unwrap();

    let reopened = open_window(&core, &desktop_id, "single-window-test");

    assert_eq!(reopened, first);
    let windows = snapshot(&core).shared.windows;
    assert_eq!(
        windows
            .iter()
            .filter(|window| window.app_id == "single-window-test")
            .count(),
        1
    );
    let window = windows.iter().find(|window| window.id == first).unwrap();
    let editor = windows.iter().find(|window| window.id == editor).unwrap();
    assert!(window.z > editor.z);
    assert!(!window.minimized);
    assert!(!window.maximized);
    assert_eq!(window.rect, rect);
    assert_eq!(window.state["text"], json!("고침"));

    let other = match core
        .handle(CoreRequest::DesktopCreate {
            workspace_id,
            name: "다른 데스크톱".into(),
        })
        .unwrap()
    {
        CoreReply::DesktopCreate { desktop } => desktop,
        reply => panic!("unexpected reply: {reply:?}"),
    };
    let elsewhere = open_window(&core, &other.id, "single-window-test");
    assert_ne!(elsewhere, first);
    assert_eq!(
        snapshot(&core)
            .shared
            .windows
            .iter()
            .filter(|window| window.app_id == "single-window-test")
            .count(),
        2
    );
}

#[test]
fn single_window_reuse_grants_the_opened_file_to_the_reused_window() {
    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let docs = temp.path().join("docs");
    fs::create_dir_all(&docs).unwrap();
    fs::write(docs.join("a.md"), "본문").unwrap();
    let core = open_core(
        &temp.path().join("data"),
        vec![test_definition(MD_EDITOR)],
        &host,
    );
    let (_, desktop_id) = active_ids(&core);
    import(
        &core,
        &json!({
            "id": "single-window-reader",
            "name": "싱글 윈도우 열람",
            "requires": {"blocks": kaleidoscope_contract::SINGLE_WINDOW_BLOCK_SET_VERSION, "modules": {"files": 1}},
            "permissions": [
                {"module": "files", "id": "docs", "access": "read", "label": "문서 폴더"}
            ],
            "state": {"current_file": null},
            "single_window": true,
            "opens": {"extensions": ["md"], "permission": "docs", "state": "current_file"},
            "ui": {"type": "button", "label": "열기", "icon": "copy", "variant": "row", "on_click": {"copy_text": "값"}}
        })
        .to_string(),
    );
    let reader = open_window(&core, &desktop_id, "single-window-reader");
    let opener = open_window(&core, &desktop_id, "test-md-editor");
    host.choose(Some(docs));
    pick_folder(&core, &opener);

    let CoreReply::FilesOpen { window } = core
        .handle(CoreRequest::FilesOpen {
            window_id: opener,
            permission: "docs".into(),
            path: "a.md".into(),
            app_id: "single-window-reader".into(),
            rect: None,
        })
        .unwrap()
    else {
        panic!()
    };

    assert_eq!(window.id, reader);
    assert_eq!(window.state["current_file"], json!("a.md"));
    let CoreReply::FilesRead { text, .. } = core
        .handle(CoreRequest::FilesRead {
            window_id: reader,
            permission: "docs".into(),
            path: "a.md".into(),
        })
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(text, "본문");
}

#[test]
fn window_minimize_maximize_restore_preserve_rect_and_clear_on_resize() {
    let temp = TempDir::new().unwrap();
    let core = open_core(temp.path(), vec![], &Arc::new(FakeHost::default()));
    let (_, desktop_id) = active_ids(&core);
    let window_id = open_window(&core, &desktop_id, "md-editor");
    let rect = Rect {
        x: 31,
        y: 42,
        width: 700,
        height: 500,
    };
    core.handle(CoreRequest::WindowSetRect {
        window_id: window_id.clone(),
        rect,
    })
    .unwrap();

    let maximized = match core
        .handle(CoreRequest::WindowMaximize {
            window_id: window_id.clone(),
        })
        .unwrap()
    {
        CoreReply::WindowMaximize { window } => window,
        reply => panic!("unexpected reply: {reply:?}"),
    };
    assert!(maximized.maximized && !maximized.minimized);
    assert_eq!(maximized.rect, rect);

    let minimized = match core
        .handle(CoreRequest::WindowMinimize {
            window_id: window_id.clone(),
        })
        .unwrap()
    {
        CoreReply::WindowMinimize { window } => window,
        reply => panic!("unexpected reply: {reply:?}"),
    };
    assert!(minimized.minimized && minimized.maximized);
    assert_eq!(minimized.rect, rect);

    let raised = match core
        .handle(CoreRequest::WindowRaise {
            window_id: window_id.clone(),
        })
        .unwrap()
    {
        CoreReply::WindowRaise { window } => window,
        reply => panic!("unexpected reply: {reply:?}"),
    };
    assert!(!raised.minimized && raised.maximized);

    core.handle(CoreRequest::WindowMinimize {
        window_id: window_id.clone(),
    })
    .unwrap();
    let restored = match core
        .handle(CoreRequest::WindowRestore {
            window_id: window_id.clone(),
        })
        .unwrap()
    {
        CoreReply::WindowRestore { window } => window,
        reply => panic!("unexpected reply: {reply:?}"),
    };
    assert!(!restored.minimized && !restored.maximized);
    assert_eq!(restored.rect, rect);

    let resized = Rect {
        x: 10,
        y: 10,
        width: 600,
        height: 400,
    };
    core.handle(CoreRequest::WindowMaximize {
        window_id: window_id.clone(),
    })
    .unwrap();
    let after_resize = match core
        .handle(CoreRequest::WindowSetRect {
            window_id,
            rect: resized,
        })
        .unwrap()
    {
        CoreReply::WindowSetRect { window } => window,
        reply => panic!("unexpected reply: {reply:?}"),
    };
    assert!(!after_resize.maximized);
    assert_eq!(after_resize.rect, resized);
}

fn pick_folder(core: &Core, window_id: &str) -> CoreReply {
    core.handle(CoreRequest::FilesPickFolder {
        window_id: window_id.to_string(),
        permission: "docs".into(),
    })
    .unwrap()
}

fn expect_error(result: Result<CoreReply, CoreError>, code: ErrorCode) -> CoreError {
    let error = result.expect_err("command unexpectedly succeeded");
    assert_eq!(error.code, code, "{error:?}");
    error
}

#[derive(Default)]
struct FakeRegistryClient {
    store_apps: Mutex<BTreeMap<String, RegistryApp>>,
    store_requests: Mutex<Vec<kaleidoscope_contract::store::DeviceInstallRequest>>,
    store_server: Mutex<Option<kaleidoscope_orchestrator::AppState>>,
    store_install_pause: Mutex<Option<(mpsc::Sender<()>, mpsc::Receiver<()>)>>,
    store_install_unchanged: std::sync::atomic::AtomicBool,
    store_update_responses: Mutex<Vec<kaleidoscope_contract::StoreUpdateResponse>>,
    store_remove_pause: Mutex<Option<(mpsc::Sender<()>, mpsc::Receiver<()>)>>,
    asset_bytes: Mutex<Option<Vec<u8>>>,
    asset_uploads: Mutex<Vec<kaleidoscope_contract::assets::AssetUpload>>,
    asset_post_replies:
        Mutex<VecDeque<Result<kaleidoscope_contract::assets::AssetRecord, RegistryError>>>,
    asset_gets: AtomicUsize,
    storage_reads: AtomicUsize,
    preferences_replies: Mutex<VecDeque<Result<kaleidoscope_contract::preferences::AccountPreferences, RegistryError>>>,
    preferences_requests: Mutex<Vec<(String, Value)>>,
    control_responses: Mutex<Vec<kaleidoscope_contract::WindowControlResponse>>,
    raw_values_enabled: std::sync::atomic::AtomicBool,
    legacy_storage_not_found: std::sync::atomic::AtomicBool,
    storage_value: Mutex<Option<(Value, String)>>,
    /// (작업 id, 항목 id) → (내용, 리비전). 같은 항목을 작업마다 다르게 둘 때 쓴다.
    storage_values: Mutex<BTreeMap<(String, String), (Value, String)>>,
    /// 항목 id → (내용, 리비전). 리비전이 없으면 저장값이 없는 것으로 본다.
    storage_entries: Mutex<BTreeMap<String, (Value, Option<String>)>>,
    storage_pause: Mutex<Option<mpsc::Receiver<()>>>,
    storage_workspace: Mutex<String>,
    pair_start: Mutex<Option<Result<PairStartReply, RegistryError>>>,
    pair_polls: Mutex<VecDeque<Result<PairPollReply, RegistryError>>>,
    uploads: Mutex<VecDeque<Result<RegistryApp, RegistryError>>>,
    streams: Mutex<VecDeque<Result<Vec<DeviceEvent>, RegistryError>>>,
    upload_requests: Mutex<Vec<DeviceUploadRequest>>,
    layouts: Mutex<Vec<DeviceLayout>>,
    layout_replies: Mutex<VecDeque<Result<(), RegistryError>>>,
    layout_changes: Mutex<Vec<kaleidoscope_contract::registry::LayoutChanges>>,
    layout_change_replies:
        Mutex<VecDeque<Result<kaleidoscope_contract::registry::LayoutChanges, RegistryError>>>,
    share_puts: Mutex<Vec<(String, ShareUpload)>>,
    share_deletes: Mutex<Vec<String>>,
    share_put_replies: Mutex<VecDeque<Result<(), RegistryError>>>,
    share_delete_replies: Mutex<VecDeque<Result<(), RegistryError>>>,
    share_delete_pause: Mutex<Option<mpsc::Receiver<()>>>,
    layout_change_pause: Mutex<Option<mpsc::Receiver<()>>>,
    open_calls: AtomicUsize,
    open_fingerprints: Mutex<Vec<BTreeMap<String, String>>>,
    connection_requests: Mutex<Vec<kaleidoscope_contract::registry::ConnectionRequest>>,
    connection_replies: Mutex<BTreeMap<String, kaleidoscope_contract::registry::ConnectionReply>>,
    connection_pause: Mutex<Option<mpsc::Receiver<()>>>,
    connection_pause_new: Mutex<Option<mpsc::Receiver<()>>>,
}

impl RegistryClient for FakeRegistryClient {
    fn install_store_app(&self, _: &str, _: &str, request: &kaleidoscope_contract::store::DeviceInstallRequest) -> Result<kaleidoscope_contract::store::DeviceInstallReply, RegistryError> {
        self.store_requests.lock().unwrap().push(request.clone());
        if let Some(server) = self.store_server.lock().unwrap().clone() {
            let reply: kaleidoscope_contract::store::DeviceInstallReply = store_runtime_tests::server_request(&server, "POST", "/api/device/app-installs", request)?;
            self.store_apps.lock().unwrap().insert(reply.app.app.id.clone(), reply.app.clone());
            return Ok(reply);
        }
        let definition: kaleidoscope_contract::AppDefinition = serde_json::from_str(&request.definition_json).unwrap();
        let mut apps = self.store_apps.lock().unwrap();
        let old = apps.get(&definition.id);
        let version = old.map_or(1, |app| app.app.current_version + u32::from(app.version.definition != definition));
        let mut app = registry_app(version, &request.definition_json);
        app.app.origin = Some(request.origin.clone());
        app.app.installed_version = Some(version);
        apps.insert(definition.id, app.clone());
        drop(apps);
        if let Some((ready, resume)) = self.store_install_pause.lock().unwrap().take() {
            ready.send(()).unwrap();
            resume.recv_timeout(Duration::from_secs(10)).unwrap();
        }
        let unchanged = self.store_install_unchanged.swap(false, Ordering::SeqCst);
        Ok(kaleidoscope_contract::store::DeviceInstallReply { app, unchanged })
    }
    fn remove_store_app(&self, _: &str, _: &str, id: &str, request: &kaleidoscope_contract::store::DeviceRemoveRequest) -> Result<(), RegistryError> {
        if let Some(server) = self.store_server.lock().unwrap().clone() {
            let _: Value = store_runtime_tests::server_request(&server, "DELETE", &format!("/api/device/apps/{id}"), request)?;
        }
        self.store_apps.lock().unwrap().remove(id);
        if let Some((ready, resume)) = self.store_remove_pause.lock().unwrap().take() {
            ready.send(()).unwrap();
            resume.recv_timeout(Duration::from_secs(10)).unwrap();
        }
        Ok(())
    }
    fn asset_post(
        &self,
        _: &str,
        _: &str,
        upload: &kaleidoscope_contract::assets::AssetUpload,
    ) -> Result<kaleidoscope_contract::assets::AssetRecord, RegistryError> {
        self.asset_uploads.lock().unwrap().push(upload.clone());
        if let Some(reply) = self.asset_post_replies.lock().unwrap().pop_front() {
            return reply;
        }
        Ok(kaleidoscope_contract::assets::AssetRecord {
            meta: kaleidoscope_contract::assets::AssetMeta {
                id: upload.id.clone(),
                version: upload.version,
                format: upload.format,
                sha256: upload.sha256.clone(),
                source: upload.source.clone(),
                license: upload.license.clone(),
                byte_size: 0,
                created_at: "now".into(),
            },
        })
    }
    fn asset_get(
        &self,
        _: &str,
        _: &str,
        _: &str,
        _: u32,
    ) -> Result<crate::registry_client::AssetDownload, RegistryError> {
        self.asset_gets.fetch_add(1, Ordering::SeqCst);
        use sha2::{Digest, Sha256};
        let bytes = self
            .asset_bytes
            .lock()
            .unwrap()
            .clone()
            .ok_or(RegistryError::NotFound)?;
        Ok(crate::registry_client::AssetDownload {
            sha256: format!("{:x}", Sha256::digest(&bytes)),
            bytes,
            mime: "text/javascript".into(),
        })
    }
    fn post_preferences(&self, _: &str, _: &str, operation: &str, body: &Value) -> Result<kaleidoscope_contract::preferences::AccountPreferences, RegistryError> {
        self.preferences_requests.lock().unwrap().push((operation.to_string(), body.clone()));
        self.preferences_replies.lock().unwrap().pop_front().expect("preferences reply")
    }
    fn post_window_control_response(
        &self,
        _: &str,
        _: &str,
        response: &kaleidoscope_contract::WindowControlResponse,
    ) -> Result<(), RegistryError> {
        self.control_responses
            .lock()
            .unwrap()
            .push(response.clone());
        Ok(())
    }
    fn post_store_update_response(
        &self,
        _: &str,
        _: &str,
        response: &kaleidoscope_contract::StoreUpdateResponse,
    ) -> Result<(), RegistryError> {
        self.store_update_responses
            .lock()
            .unwrap()
            .push(response.clone());
        Ok(())
    }
    fn values_get(
        &self,
        _: &str,
        _: &str,
        _: &str,
        key: &str,
    ) -> Result<kaleidoscope_contract::app_storage::AppValueRead, RegistryError> {
        use kaleidoscope_contract::app_storage::{AppValueRead, StorageKind};
        if !self.raw_values_enabled.load(Ordering::SeqCst) {
            return Err(RegistryError::NotFound);
        }
        assert_eq!(key, "settings/agents");
        let value = self.storage_value.lock().unwrap().clone();
        Ok(AppValueRead {
            bucket_id: "bucket".into(),
            exists: value.is_some(),
            kind: value.as_ref().map(|_| StorageKind::Json),
            content: value.as_ref().map(|v| v.0.clone()),
            revision: value.map(|v| v.1),
        })
    }
    fn values_write(
        &self,
        _: &str,
        _: &str,
        _: &str,
        key: &str,
        request: &kaleidoscope_contract::app_storage::AppValueWrite,
    ) -> Result<kaleidoscope_contract::app_storage::StorageWriteReply, RegistryError> {
        use kaleidoscope_contract::app_storage::{storage_revision, StorageWriteReply};
        if !self.raw_values_enabled.load(Ordering::SeqCst) {
            return Err(RegistryError::NotFound);
        }
        assert_eq!(key, "settings/agents");
        let mut stored = self.storage_value.lock().unwrap();
        if stored.as_ref().map(|v| &v.1) != request.expected_revision.0.as_ref() {
            return Err(RegistryError::Validation(
                kaleidoscope_contract::errors::STORAGE_APP_VALUE_WRITE_CONFLICT(key),
            ));
        }
        let revision = storage_revision(request.kind, &request.content).unwrap();
        *stored = Some((request.content.clone(), revision.clone()));
        Ok(StorageWriteReply { revision })
    }
    fn storage_get(
        &self,
        _: &str,
        _: &str,
        _: &str,
        entry: &str,
        workspace: &str,
    ) -> Result<kaleidoscope_contract::app_storage::StorageReadReply, RegistryError> {
        self.storage_reads.fetch_add(1, Ordering::SeqCst);
        if self.legacy_storage_not_found.load(Ordering::SeqCst) {
            return Err(RegistryError::NotFound);
        }
        let pause = self.storage_pause.lock().unwrap().take();
        if let Some(pause) = pause {
            let _ = pause.recv_timeout(Duration::from_secs(10));
        }
        *self.storage_workspace.lock().unwrap() = workspace.into();
        if let Some((content, revision)) = self
            .storage_values
            .lock()
            .unwrap()
            .get(&(workspace.to_string(), entry.to_string()))
            .cloned()
        {
            return Ok(kaleidoscope_contract::app_storage::StorageReadReply {
                kind: kaleidoscope_contract::app_storage::StorageKind::Json,
                content,
                revision: Some(revision),
                exists: true,
                choice: None,
            });
        }
        if let Some((content, revision)) = self.storage_entries.lock().unwrap().get(entry).cloned()
        {
            return Ok(kaleidoscope_contract::app_storage::StorageReadReply {
                kind: kaleidoscope_contract::app_storage::StorageKind::Json,
                content,
                exists: revision.is_some(),
                revision,
                choice: None,
            });
        }
        let value = self.storage_value.lock().unwrap().clone();
        Ok(kaleidoscope_contract::app_storage::StorageReadReply {
            kind: kaleidoscope_contract::app_storage::StorageKind::Json,
            content: value
                .as_ref()
                .map(|v| v.0.clone())
                .unwrap_or_else(|| json!("one.json")),
            revision: value.as_ref().map(|v| v.1.clone()),
            exists: value.is_some(),
            choice: None,
        })
    }
    fn storage_list(
        &self,
        _: &str,
        _: &str,
        _: &str,
        _: &str,
    ) -> Result<kaleidoscope_contract::app_storage::StorageListReply, RegistryError> {
        Ok(kaleidoscope_contract::app_storage::StorageListReply {
            bucket_id: "bucket".into(),
            items: vec![],
        })
    }
    fn storage_collection_list(
        &self,
        _: &str,
        _: &str,
        _: &str,
        _: &str,
        _: &str,
    ) -> Result<kaleidoscope_contract::app_storage::CollectionListReply, RegistryError> {
        Ok(kaleidoscope_contract::app_storage::CollectionListReply {
            bucket_id: "bucket".into(),
            items: vec![kaleidoscope_contract::app_storage::CollectionItem {
                doc: "notes.md".into(),
                revision: "r1".into(),
                updated_at: "now".into(),
                byte_size: 7,
            }],
        })
    }
    fn storage_document_get(
        &self,
        _: &str,
        _: &str,
        _: &str,
        _: &str,
        _: &str,
        _: &str,
    ) -> Result<kaleidoscope_contract::app_storage::StorageReadReply, RegistryError> {
        Ok(kaleidoscope_contract::app_storage::StorageReadReply {
            kind: kaleidoscope_contract::app_storage::StorageKind::Md,
            content: json!("# 시험 문서"),
            revision: Some("r1".into()),
            exists: true,
            choice: None,
        })
    }
    fn storage_write(
        &self,
        _: &str,
        _: &str,
        _: &str,
        entry_id: &str,
        workspace: &str,
        request: &kaleidoscope_contract::app_storage::StorageWriteRequest,
    ) -> Result<kaleidoscope_contract::app_storage::StorageWriteReply, RegistryError> {
        *self.storage_workspace.lock().unwrap() = workspace.into();
        let mut stored = self.storage_value.lock().unwrap();
        if stored.as_ref().map(|v| &v.1) != request.expected_revision.0.as_ref() {
            return Err(RegistryError::Validation(
                kaleidoscope_contract::errors::STORAGE_ITEM_WRITE_CONFLICT(entry_id),
            ));
        }
        let revision = kaleidoscope_contract::app_storage::storage_revision(
            kaleidoscope_contract::app_storage::StorageKind::Json,
            &request.content,
        )
        .unwrap();
        *stored = Some((request.content.clone(), revision.clone()));
        Ok(kaleidoscope_contract::app_storage::StorageWriteReply { revision })
    }
    fn storage_reset(
        &self,
        _: &str,
        _: &str,
        _: &str,
        entry: &str,
        _: &str,
        request: &kaleidoscope_contract::app_storage::StorageResetRequest,
    ) -> Result<kaleidoscope_contract::app_storage::StorageResetReply, RegistryError> {
        let mut stored = self.storage_value.lock().unwrap();
        if stored.as_ref().map(|v| &v.1) != request.expected_revision.0.as_ref() {
            return Err(RegistryError::Validation(
                kaleidoscope_contract::errors::STORAGE_ITEM_WRITE_CONFLICT(entry),
            ));
        }
        *stored = None;
        Ok(kaleidoscope_contract::app_storage::StorageResetReply { revision: None })
    }
    fn push_layout_changes(
        &self,
        _server_url: &str,
        _token: &str,
        changes: &kaleidoscope_contract::registry::LayoutChanges,
    ) -> Result<kaleidoscope_contract::registry::LayoutChanges, RegistryError> {
        self.layout_changes.lock().unwrap().push(changes.clone());
        let pause = self.layout_change_pause.lock().unwrap().take();
        if let Some(pause) = pause {
            let _ = pause.recv_timeout(Duration::from_secs(5));
        }
        self.layout_change_replies
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or_else(|| {
                Err(RegistryError::failure(
                    crate::registry_client::FailureStage::Send,
                    "unexpected layout change",
                ))
            })
    }
    fn connection_request(
        &self,
        _server_url: &str,
        _token: &str,
        _name: &str,
        request: &kaleidoscope_contract::registry::ConnectionRequest,
    ) -> Result<kaleidoscope_contract::registry::ConnectionReply, RegistryError> {
        self.connection_requests
            .lock()
            .unwrap()
            .push(request.clone());
        if request.path == "/old" {
            let pause = self.connection_pause.lock().unwrap().take();
            if let Some(pause) = pause {
                let _ = pause.recv_timeout(Duration::from_secs(5));
            }
        } else if request.path == "/new" {
            let pause = self.connection_pause_new.lock().unwrap().take();
            if let Some(pause) = pause {
                let _ = pause.recv_timeout(Duration::from_secs(5));
            }
        }
        self.connection_replies
            .lock()
            .unwrap()
            .get(&request.path)
            .cloned()
            .ok_or_else(|| {
                RegistryError::failure(
                    crate::registry_client::FailureStage::Send,
                    "unexpected connection request",
                )
            })
    }
    fn pair_start(
        &self,
        _server_url: &str,
        _request: &PairStartRequest,
    ) -> Result<PairStartReply, RegistryError> {
        self.pair_start.lock().unwrap().take().unwrap_or_else(|| {
            Err(RegistryError::failure(
                crate::registry_client::FailureStage::Send,
                "unexpected pair/start",
            ))
        })
    }

    fn pair_poll(
        &self,
        _server_url: &str,
        _request: &PairPollRequest,
    ) -> Result<PairPollReply, RegistryError> {
        self.pair_polls
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(Ok(PairPollReply::Pending {}))
    }

    fn upload(
        &self,
        _server_url: &str,
        _token: &str,
        request: &DeviceUploadRequest,
    ) -> Result<RegistryApp, RegistryError> {
        self.upload_requests.lock().unwrap().push(request.clone());
        self.uploads.lock().unwrap().pop_front().unwrap_or_else(|| {
            Err(RegistryError::failure(
                crate::registry_client::FailureStage::Send,
                "unexpected upload",
            ))
        })
    }

    fn open_events(
        &self,
        _server_url: &str,
        _token: &str,
        fingerprints: &BTreeMap<String, String>,
    ) -> Result<Box<dyn BufRead + Send>, RegistryError> {
        self.open_calls.fetch_add(1, Ordering::SeqCst);
        self.open_fingerprints
            .lock()
            .unwrap()
            .push(fingerprints.clone());
        match self.streams.lock().unwrap().pop_front() {
            Some(Ok(events)) => {
                let mut body = Vec::new();
                for event in events {
                    body.extend_from_slice(
                        format!("data: {}\n\n", serde_json::to_string(&event).unwrap()).as_bytes(),
                    );
                }
                Ok(Box::new(Cursor::new(body)))
            }
            Some(Err(error)) => Err(error),
            None => Err(RegistryError::failure(
                crate::registry_client::FailureStage::Send,
                "no stream configured",
            )),
        }
    }

    fn put_layout(
        &self,
        _server_url: &str,
        _token: &str,
        layout: &DeviceLayout,
    ) -> Result<(), RegistryError> {
        self.layouts.lock().unwrap().push(layout.clone());
        self.layout_replies
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(Ok(()))
    }

    fn put_share(
        &self,
        _server_url: &str,
        _token: &str,
        window_id: &str,
        share: &ShareUpload,
    ) -> Result<(), RegistryError> {
        self.share_puts
            .lock()
            .unwrap()
            .push((window_id.into(), share.clone()));
        self.share_put_replies
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(Ok(()))
    }

    fn delete_share(
        &self,
        _server_url: &str,
        _token: &str,
        window_id: &str,
    ) -> Result<(), RegistryError> {
        self.share_deletes.lock().unwrap().push(window_id.into());
        if let Some(pause) = self.share_delete_pause.lock().unwrap().take() {
            let _ = pause.recv_timeout(Duration::from_secs(5));
        }
        self.share_delete_replies
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(Ok(()))
    }
}

fn registry_client() -> Arc<FakeRegistryClient> {
    Arc::new(FakeRegistryClient::default())
}

fn open_core_with_client(
    data_dir: &Path,
    definitions: Vec<String>,
    host: &Arc<FakeHost>,
    client: Arc<FakeRegistryClient>,
) -> Core {
    open_core_with_attachment_opener(
        data_dir,
        definitions,
        host,
        client,
        Arc::new(crate::SystemAttachmentOpener),
    )
}

fn open_core_with_attachment_opener(
    data_dir: &Path,
    definitions: Vec<String>,
    host: &Arc<FakeHost>,
    client: Arc<FakeRegistryClient>,
    attachment_opener: Arc<dyn crate::AttachmentOpener>,
) -> Core {
    Core::open_with_client_and_opener(
        CoreConfig {
            media_origin: None,
            cache_dir: None,
            embedded_server: None,
            data_dir: data_dir.to_path_buf(),
            seed_definitions: definitions,
            server_url: "https://registry.test".into(),
            device_name: "test-device".into(),
        },
        host.clone(),
        client,
        attachment_opener,
    )
    .unwrap()
}

fn connected_link_file() -> LinkFile {
    LinkFile {
        revoked: false,
        mode: kaleidoscope_contract::ServerMode::Remote,
        format: 1,
        server_url: "https://registry.test".into(),
        device_id: "device-id".into(),
        device_name: "test-device".into(),
        token: "secret-device-token".into(),
    }
}

fn mark_connected(core: &Core) {
    let file = connected_link_file();
    *core.inner.link_file.lock().unwrap() = Some(file.clone());
    core.inner.state.lock().unwrap().link = LinkStatus::Connected {
        mode: kaleidoscope_contract::ServerMode::Remote,
        server_url: file.server_url,
        device_name: file.device_name,
    };
}

fn mark_layout_synced(core: &Core) {
    let device_id = core.inner.link_file.lock().unwrap().as_ref().unwrap().device_id.clone();
    let mut state = core.inner.state.lock().unwrap();
    state.sync.device_id = Some(device_id);
    state.sync.merged = true;
    state.sync.pending.clear();
    drop(state);
    core.inner.layout_signal.notify();
}

#[test]
fn builtin_raw_storage_uses_declarations_and_translates_change_events() {
    use kaleidoscope_contract::app_storage::{
        AppValueMeta, ExpectedRevision, StorageKind, StorageUpdate,
    };
    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let client = Arc::new(FakeRegistryClient::default());
    client.raw_values_enabled.store(true, Ordering::SeqCst);
    let core = open_core_with_client(temp.path(), vec![], &host, client.clone());
    let (_, desktop) = active_ids(&core);
    let window = open_window(&core, &desktop, "agent");
    mark_connected(&core);
    mark_layout_synced(&core);
    let default = crate::app_storage::read(&core.inner, &window, "agents").unwrap();
    assert!(!default.exists);
    assert!(default
        .content
        .as_array()
        .is_some_and(|items| !items.is_empty()));
    let invalid = crate::app_storage::write(
        &core.inner,
        &window,
        "agents",
        json!("invalid"),
        ExpectedRevision(None),
    )
    .unwrap_err();
    assert_eq!(invalid.code, ErrorCode::InvalidRequest);
    let revision = crate::app_storage::write(
        &core.inner,
        &window,
        "agents",
        json!([]),
        ExpectedRevision(None),
    )
    .unwrap();
    let stored = crate::app_storage::read(&core.inner, &window, "agents").unwrap();
    assert_eq!(stored.content, json!([]));
    assert_eq!(stored.revision.as_deref(), Some(revision.as_str()));

    let (tx, rx) = mpsc::channel();
    core.subscribe(Box::new(move |event| {
        let _ = tx.send(event.clone());
    }));
    let item = AppValueMeta {
        key: "settings/agents".into(),
        kind: StorageKind::Json,
        revision: Some(revision),
    };
    crate::registry_events::apply_event(
        &core.inner,
        0,
        DeviceEvent::AppValueChanged {
            app_id: "agent".into(),
            bucket_id: "bucket".into(),
            item: item.clone(),
        },
    );
    let event = rx.recv_timeout(Duration::from_secs(1)).unwrap();
    assert!(
        matches!(event, CoreEvent::StorageUpdate { window_id, update: StorageUpdate::Changed { changed } } if window_id == window && changed.bucket_id == "bucket" && changed.item.entry_id == "agents")
    );
    crate::registry_events::apply_event(
        &core.inner,
        0,
        DeviceEvent::AppValuesSnapshot {
            app_id: "agent".into(),
            bucket_id: "bucket".into(),
            items: vec![item],
        },
    );
    let event = rx.recv_timeout(Duration::from_secs(1)).unwrap();
    assert!(
        matches!(event, CoreEvent::StorageUpdate { window_id, update: StorageUpdate::Snapshot { snapshot } } if window_id == window && snapshot.bucket_id == "bucket" && snapshot.items[0].entry_id == "agents")
    );
}

fn registry_app(version: u32, definition_json: &str) -> RegistryApp {
    let definition = serde_json::from_str(definition_json).unwrap();
    let parsed: kaleidoscope_contract::AppDefinition = definition;
    RegistryApp {
        app: App {
            origin: None,
            installed_version: None,
            id: parsed.id.clone(),
            name: parsed.name.clone(),
            current_version: version,
            created_at: "2026-10-29T00:00:00Z".into(),
            updated_at: "2026-10-29T00:00:00Z".into(),
            fingerprint: None,
        },
        version: AppVersion {
            app_id: parsed.id.clone(),
            version,
            definition: parsed,
            created_at: "2026-10-29T00:00:00Z".into(),
        },
        fingerprint: None,
    }
}

#[test]
fn registry_import_keeps_existing_chat_without_provider() {
    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let client = registry_client();
    let core = open_core_with_client(&temp.path().join("data"), vec![], &host, client);
    let legacy = include_str!("../../contract/tests/legacy-workspace-pas.json");
    let mut state = core.inner.state.lock().unwrap();
    assert!(crate::app_commands::import_registry(
        &mut state,
        registry_app(1, legacy)
    ));
    let version = state
        .shared
        .app_versions
        .iter()
        .find(|version| version.app_id == "workspace-pas")
        .unwrap();
    assert!(version.definition.agent.is_none());
}

fn wait_until(mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        if condition() {
            return;
        }
        thread::sleep(Duration::from_millis(5));
    }
    assert!(condition(), "condition did not become true");
}

#[test]
fn app_import_rejects_a_definition_path_outside_the_picked_folder() {
    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let core = open_core(&temp.path().join("data"), vec![], &host);
    let mut definition: Value = serde_json::from_str(&test_definition(MD_EDITOR)).unwrap();
    definition["ui"]["children"][1]["tabs"][1]["child"]["file"]["path"] = json!("../secret.md");

    let error = expect_error(
        core.handle(CoreRequest::AppImport {
            definition_json: definition.to_string(),
        }),
        ErrorCode::InvalidAppDefinition,
    );
    assert!(error.details.iter().any(|detail| detail.contains("경로")));
}

#[test]
fn file_paths_reject_traversal_absolute_windows_and_outside_symlinks() {
    let temp = TempDir::new().unwrap();
    let data_dir = temp.path().join("data");
    let root = temp.path().join("docs");
    let outside = temp.path().join("outside");
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("secret.md"), "secret").unwrap();

    let host = Arc::new(FakeHost::default());
    host.choose(Some(root.clone()));
    let core = seeded_core(&data_dir, &host);
    let (_, desktop_id) = active_ids(&core);
    let window_id = open_window(&core, &desktop_id, "test-md-editor");
    pick_folder(&core, &window_id);

    for path in [
        "../x.md",
        "/etc/passwd",
        "C:/x.md",
        r"a\b.md",
        "a/../../b.md",
    ] {
        expect_error(
            core.handle(CoreRequest::FilesRead {
                window_id: window_id.clone(),
                permission: "docs".into(),
                path: path.into(),
            }),
            ErrorCode::PathOutsideRoot,
        );
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        symlink(outside.join("secret.md"), root.join("escape.md")).unwrap();
        expect_error(
            core.handle(CoreRequest::FilesRead {
                window_id: window_id.clone(),
                permission: "docs".into(),
                path: "escape.md".into(),
            }),
            ErrorCode::PathOutsideRoot,
        );

        symlink(outside.join("new.md"), root.join("broken-escape.md")).unwrap();
        expect_error(
            core.handle(CoreRequest::FilesWrite {
                window_id: window_id.clone(),
                permission: "docs".into(),
                path: "broken-escape.md".into(),
                text: "outside".into(),
                expected_revision: None,
            }),
            ErrorCode::PathOutsideRoot,
        );
        assert!(!outside.join("new.md").exists());

        // 밖을 가리키는 링크가 있어도 폴더 목록은 실패하지 않고 그 항목만 뺀다.
        symlink(&outside, root.join("escape-dir")).unwrap();
        fs::write(root.join("inside.md"), "inside").unwrap();
        let names = match core
            .handle(CoreRequest::FilesList {
                window_id,
                permission: "docs".into(),
                dir: String::new(),
            })
            .unwrap()
        {
            CoreReply::FilesList { entries } => entries
                .into_iter()
                .map(|entry| entry.name)
                .collect::<Vec<_>>(),
            reply => panic!("unexpected reply: {reply:?}"),
        };
        assert_eq!(names, vec!["inside.md".to_string()]);
    }
}

#[test]
fn files_list_reports_size_and_modified_time() {
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("docs");
    fs::create_dir_all(root.join("notes")).unwrap();
    fs::write(root.join("a.md"), "12345").unwrap();
    let host = Arc::new(FakeHost::default());
    host.choose(Some(root));
    let core = seeded_core(&temp.path().join("data"), &host);
    let (_, desktop_id) = active_ids(&core);
    let window_id = open_window(&core, &desktop_id, "test-md-editor");
    pick_folder(&core, &window_id);
    let entries = match core
        .handle(CoreRequest::FilesList {
            window_id,
            permission: "docs".into(),
            dir: String::new(),
        })
        .unwrap()
    {
        CoreReply::FilesList { entries } => entries,
        reply => panic!("unexpected reply: {reply:?}"),
    };
    let names = entries
        .iter()
        .map(|entry| entry.name.as_str())
        .collect::<Vec<_>>();
    assert_eq!(names, vec!["notes", "a.md"]);
    assert_eq!(entries[0].size, 0);
    assert_eq!(entries[1].size, 5);
    for entry in &entries {
        assert!(
            entry.modified.ends_with('Z') && entry.modified.len() == "2026-10-30T01:02:03Z".len(),
            "{}",
            entry.modified
        );
    }
}

#[test]
fn file_commands_enforce_declared_access_and_folder_grants() {
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("docs");
    fs::create_dir_all(&root).unwrap();
    let host = Arc::new(FakeHost::default());
    host.choose(Some(root));
    let core = seeded_core(&temp.path().join("data"), &host);
    let (_, desktop_id) = active_ids(&core);
    let editor_id = open_window(&core, &desktop_id, "test-md-editor");
    let viewer = import(&core, &test_definition(MD_VIEWER));
    assert!(matches!(viewer, CoreReply::AppImport { .. }));
    let viewer_id = open_window(&core, &desktop_id, "test-md-viewer");

    expect_error(
        core.handle(CoreRequest::FilesWrite {
            window_id: viewer_id.clone(),
            permission: "docs".into(),
            path: "read-only.md".into(),
            text: "x".into(),
            expected_revision: None,
        }),
        ErrorCode::PermissionDenied,
    );
    expect_error(
        core.handle(CoreRequest::FilesRead {
            window_id: editor_id.clone(),
            permission: "missing".into(),
            path: "a.md".into(),
        }),
        ErrorCode::PermissionDenied,
    );
    expect_error(
        core.handle(CoreRequest::FilesRead {
            window_id: editor_id,
            permission: "docs".into(),
            path: "a.md".into(),
        }),
        ErrorCode::NotGranted,
    );
}

#[test]
fn file_write_checks_revisions_and_preserves_crlf_bytes() {
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("docs");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("notes.md"), b"first\r\n").unwrap();
    let host = Arc::new(FakeHost::default());
    host.choose(Some(root.clone()));
    let core = seeded_core(&temp.path().join("data"), &host);
    let (_, desktop_id) = active_ids(&core);
    let window_id = open_window(&core, &desktop_id, "test-md-editor");
    pick_folder(&core, &window_id);

    let revision = match core
        .handle(CoreRequest::FilesRead {
            window_id: window_id.clone(),
            permission: "docs".into(),
            path: "notes.md".into(),
        })
        .unwrap()
    {
        CoreReply::FilesRead { revision, .. } => revision,
        reply => panic!("unexpected reply: {reply:?}"),
    };
    fs::write(root.join("notes.md"), b"changed\r\n").unwrap();
    expect_error(
        core.handle(CoreRequest::FilesWrite {
            window_id: window_id.clone(),
            permission: "docs".into(),
            path: "notes.md".into(),
            text: "stale\r\n".into(),
            expected_revision: Some(revision),
        }),
        ErrorCode::Conflict,
    );
    expect_error(
        core.handle(CoreRequest::FilesWrite {
            window_id: window_id.clone(),
            permission: "docs".into(),
            path: "notes.md".into(),
            text: "overwrite".into(),
            expected_revision: None,
        }),
        ErrorCode::Conflict,
    );

    let current_revision = match core
        .handle(CoreRequest::FilesRead {
            window_id: window_id.clone(),
            permission: "docs".into(),
            path: "notes.md".into(),
        })
        .unwrap()
    {
        CoreReply::FilesRead { revision, .. } => revision,
        reply => panic!("unexpected reply: {reply:?}"),
    };
    core.handle(CoreRequest::FilesWrite {
        window_id,
        permission: "docs".into(),
        path: "notes.md".into(),
        text: "saved\r\n".into(),
        expected_revision: Some(current_revision),
    })
    .unwrap();
    assert_eq!(fs::read(root.join("notes.md")).unwrap(), b"saved\r\n");
}

#[test]
fn state_reopens_with_workspace_desktop_window_state_rect_and_grant() {
    let temp = TempDir::new().unwrap();
    let data_dir = temp.path().join("data");
    let root = temp.path().join("docs");
    fs::create_dir_all(&root).unwrap();
    let host = Arc::new(FakeHost::default());
    host.choose(Some(root));
    let core = seeded_core(&data_dir, &host);
    let (workspace_id, desktop_id) = active_ids(&core);
    let second = match core
        .handle(CoreRequest::DesktopCreate {
            workspace_id: workspace_id.clone(),
            name: "데스크톱 둘".into(),
        })
        .unwrap()
    {
        CoreReply::DesktopCreate { desktop } => desktop.id,
        reply => panic!("unexpected reply: {reply:?}"),
    };
    let window_id = open_window(&core, &desktop_id, "test-md-editor");
    core.handle(CoreRequest::WindowSetRect {
        window_id: window_id.clone(),
        rect: Rect {
            x: 17,
            y: 29,
            width: 900,
            height: 700,
        },
    })
    .unwrap();
    let mut state = BTreeMap::new();
    state.insert("current_file".into(), json!("notes/readme.md"));
    core.handle(CoreRequest::WindowSetState {
        window_id: window_id.clone(),
        state,
    })
    .unwrap();
    pick_folder(&core, &window_id);
    core.handle(CoreRequest::WorkspaceCreate {
        name: "다른 작업".into(),
    })
    .unwrap();
    core.handle(CoreRequest::DesktopActivate { desktop_id: second })
        .unwrap();
    let before = snapshot(&core);
    drop(core);

    let reopened = seeded_core(&data_dir, &host);
    assert_eq!(snapshot(&reopened), before);
    assert!(data_dir.join("state.json").exists());
    assert!(data_dir.join("device.json").exists());
}

#[test]
fn import_seeds_versions_migrates_window_state_and_rejects_newer_requirements() {
    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let root = temp.path().join("docs");
    fs::create_dir_all(&root).unwrap();
    host.choose(Some(root));
    let core = seeded_core(&temp.path().join("data"), &host);
    let (_, desktop_id) = active_ids(&core);
    let window_id = open_window(&core, &desktop_id, "test-md-editor");
    pick_folder(&core, &window_id);
    let mut old_state = BTreeMap::new();
    old_state.insert("current_file".into(), json!("old.md"));
    core.handle(CoreRequest::WindowSetState {
        window_id: window_id.clone(),
        state: old_state,
    })
    .unwrap();

    let mut definition: Value = serde_json::from_str(&test_definition(MD_EDITOR)).unwrap();
    definition["name"] = json!("마크다운 편집기 새 버전");
    definition["state"] = json!({"source": 0, "current_file": null, "current_document": null});
    definition["state_migrate"] = json!({"source": "$state.current_file != null ? 1 : 0"});
    definition["ui"] = json!({
        "type": "markdown",
        "file": { "permission": "docs", "path": { "state": "current_file" } }
    });
    import(&core, &definition.to_string());

    let snapshot = snapshot(&core);
    let app = snapshot
        .shared
        .apps
        .iter()
        .find(|app| app.id == "test-md-editor")
        .unwrap();
    assert_eq!(app.current_version, 2);
    let window = snapshot
        .shared
        .windows
        .iter()
        .find(|window| window.id == window_id)
        .unwrap();
    assert_eq!(window.app_version, 2);
    assert_eq!(
        window.state.get("source").and_then(Value::as_f64),
        Some(1.0)
    );
    assert_eq!(window.state.get("current_file"), Some(&json!("old.md")));
    assert_eq!(window.state.get("current_document"), Some(&json!(null)));
    assert!(snapshot
        .device
        .grants
        .iter()
        .any(|grant| { grant.window_id == window_id && grant.permission == "docs" }));

    let mut unsupported: Value = serde_json::from_str(&test_definition(MD_EDITOR)).unwrap();
    unsupported["requires"]["blocks"] = json!(99);
    expect_error(
        core.handle(CoreRequest::AppImport {
            definition_json: unsupported.to_string(),
        }),
        ErrorCode::UnsupportedApp,
    );
}

#[test]
fn state_changes_emit_one_snapshot_event_and_file_reads_failures_emit_none() {
    let temp = TempDir::new().unwrap();
    let data_dir = temp.path().join("data");
    let root = temp.path().join("docs");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("notes.md"), b"notes").unwrap();
    let host = Arc::new(FakeHost::default());
    host.choose(Some(root));
    let core = seeded_core(&data_dir, &host);
    let events = Arc::new(Mutex::new(Vec::<CoreEvent>::new()));
    let listener_events = events.clone();
    core.subscribe(Box::new(move |event| {
        listener_events.lock().unwrap().push(event.clone());
    }));

    let check_one = |events: &Mutex<Vec<CoreEvent>>| {
        let mut events = events.lock().unwrap();
        assert_eq!(events.len(), 1);
        assert!(matches!(events[0], CoreEvent::StateChanged { .. }));
        events.clear();
    };
    let (workspace_id, desktop_id) = active_ids(&core);

    core.handle(CoreRequest::DesktopActivate {
        desktop_id: desktop_id.clone(),
    })
    .unwrap();
    check_one(&events);

    let created_workspace = match core
        .handle(CoreRequest::WorkspaceCreate {
            name: "추가 작업".into(),
        })
        .unwrap()
    {
        CoreReply::WorkspaceCreate { workspace, .. } => workspace.id,
        reply => panic!("unexpected reply: {reply:?}"),
    };
    check_one(&events);
    core.handle(CoreRequest::WorkspaceRename {
        workspace_id: created_workspace.clone(),
        name: "이름 변경".into(),
    })
    .unwrap();
    check_one(&events);
    core.handle(CoreRequest::WorkspaceActivate {
        workspace_id: workspace_id.clone(),
    })
    .unwrap();
    check_one(&events);
    core.handle(CoreRequest::WorkspaceDelete {
        workspace_id: created_workspace,
    })
    .unwrap();
    check_one(&events);

    let second_desktop = match core
        .handle(CoreRequest::DesktopCreate {
            workspace_id: workspace_id.clone(),
            name: "두 번째 데스크톱".into(),
        })
        .unwrap()
    {
        CoreReply::DesktopCreate { desktop } => desktop.id,
        reply => panic!("unexpected reply: {reply:?}"),
    };
    check_one(&events);
    core.handle(CoreRequest::DesktopRename {
        desktop_id: second_desktop.clone(),
        name: "이름 변경".into(),
    })
    .unwrap();
    check_one(&events);
    core.handle(CoreRequest::DesktopActivate {
        desktop_id: desktop_id.clone(),
    })
    .unwrap();
    check_one(&events);
    core.handle(CoreRequest::DesktopActivate {
        desktop_id: second_desktop.clone(),
    })
    .unwrap();
    check_one(&events);
    core.handle(CoreRequest::DesktopDelete {
        desktop_id: second_desktop,
    })
    .unwrap();
    check_one(&events);

    let mut next_definition: Value = serde_json::from_str(&test_definition(MD_EDITOR)).unwrap();
    next_definition["name"] = json!("편집기 v2");
    import(&core, &next_definition.to_string());
    check_one(&events);
    let window_id = open_window(&core, &desktop_id, "test-md-editor");
    check_one(&events);
    core.handle(CoreRequest::WindowSetRect {
        window_id: window_id.clone(),
        rect: Rect {
            x: 8,
            y: 8,
            width: 880,
            height: 600,
        },
    })
    .unwrap();
    check_one(&events);
    core.handle(CoreRequest::WindowRaise {
        window_id: window_id.clone(),
    })
    .unwrap();
    check_one(&events);
    let mut state = BTreeMap::new();
    state.insert("current_file".into(), json!("notes.md"));
    core.handle(CoreRequest::WindowSetState {
        window_id: window_id.clone(),
        state,
    })
    .unwrap();
    check_one(&events);
    pick_folder(&core, &window_id);
    check_one(&events);
    core.handle(CoreRequest::FilesList {
        window_id: window_id.clone(),
        permission: "docs".into(),
        dir: String::new(),
    })
    .unwrap();
    assert!(events.lock().unwrap().is_empty());
    core.handle(CoreRequest::FilesRead {
        window_id: window_id.clone(),
        permission: "docs".into(),
        path: "notes.md".into(),
    })
    .unwrap();
    assert!(events.lock().unwrap().is_empty());
    core.handle(CoreRequest::FilesWrite {
        window_id: window_id.clone(),
        permission: "docs".into(),
        path: "created.md".into(),
        text: "created".into(),
        expected_revision: None,
    })
    .unwrap();
    {
        let mut emitted = events.lock().unwrap();
        assert_eq!(emitted.len(), 1);
        assert!(matches!(emitted[0], CoreEvent::FilesChanged { .. }));
        emitted.clear();
    }
    core.handle(CoreRequest::WindowClose { window_id }).unwrap();
    check_one(&events);

    core.handle(CoreRequest::StateGet {}).unwrap();
    assert!(events.lock().unwrap().is_empty());
    core.handle(CoreRequest::FilesRead {
        window_id: "missing".into(),
        permission: "docs".into(),
        path: "notes.md".into(),
    })
    .unwrap_err();
    assert!(events.lock().unwrap().is_empty());
}

#[test]
fn failed_local_state_change_restores_state_and_emits_no_event() {
    let temp = TempDir::new().unwrap();
    let core = open_core(temp.path(), vec![], &Arc::new(FakeHost::default()));
    let events = Arc::new(Mutex::new(Vec::<CoreEvent>::new()));
    let listener_events = events.clone();
    core.subscribe(Box::new(move |event| {
        listener_events.lock().unwrap().push(event.clone());
    }));
    let (workspace_id, _) = active_ids(&core);

    let error = core
        .apply_state_change_mode(true, |state| {
            state.device.active_workspace_id = Some("없는-작업".into());
            Err::<CoreReply, CoreError>(
                kaleidoscope_contract::errors::DESK_WORKSPACE_RENAME_NOT_FOUND(),
            )
        })
        .unwrap_err();

    assert_eq!(error.id.as_deref(), Some("DESK_WORKSPACE_RENAME_NOT_FOUND"));
    let active_workspace_id = core
        .inner
        .state
        .lock()
        .unwrap()
        .device
        .active_workspace_id
        .clone();
    assert_eq!(active_workspace_id.as_deref(), Some(workspace_id.as_str()));
    assert!(events.lock().unwrap().is_empty());
}

#[test]
fn unreadable_state_json_is_renamed_and_core_starts_with_empty_state() {
    let temp = TempDir::new().unwrap();
    let data_dir = temp.path().join("data");
    fs::create_dir_all(&data_dir).unwrap();
    fs::write(data_dir.join("state.json"), b"{broken").unwrap();
    let host = Arc::new(FakeHost::default());

    let core = open_core(&data_dir, vec![], &host);
    let snapshot = snapshot(&core);
    assert_eq!(snapshot.shared.workspaces.len(), 1);
    assert_eq!(snapshot.shared.apps.len(), 9);
    assert!(fs::read_dir(&data_dir).unwrap().any(|entry| {
        entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with("state.json.broken-")
    }));
}

#[test]
fn window_patch_state_preserves_keys_and_validates_merged_state() {
    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let mut definition: Value = serde_json::from_str(&test_definition(MD_VIEWER)).unwrap();
    definition["state"] = json!({"a": 0, "b": 0, "current_file": null});
    let core = open_core(temp.path(), vec![definition.to_string()], &host);
    let (_, desktop_id) = active_ids(&core);
    let window_id = open_window(&core, &desktop_id, "test-md-viewer");
    let patch = |id: &str, value: Value| {
        let request: CoreRequest = serde_json::from_value(json!({
            "op": "window.patch_state", "window_id": id, "patch": value
        }))
        .unwrap();
        core.handle(request)
    };
    let first = patch(&window_id, json!({"a": 1})).unwrap();
    let first = serde_json::to_value(first).unwrap();
    assert_eq!(
        first["window"]["state"],
        json!({"a": 1, "b": 0, "current_file": null})
    );
    let second = patch(&window_id, json!({"b": 1})).unwrap();
    let second = serde_json::to_value(second).unwrap();
    assert_eq!(
        second["window"]["state"],
        json!({"a": 1, "b": 1, "current_file": null})
    );
    assert_eq!(
        expect_error(
            patch(&window_id, json!({"unknown": 1})),
            ErrorCode::InvalidRequest
        )
        .id
        .as_deref(),
        Some("DESK_WINDOW_STATE_KEY_NOT_DECLARED")
    );
    assert_eq!(
        expect_error(patch("missing", json!({"a": 1})), ErrorCode::NotFound)
            .id
            .as_deref(),
        Some("DESK_WINDOW_STATE_WINDOW_NOT_FOUND")
    );
    assert_eq!(
        snapshot(&core)
            .shared
            .windows
            .iter()
            .find(|window| window.id == window_id)
            .unwrap()
            .state,
        BTreeMap::from([
            ("a".into(), json!(1)),
            ("b".into(), json!(1)),
            ("current_file".into(), Value::Null)
        ])
    );
    let half = "x".repeat(kaleidoscope_contract::WINDOW_STATE_MAX_BYTES / 2);
    patch(&window_id, json!({"a": half})).unwrap();
    assert_eq!(
        expect_error(
            patch(&window_id, json!({"b": half})),
            ErrorCode::InvalidRequest
        )
        .id
        .as_deref(),
        Some("DESK_WINDOW_STATE_TOO_LARGE")
    );
    assert_eq!(
        snapshot(&core)
            .shared
            .windows
            .iter()
            .find(|window| window.id == window_id)
            .unwrap()
            .state["b"],
        json!(1)
    );
}

#[test]
fn invalid_state_and_last_workspace_or_desktop_deletions_are_rejected() {
    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let core = seeded_core(&temp.path().join("data"), &host);
    let (workspace_id, desktop_id) = active_ids(&core);
    expect_error(
        core.handle(CoreRequest::WorkspaceDelete {
            workspace_id: workspace_id.clone(),
        }),
        ErrorCode::InvalidRequest,
    );
    let desktop_error = expect_error(
        core.handle(CoreRequest::DesktopDelete {
            desktop_id: desktop_id.clone(),
        }),
        ErrorCode::InvalidRequest,
    );
    assert_eq!(
        desktop_error.id.as_deref(),
        Some("DESK_DESKTOP_DELETE_LAST")
    );
    assert_eq!(
        desktop_error.message,
        "마지막 데스크톱은 지울 수 없습니다. 새 데스크톱을 먼저 만드세요."
    );
    let window_id = open_window(&core, &desktop_id, "test-md-editor");
    let mut invalid_state = BTreeMap::new();
    invalid_state.insert("not_declared".into(), JsonValue::Null);
    expect_error(
        core.handle(CoreRequest::WindowSetState {
            window_id,
            state: invalid_state,
        }),
        ErrorCode::InvalidRequest,
    );
}

#[test]
fn link_start_pairs_saves_token_privately_and_connects_after_snapshot() {
    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let client = registry_client();
    *client.pair_start.lock().unwrap() = Some(Ok(PairStartReply {
        device_code: "private-device-code".into(),
        user_code: "K7PQ-4XMR".into(),
        expires_at: "2999-12-31T00:00:00Z".into(),
        interval_secs: 1,
    }));
    client
        .pair_polls
        .lock()
        .unwrap()
        .push_back(Ok(PairPollReply::Approved {
            device_id: "device-1".into(),
            token: "secret-device-token".into(),
        }));
    client
        .streams
        .lock()
        .unwrap()
        .push_back(Ok(vec![DeviceEvent::AppsSnapshot {
            apps: vec![],
            deleted: vec![],
        }]));
    let core = open_core_with_client(&temp.path().join("data"), vec![], &host, client);
    let (tx, rx) = mpsc::channel();
    core.subscribe(Box::new(move |event| {
        let _ = tx.send(event.clone());
    }));

    let reply = core
        .handle(CoreRequest::LinkStart { server_url: None })
        .unwrap();
    assert!(matches!(reply, CoreReply::LinkStart { user_code, .. } if user_code == "K7PQ-4XMR"));
    let mut observed = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        if let Ok(event) = rx.recv_timeout(Duration::from_millis(50)) {
            let connected = matches!(
                event,
                CoreEvent::StateChanged {
                    snapshot: ShellSnapshot {
                        link: LinkStatus::Connected { .. },
                        ..
                    },
                    ..
                }
            );
            observed.push(event);
            if connected {
                break;
            }
        }
    }
    assert!(observed.iter().any(|event| matches!(
        event,
        CoreEvent::StateChanged { snapshot: ShellSnapshot { link: LinkStatus::Pairing { user_code, .. }, .. }, .. }
            if user_code == "K7PQ-4XMR"
    )));
    assert!(observed.iter().any(|event| matches!(
        event,
        CoreEvent::StateChanged {
            snapshot: ShellSnapshot {
                link: LinkStatus::Connected { .. },
                ..
            },
            ..
        }
    )));
    assert!(observed.iter().all(|event| {
        !serde_json::to_string(event)
            .unwrap()
            .contains("secret-device-token")
    }));
    let link_json = fs::read_to_string(temp.path().join("data/link.json")).unwrap();
    assert!(link_json.contains("secret-device-token"));
    core.handle(CoreRequest::LinkUnlink {}).unwrap();
}

#[test]
fn link_start_rejects_empty_server_url_when_no_default_is_configured() {
    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let client = registry_client();
    let core = Core::open_with_client(
        CoreConfig {
            media_origin: None,
            cache_dir: None,
            embedded_server: None,
            data_dir: temp.path().join("data"),
            seed_definitions: vec![],
            server_url: String::new(),
            device_name: "test-device".into(),
        },
        host,
        client,
    )
    .unwrap();

    expect_error(
        core.handle(CoreRequest::LinkStart { server_url: None }),
        ErrorCode::InvalidRequest,
    );
    expect_error(
        core.handle(CoreRequest::LinkStart {
            server_url: Some("  \t ".into()),
        }),
        ErrorCode::InvalidRequest,
    );
}

#[test]
fn registry_events_update_cache_dedupe_versions_and_order_open_requests() {
    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let docs = temp.path().join("docs");
    fs::create_dir_all(&docs).unwrap();
    host.choose(Some(docs));
    let client = registry_client();
    let core = open_core_with_client(
        &temp.path().join("data"),
        vec![test_definition(MD_EDITOR)],
        &host,
        Arc::clone(&client),
    );
    mark_connected(&core);
    let (_, desktop_id) = active_ids(&core);
    let window_id = open_window(&core, &desktop_id, "test-md-editor");
    let mut old_state = BTreeMap::new();
    old_state.insert("current_file".into(), json!("notes/old.md"));
    core.handle(CoreRequest::WindowSetState {
        window_id: window_id.clone(),
        state: old_state,
    })
    .unwrap();
    pick_folder(&core, &window_id);

    let mut next_definition: Value = serde_json::from_str(&test_definition(MD_EDITOR)).unwrap();
    next_definition["name"] = json!("레지스트리 편집기");
    next_definition.as_object_mut().unwrap().remove("opens");
    next_definition
        .as_object_mut()
        .unwrap()
        .remove("state_migrate");
    next_definition["state"] = json!({"new_key": "기본값"});
    next_definition["ui"] = json!({
        "type": "markdown_view",
        "file": { "permission": "docs", "path": "readme.md" }
    });
    let next_json = next_definition.to_string();
    let version7 = registry_app(7, &next_json);
    let mut unsupported: Value = serde_json::from_str(&next_json).unwrap();
    unsupported["requires"]["blocks"] = json!(99);
    client.streams.lock().unwrap().push_back(Ok(vec![
        DeviceEvent::AppsSnapshot {
            apps: vec![version7.clone()],
            deleted: vec![],
        },
        DeviceEvent::AppPublished {
            app: version7,
            open: false,
            workspace_id: None,
        },
        DeviceEvent::AppPublished {
            app: registry_app(8, &unsupported.to_string()),
            open: false,
            workspace_id: None,
        },
        DeviceEvent::AppOpen {
            app_id: "missing-app".into(),
            workspace_id: None,
        },
        DeviceEvent::AppOpen {
            app_id: "test-md-editor".into(),
            workspace_id: None,
        },
        DeviceEvent::AppPublished {
            app: registry_app(8, &next_json),
            open: true,
            workspace_id: None,
        },
    ]));
    let (tx, rx) = mpsc::channel();
    core.subscribe(Box::new(move |event| {
        let _ = tx.send(event.clone());
    }));
    crate::link::start_stream(Arc::clone(&core.inner), 0, connected_link_file());

    let mut events = Vec::new();
    let mut open_requests = 0;
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline && open_requests < 2 {
        if let Ok(event) = rx.recv_timeout(Duration::from_millis(50)) {
            if matches!(event, CoreEvent::AppOpenRequested { .. }) {
                open_requests += 1;
            }
            events.push(event);
        }
    }
    assert_eq!(open_requests, 2);
    let snapshot = snapshot(&core);
    let app = snapshot
        .shared
        .apps
        .iter()
        .find(|app| app.id == "test-md-editor")
        .unwrap();
    assert_eq!(app.current_version, 8);
    assert_eq!(
        snapshot
            .shared
            .app_versions
            .iter()
            .filter(|version| version.app_id == "test-md-editor")
            .count(),
        1
    );
    let window = snapshot
        .shared
        .windows
        .iter()
        .find(|window| window.id == window_id)
        .unwrap();
    assert_eq!(window.app_version, 8);
    assert_eq!(
        window.state,
        BTreeMap::from([("new_key".into(), json!("기본값"))])
    );
    assert_eq!(snapshot.device.grants.len(), 1);

    let state_changed_indices = events
        .iter()
        .enumerate()
        .filter_map(|(index, event)| {
            matches!(event, CoreEvent::StateChanged { .. }).then_some(index)
        })
        .collect::<Vec<_>>();
    let open_indices = events
        .iter()
        .enumerate()
        .filter_map(|(index, event)| {
            matches!(event, CoreEvent::AppOpenRequested { .. }).then_some(index)
        })
        .collect::<Vec<_>>();
    assert_eq!(state_changed_indices.len(), 2);
    assert!(state_changed_indices[1] < open_indices[1]);
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(event, CoreEvent::AppOpenRequested { app_id, .. } if app_id == "missing-app"))
            .count(),
        0
    );
    core.handle(CoreRequest::LinkUnlink {}).unwrap();
}

#[test]
fn connected_import_uploads_and_preserves_server_validation_error() {
    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let client = registry_client();
    let core = open_core_with_client(
        &temp.path().join("data"),
        vec![],
        &host,
        Arc::clone(&client),
    );
    mark_connected(&core);
    client
        .uploads
        .lock()
        .unwrap()
        .push_back(Ok(registry_app(42, &test_definition(MD_EDITOR))));
    let reply = core
        .handle(CoreRequest::AppImport {
            definition_json: test_definition(MD_EDITOR),
        })
        .unwrap();
    assert!(
        matches!(reply, CoreReply::AppImport { app, version } if app.current_version == 42 && version.version == 42)
    );
    assert_eq!(
        client.upload_requests.lock().unwrap()[0].definition_json,
        test_definition(MD_EDITOR)
    );
    assert_eq!(
        snapshot(&core)
            .shared
            .apps
            .iter()
            .find(|app| app.id == "test-md-editor")
            .unwrap()
            .current_version,
        42
    );

    let expected = kaleidoscope_contract::errors::DESK_APP_IMPORT_UNSUPPORTED_SHELL()
        .and_details(vec!["requires.blocks=99".into()]);
    client
        .uploads
        .lock()
        .unwrap()
        .push_back(Err(RegistryError::Validation(expected.clone())));
    let actual = expect_error(
        core.handle(CoreRequest::AppImport {
            definition_json: test_definition(MD_EDITOR),
        }),
        ErrorCode::UnsupportedApp,
    );
    assert_eq!(actual, expected);

    core.inner.state.lock().unwrap().link = LinkStatus::Offline {
        mode: kaleidoscope_contract::ServerMode::Remote,
        server_url: "https://registry.test".into(),
        device_name: "test-device".into(),
        reason: None,
    };
    let error = expect_error(
        core.handle(CoreRequest::AppImport {
            definition_json: test_definition(MD_EDITOR),
        }),
        ErrorCode::Server,
    );
    assert_eq!(error.id.as_deref(), Some("APP_IMPORT_SERVER_NOT_CONNECTED"));
    assert_eq!(
        error.message,
        "kaleidoscope 서버에 연결되어 있지 않아 앱을 가져올 수 없습니다. 서버를 연결한 뒤 다시 시도하세요."
    );
}

#[test]
fn regression_unlinked_import_persists_removed_folder_grants() {
    let temp = TempDir::new().unwrap();
    let data_dir = temp.path().join("data");
    let host = Arc::new(FakeHost::default());
    let docs = temp.path().join("docs");
    fs::create_dir_all(&docs).unwrap();
    host.choose(Some(docs));
    let core = seeded_core(&data_dir, &host);
    let (_, desktop_id) = active_ids(&core);
    let window_id = open_window(&core, &desktop_id, "test-md-editor");
    pick_folder(&core, &window_id);
    assert_eq!(snapshot(&core).device.grants.len(), 1);

    let mut next_definition: Value = serde_json::from_str(&test_definition(MD_EDITOR)).unwrap();
    next_definition["permissions"] = json!([
        { "module": "files", "id": "manuals", "access": "readwrite", "label": "문서 폴더" }
    ]);
    next_definition["ui"]["children"][0]["tabs"][1]["child"]["root"]["permission"] =
        json!("manuals");
    next_definition["ui"]["children"][1]["tabs"][1]["child"]["file"]["permission"] =
        json!("manuals");
    next_definition["opens"]["permission"] = json!("manuals");
    import(&core, &next_definition.to_string());
    assert!(snapshot(&core).device.grants.is_empty());
    drop(core);

    let reopened = open_core(&data_dir, vec![], &host);
    assert!(snapshot(&reopened).device.grants.is_empty());
}

#[test]
fn connected_import_persists_removed_folder_grants() {
    let temp = TempDir::new().unwrap();
    let data_dir = temp.path().join("data");
    let host = Arc::new(FakeHost::default());
    let docs = temp.path().join("docs");
    fs::create_dir_all(&docs).unwrap();
    host.choose(Some(docs));
    let client = registry_client();
    let core = open_core_with_client(
        &data_dir,
        vec![test_definition(MD_EDITOR)],
        &host,
        Arc::clone(&client),
    );
    let (_, desktop_id) = active_ids(&core);
    let window_id = open_window(&core, &desktop_id, "test-md-editor");
    pick_folder(&core, &window_id);
    assert_eq!(snapshot(&core).device.grants.len(), 1);

    let mut next_definition: Value = serde_json::from_str(&test_definition(MD_EDITOR)).unwrap();
    next_definition["permissions"] = json!([
        { "module": "files", "id": "manuals", "access": "readwrite", "label": "문서 폴더" }
    ]);
    next_definition["ui"]["children"][0]["tabs"][1]["child"]["root"]["permission"] =
        json!("manuals");
    next_definition["ui"]["children"][1]["tabs"][1]["child"]["file"]["permission"] =
        json!("manuals");
    next_definition["opens"]["permission"] = json!("manuals");
    let definition_json = next_definition.to_string();
    client
        .uploads
        .lock()
        .unwrap()
        .push_back(Ok(registry_app(2, &definition_json)));
    mark_connected(&core);
    core.handle(CoreRequest::AppImport { definition_json })
        .unwrap();

    assert!(snapshot(&core).device.grants.is_empty());
    drop(core);

    let reopened = open_core_with_client(&data_dir, vec![], &host, registry_client());
    assert!(snapshot(&reopened).device.grants.is_empty());
}

#[test]
fn registry_snapshot_applies_server_version_when_only_old_cached_version_matches() {
    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let client = registry_client();
    let core = open_core_with_client(
        &temp.path().join("data"),
        vec![test_definition(MD_EDITOR)],
        &host,
        Arc::clone(&client),
    );
    let mut local_v2: Value = serde_json::from_str(&test_definition(MD_EDITOR)).unwrap();
    local_v2["name"] = json!("로컬 편집기 v2");
    import(&core, &local_v2.to_string());
    assert_eq!(
        snapshot(&core)
            .shared
            .apps
            .iter()
            .find(|app| app.id == "test-md-editor")
            .unwrap()
            .current_version,
        2
    );

    mark_connected(&core);
    client
        .streams
        .lock()
        .unwrap()
        .push_back(Ok(vec![DeviceEvent::AppsSnapshot {
            apps: vec![registry_app(1, &test_definition(MD_EDITOR))],
            deleted: vec![],
        }]));
    crate::link::start_stream(Arc::clone(&core.inner), 0, connected_link_file());

    wait_until(|| {
        snapshot(&core)
            .shared
            .apps
            .iter()
            .any(|app| app.id == "test-md-editor" && app.current_version == 1)
    });
    let state = snapshot(&core).shared;
    assert_eq!(
        state
            .apps
            .iter()
            .find(|app| app.id == "test-md-editor")
            .unwrap()
            .name,
        "마크다운 편집기"
    );
    let versions: Vec<_> = state
        .app_versions
        .iter()
        .filter(|version| version.app_id == "test-md-editor")
        .collect();
    assert_eq!(versions.len(), 1);
    assert_eq!(versions[0].version, 1);
    core.handle(CoreRequest::LinkUnlink {}).unwrap();
}

#[test]
fn saved_link_reconnects_and_unauthorized_stream_revokes_it() {
    let temp = TempDir::new().unwrap();
    let data_dir = temp.path().join("data");
    fs::create_dir_all(&data_dir).unwrap();
    let file = connected_link_file();
    fs::write(
        data_dir.join("link.json"),
        serde_json::to_vec(&file).unwrap(),
    )
    .unwrap();
    let host = Arc::new(FakeHost::default());
    let client = registry_client();
    client
        .streams
        .lock()
        .unwrap()
        .push_back(Err(RegistryError::Unauthorized));
    let core = open_core_with_client(&data_dir, vec![], &host, Arc::clone(&client));
    wait_until(|| matches!(snapshot(&core).link, LinkStatus::Revoked { .. }));
    assert_eq!(client.open_calls.load(Ordering::SeqCst), 1);
    assert!(
        crate::storage::load_link(&data_dir)
            .unwrap()
            .unwrap()
            .revoked
    );
    let remote_workspaces = snapshot(&core).shared.workspaces;
    let restarted = Core::open_with_client(
        CoreConfig {
            media_origin: None,
            cache_dir: None,
            data_dir: data_dir.clone(),
            seed_definitions: vec![],
            server_url: String::new(),
            device_name: "시험".into(),
            embedded_server: Some(crate::EmbeddedServerInfo {
                server_url: "http://127.0.0.1:54321".into(),
                device_id: "local-device".into(),
                token: "local".into(),
            }),
        },
        host,
        client,
    )
    .unwrap();
    assert!(matches!(
        snapshot(&restarted).link,
        LinkStatus::Revoked { .. }
    ));
    assert_eq!(snapshot(&restarted).shared.workspaces, remote_workspaces);
    let saved_link = crate::storage::load_link(&data_dir).unwrap().unwrap();
    assert_eq!(saved_link.mode, kaleidoscope_contract::ServerMode::Remote);
    assert_eq!(saved_link.server_url, "https://registry.test");
    restarted.shutdown();
    assert!(!serde_json::to_string(&snapshot(&core))
        .unwrap()
        .contains("secret-device-token"));
}

#[test]
fn cancel_and_unlink_clear_only_connection_state() {
    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let client = registry_client();
    *client.pair_start.lock().unwrap() = Some(Ok(PairStartReply {
        device_code: "private-device-code".into(),
        user_code: "K7PQ-4XMR".into(),
        expires_at: "2999-12-31T00:00:00Z".into(),
        interval_secs: 1,
    }));
    client
        .pair_polls
        .lock()
        .unwrap()
        .push_back(Ok(PairPollReply::Pending {}));
    let data_dir = temp.path().join("data");
    let core = open_core_with_client(&data_dir, vec![test_definition(MD_EDITOR)], &host, client);
    let before = snapshot(&core).shared;
    core.handle(CoreRequest::LinkStart { server_url: None })
        .unwrap();
    core.handle(CoreRequest::LinkCancel {}).unwrap();
    assert!(matches!(snapshot(&core).link, LinkStatus::Unlinked {}));

    let file = connected_link_file();
    crate::storage::save_link(&data_dir, &file).unwrap();
    *core.inner.link_file.lock().unwrap() = Some(file.clone());
    core.inner.state.lock().unwrap().link = LinkStatus::Connected {
        mode: kaleidoscope_contract::ServerMode::Remote,
        server_url: file.server_url,
        device_name: file.device_name,
    };
    core.handle(CoreRequest::LinkUnlink {}).unwrap();
    assert!(matches!(snapshot(&core).link, LinkStatus::Unlinked {}));
    assert!(!data_dir.join("link.json").exists());
    assert_eq!(snapshot(&core).shared, before);
}

#[test]
fn conversation_commands_resolve_the_window_and_advertise_agent_four() {
    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let core = seeded_core(temp.path(), &host);
    for request in [
        serde_json::json!({"op":"conversation.get","window_id":"w"}),
        serde_json::json!({"op":"conversation.history","window_id":"w","before":"c"}),
        serde_json::json!({"op":"conversation.create","window_id":"w","model":"m"}),
        serde_json::json!({"op":"conversation.send","window_id":"w","request_id":"r","text":"안녕","attachments":[]}),
        serde_json::json!({"op":"conversation.attachment","window_id":"w","item_id":"i","attachment_id":"a"}),
        serde_json::json!({"op":"conversation.attachment_open","window_id":"w","item_id":"i","attachment_id":"a"}),
    ] {
        let request = serde_json::from_value(request).unwrap();
        expect_error(core.handle(request), ErrorCode::NotFound);
    }
    assert_eq!(snapshot(&core).supported.modules.get("agent"), Some(&5));
}

#[test]
fn layout_report_sends_sanitized_initial_state_and_debounces_changes() {
    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let client = registry_client();
    let core = open_core_with_client(
        &temp.path().join("data"),
        vec![test_definition(MD_EDITOR)],
        &host,
        Arc::clone(&client),
    );
    mark_connected(&core);
    let (workspace_id, desktop_id) = active_ids(&core);
    let window_id = open_window(&core, &desktop_id, "test-md-editor");
    let root = temp.path().join("private-folder");
    fs::create_dir_all(&root).unwrap();
    host.choose(Some(root.clone()));
    pick_folder(&core, &window_id);

    assert!(crate::registry_events::apply_event(
        &Arc::clone(&core.inner),
        0,
        DeviceEvent::AppsSnapshot {
            apps: vec![],
            deleted: vec![]
        },
    ));
    wait_until(|| client.layouts.lock().unwrap().len() == 1);
    let first = client.layouts.lock().unwrap()[0].clone();
    assert_eq!(first.workspaces[0].id, workspace_id);
    assert!(first.windows.iter().any(|window| window.id == window_id));
    assert_eq!(first.folders[0].window_id, window_id);
    assert_eq!(first.folders[0].root_name, "private-folder");
    assert!(!serde_json::to_string(&first)
        .unwrap()
        .contains(&root.to_string_lossy().to_string()));

    for x in [42, 64] {
        core.handle(CoreRequest::WindowSetRect {
            window_id: window_id.clone(),
            rect: Rect {
                x,
                y: 20,
                width: 300,
                height: 250,
            },
        })
        .unwrap();
    }
    wait_until(|| client.layouts.lock().unwrap().len() == 2);
    thread::sleep(Duration::from_millis(1200));
    assert_eq!(client.layouts.lock().unwrap().len(), 2);
    assert_eq!(client.layouts.lock().unwrap()[1].windows[0].rect.x, 64);

    let event = {
        let state = core.inner.state.lock().unwrap();
        core.inner.state_event_locked(&state)
    };
    core.inner.emit_state(&event);
    thread::sleep(Duration::from_millis(1200));
    assert_eq!(client.layouts.lock().unwrap().len(), 2);
    core.handle(CoreRequest::LinkUnlink {}).unwrap();
}

mod conversation_http_tests;
mod data_tests;
mod oauth_tests;
mod web_tests;

#[test]
fn storage_request_errors_report_the_failure_stage() {
    use crate::registry_client::{FailureStage, RegistryError};
    let dir = tempfile::tempdir().unwrap();
    let host = Arc::new(FakeHost::default());
    let core = open_core(dir.path(), vec![], &host);
    let file = connected_link_file();
    for (stage, id) in [
        (FailureStage::Send, "STORAGE_SERVER_REQUEST_SEND_FAILED"),
        (FailureStage::Status, "STORAGE_SERVER_REQUEST_STATUS_FAILED"),
        (FailureStage::Read, "STORAGE_SERVER_REQUEST_READ_FAILED"),
    ] {
        let error = crate::app_storage::map_error(
            &core.inner,
            &file,
            RegistryError::failure(stage, "원인"),
        );
        assert_eq!(error.id.as_deref(), Some(id));
        assert_eq!(error.code, ErrorCode::Server);
        assert_eq!(error.details, ["원인"]);
    }
}
