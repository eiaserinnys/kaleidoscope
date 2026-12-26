// 기존 코어의 상태와 명령 진입점이 한 파일에 모여 있어 500줄을 넘는다.
mod app_commands;
mod app_comments;
mod comment_capture;
mod app_storage;
mod attachment;
pub mod builtin;
mod client_services;
mod connections;
mod conversation;
mod conversation_context;
mod conversation_http;
mod conversation_reconcile;
mod installation_consent;
mod store_server_consent;
mod conversation_send;
mod conversation_stream;
mod data_runtime;
mod data_sources;
mod files;
mod files_write;
mod http_client;
#[cfg(test)]
mod http_client_tests;
mod layout_apply;
mod layout_reporter;
mod layout_sync;
mod link;
mod logins;
mod media;
mod oauth;
mod os_process;
mod process_host;
mod realtime_host;
mod profiler;
mod registry_client;
mod registry_events;
mod share;
mod shell_import;
mod shell_preferences;
mod source_streams;
mod sse;
mod state_commands;
mod state_commit;
mod state_events;
mod startup_readiness;
// 원천과 설치 동작은 다음 PR에서 연결한다.
#[allow(dead_code)]
mod store;
mod store_update;
mod storage;
mod sync_state;
pub mod tls;
mod update_changes;
mod wallpaper;
pub use update_changes::update_changes;
mod web;
mod window_control;

#[cfg(test)]
mod logins_tests;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod update_tests;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};

use kaleidoscope_contract::{
    errors, CoreError, CoreEvent, CoreReply, CoreRequest, DeviceState, Grant, HostFeatures,
    LinkStatus, PcRootKind, Rect, SharedState, ShellSnapshot, UpdateStatus, WebHistoryAction,
    WebPage,
};
use registry_client::{HttpRegistryClient, RegistryClient};

pub use kaleidoscope_contract;
mod client_blobs;
mod client_files;
mod client_http;

/// 쉘 PNG에서 창이 보이는 자리를 잘라 같이 보기 첨부용 PNG로 만든다.
pub fn crop_share_capture_png(bytes: &[u8], bounds: Rect, scale_factor: f64) -> Option<Vec<u8>> {
    share::prepare_png(bytes, Some((bounds, scale_factor))).map(|(png, _)| png)
}

/// 저장 대화상자나 호스트가 고른 저장 위치. `location`은 사용자가 대화상자로 고르지 않고
/// 호스트가 스스로 고른 경우에만 화면에 보일 이름을 담는다(예: iOS 파일 앱 경로).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveFileTarget {
    pub path: PathBuf,
    pub location: Option<String>,
}

pub trait Host: Send + Sync + 'static {
    /// 폴더 고르기 창을 띄우고 고른 폴더의 절대 경로를 돌려준다. 취소하면 None이다.
    fn pick_folder(&self) -> Option<PathBuf>;
    /// 파일 고르기 창을 띄울 수 있는 호스트인가. pick_files가 None을 돌려줄 때 취소와
    /// 미지원을 가르는 데 쓴다.
    fn supports_pick_files(&self) -> bool {
        false
    }
    fn pick_files(
        &self,
        _accept: &[kaleidoscope_contract::data::FileAccept],
        _multiple: bool,
    ) -> Option<Vec<PathBuf>> {
        None
    }
    fn pick_save_file(&self, _suggested_name: &str, _mime: &str) -> Option<SaveFileTarget> {
        None
    }
    fn pc_roots(&self) -> Vec<PcRoot> {
        Vec::new()
    }
    /// 기본 브라우저에서 주소를 연다.
    fn open_url(&self, url: &str) -> io::Result<()> {
        opener::open_browser(url).map_err(|error| io::Error::other(error.to_string()))
    }
    /// OAuth 인가 주소를 연다. 콜백 리스너가 이 프로세스에 있으니 앱이 앞에 남는 방식으로 열 수 있으면 그렇게 연다.
    fn open_auth_url(&self, url: &str) -> io::Result<()> {
        self.open_url(url)
    }
    fn web(&self) -> Option<&dyn WebHost> {
        None
    }
    fn updater(&self) -> Option<&dyn UpdateHost> {
        None
    }
    /// 고른 화면 테마를 네이티브 창에 적용한다. 창 안의 웹 내용은 `prefers-color-scheme`로 따른다.
    /// 창이 없는 호스트(개발용 다리, 시험)는 아무 일도 하지 않는다.
    fn apply_theme(&self, _theme: kaleidoscope_contract::ThemePreference) {}
    /// 이 호스트가 화면에 할 수 있는 일. 플랫폼 이름 대신 기능으로 알린다.
    /// 웹 보기는 [`Host::web`]이 있을 때만 참이고, 내 PC 파일은 뿌리가 있을 때만 참이다.
    fn features(&self) -> HostFeatures {
        HostFeatures {
            pick_folder: true,
            pc_files: !self.pc_roots().is_empty(),
            web_view: self.web().is_some(),
        }
    }
}

/// 절대 경로는 코어 내부에서만 쓴다.
#[derive(Debug, Clone)]
pub struct PcRoot {
    pub id: String,
    pub kind: PcRootKind,
    pub name: String,
    pub path: PathBuf,
}

/// 준비된 설치본을 검증하고 설치한다.
pub trait UpdateHost: Send + Sync + 'static {
    fn install(&self) -> Result<(), String>;
}

/// 플랫폼 웹뷰의 수명과 조작. 페이지 변화는 Core::web_update로 알린다.
pub trait WebHost: Send + Sync + 'static {
    fn control(
        &self,
        window_id: &str,
        _operation: &kaleidoscope_contract::WindowControlOperation,
    ) -> Result<kaleidoscope_contract::WindowControlResult, CoreError> {
        Err(errors::WEB_CONTROL_PLATFORM_UNSUPPORTED(window_id))
    }
    fn attach(&self, window_id: &str, url: &str) -> Result<WebPage, CoreError>;
    fn place(&self, window_id: &str, bounds: Option<Rect>) -> Result<(), CoreError>;
    fn navigate(&self, window_id: &str, url: &str) -> Result<(), CoreError>;
    fn history(&self, window_id: &str, action: WebHistoryAction) -> Result<(), CoreError>;
    fn capture(&self, window_id: &str) -> Result<Option<Vec<u8>>, CoreError>;
    /// 쉘 메인 웹뷰의 PNG와 CSS px당 픽셀 배율. 개발용 호스트는 캡처를 생략할 수 있다.
    fn capture_shell(&self) -> Result<Option<(Vec<u8>, f64)>, CoreError> {
        Ok(None)
    }
    /// 화면의 현재 구성을 고정해 격리 캡처 중 외부에 변화가 보이지 않게 한다.
    fn freeze(&self) -> Result<bool, CoreError> {
        Ok(false)
    }
    /// `freeze`로 고정한 화면을 원상 복구한다.
    fn unfreeze(&self) -> Result<(), CoreError> {
        Ok(())
    }
    fn detach(&self, window_id: &str) -> Result<(), CoreError>;
}

pub(crate) trait AttachmentOpener: Send + Sync + 'static {
    fn open(&self, path: &Path) -> io::Result<()>;
    fn reveal(&self, path: &Path) -> io::Result<()>;
}

pub(crate) struct SystemAttachmentOpener;

impl AttachmentOpener for SystemAttachmentOpener {
    fn open(&self, path: &Path) -> io::Result<()> {
        opener::open(path).map_err(|error| io::Error::other(error.to_string()))
    }

    fn reveal(&self, path: &Path) -> io::Result<()> {
        opener::reveal(path).map_err(|error| io::Error::other(error.to_string()))
    }
}

#[derive(Debug, Clone)]
pub struct EmbeddedServerInfo {
    pub server_url: String,
    pub device_id: String,
    pub token: String,
}

pub struct CoreConfig {
    pub media_origin: Option<String>,
    pub cache_dir: Option<PathBuf>,
    pub embedded_server: Option<EmbeddedServerInfo>,
    pub data_dir: PathBuf,
    pub seed_definitions: Vec<String>,
    pub server_url: String,
    pub device_name: String,
}

#[derive(Clone, PartialEq)]
pub(crate) struct CoreState {
    pub(crate) store_latest: BTreeMap<String, BTreeMap<String, kaleidoscope_contract::store::StoreLatest>>,
    pub(crate) app_badges: BTreeMap<String, u32>,
    pub(crate) last_transfer: Option<kaleidoscope_contract::transfer::TransferResult>,
    pub(crate) transfer_error: Option<String>,
    pub(crate) embedded_available: bool,
    /// 이 호스트가 화면에 할 수 있는 일. 코어를 열 때 호스트에 묻는다.
    pub(crate) host_features: HostFeatures,
    pub(crate) shared: SharedState,
    pub(crate) device: DeviceState,
    pub(crate) link: LinkStatus,
    pub(crate) update: UpdateStatus,
    /// 기기 전역 화면 테마. 서버별 보관 상태 밖(`theme.json`)에 둔다.
    pub(crate) theme: kaleidoscope_contract::ThemePreference,
    pub(crate) sync: sync_state::SyncState,
    pub(crate) share: share::ShareState,
}

pub(crate) struct Inner {
    pub(crate) store_latest: store_latest::Runtime,
    pub(crate) app_badges: Mutex<app_badges::Runtime>,
    pub(crate) embedded_server: Option<EmbeddedServerInfo>,
    pub(crate) data_dir: PathBuf,
    pub(crate) state: Mutex<CoreState>,
    pub(crate) flusher: storage::StorageFlusher,
    pub(crate) profiler: profiler::Profiler,
    pub(crate) host: Arc<dyn Host>,
    pub(crate) pc_roots: Mutex<Vec<PcRoot>>,
    pub(crate) listeners: Mutex<Vec<state_events::Listener>>,
    state_events: state_events::StateEvents,
    pub(crate) server_url: String,
    pub(crate) device_name: String,
    pub(crate) registry: Arc<dyn RegistryClient>,
    pub(crate) attachment_opener: Arc<dyn AttachmentOpener>,
    pub(crate) link_file: Mutex<Option<storage::LinkFile>>,
    pub(crate) link_connecting: AtomicBool,
    pub(crate) shutting_down: AtomicBool,
    pub(crate) generation: AtomicU64,
    pub(crate) layout_connection_epoch: AtomicU64,
    pub(crate) connections_snapshot_epoch: AtomicU64,
    pub(crate) layout_reported_epoch: Mutex<Option<u64>>,
    pub(crate) layout_synced_epoch: Mutex<Option<u64>>,
    pub(crate) conversation_snapshot_epoch: AtomicU64,
    pub(crate) conversation_workspace_sync_waiting: AtomicBool,
    pub(crate) conversation_reconcile: conversation_reconcile::Runtime,
    pub(crate) layout_signal: LayoutSignal,
    pub(crate) data_runtimes: data_runtime::DataRuntimes,
    pub(crate) processes: process_host::Processes,
    pub(crate) installation_consents: installation_consent::Consents,
    pub(crate) store_server_consents: store_server_consent::Consents,
    #[cfg(test)]
    pub(crate) store_transport: Mutex<Option<Arc<dyn store::fetch::Transport>>>,
    pub(crate) realtime: realtime_host::RealtimeConnections,
    pub(crate) client_services: client_services::ClientServices,
    pub(crate) conversation_streams: conversation_stream::Streams,
    pub(crate) source_streams: source_streams::Streams,
    pub(crate) conversation_sends: Mutex<HashSet<String>>,
    pub(crate) isolated_captures: Mutex<HashMap<String, share::IsolatedCapture>>,
    pub(crate) window_control: window_control::WindowControlRuntime,
    pub(crate) connections: Mutex<Vec<kaleidoscope_contract::registry::ConnectionInfo>>,
    pub(crate) login_store: Arc<logins::Logins>,
    pub(crate) login_in_progress: Mutex<HashSet<String>>,
    pub(crate) media_cache: media::MediaCache,
    pub(crate) media_streams: media::stream::Streams,
    pub(crate) client_files: client_files::ClientFiles,
    pub(crate) web_attached: Mutex<std::collections::HashSet<String>>,
    pub(crate) web_follow: Mutex<HashMap<String, std::time::Instant>>,
}

pub(crate) struct LayoutSignal {
    sequence: Mutex<u64>,
    changed: Condvar,
}

impl LayoutSignal {
    pub(crate) fn notify(&self) {
        let mut sequence = self.sequence.lock().unwrap();
        *sequence = sequence.wrapping_add(1);
        self.changed.notify_all();
    }

    pub(crate) fn sequence(&self) -> u64 {
        *self.sequence.lock().unwrap()
    }

    pub(crate) fn wait_after(&self, sequence: u64, duration: std::time::Duration) -> u64 {
        let current = self.sequence.lock().unwrap();
        if *current != sequence {
            return *current;
        }
        let (current, _) = self
            .changed
            .wait_timeout_while(current, duration, |current| *current == sequence)
            .unwrap();
        *current
    }

    pub(crate) fn wait_after_change(&self, sequence: u64) -> u64 {
        let current = self.sequence.lock().unwrap();
        *self
            .changed
            .wait_while(current, |current| *current == sequence)
            .unwrap()
    }
}

pub struct Core {
    inner: Arc<Inner>,
    owner: bool,
}

impl Drop for Core {
    fn drop(&mut self) {
        if self.owner {
            {
                let _state = self.inner.state.lock().unwrap();
                self.inner.shutting_down.store(true, Ordering::SeqCst);
                self.inner.generation.fetch_add(1, Ordering::SeqCst);
            }

            self.inner.layout_signal.notify();
            self.inner.media_streams.stop();
            process_host::shutdown(&self.inner);
            installation_consent::shutdown(&self.inner);
            store_server_consent::shutdown(&self.inner);
            realtime_host::shutdown_sessions(&self.inner);
            if let Err(err) = self.flush_storage() {
                eprintln!("상태를 저장할 수 없습니다: {}", err.message);
            }
            if self.inner.flusher.stop() {
                if let Err(err) = data_runtime::save_request_cache(&self.inner) {
                    eprintln!("요청 캐시를 저장할 수 없습니다: {}", err.message);
                }
            }
        }
    }
}

impl Core {
    #[cfg(feature = "e2e")]
    pub fn media_stream_observations(&self) -> Vec<(u16, u64, String)> {
        self.inner.media_streams.observations()
    }
    /// 쉘의 최소화 상태를 데이터 원천 실행에 반영한다.
    pub fn set_shell_visible(&self, visible: bool) {
        data_runtime::set_shell_visible(&self.inner, visible);
        realtime_host::state_changed(&self.inner);
    }

    /// 이 기기에서 고른 화면 테마. 호스트가 첫 창을 만들 때 읽는다.
    pub fn theme(&self) -> kaleidoscope_contract::ThemePreference {
        self.inner.state.lock().unwrap().theme
    }

    fn set_theme(&self, theme: kaleidoscope_contract::ThemePreference) -> Result<CoreReply, CoreError> {
        theme::save(&self.inner.data_dir, theme)?;
        self.apply_state_change(|state| {
            state.theme = theme;
            Ok(CoreReply::ThemeSet {})
        })?;
        self.inner.host.apply_theme(theme);
        Ok(CoreReply::ThemeSet {})
    }

    pub fn shell_visible(&self) -> bool {
        self.inner
            .data_runtimes
            .shell_visible
            .load(std::sync::atomic::Ordering::SeqCst)
    }
    pub fn open(config: CoreConfig, host: Arc<dyn Host>) -> Result<Core, CoreError> {
        tls::install_crypto_provider();
        let registry = Arc::new(HttpRegistryClient::new());
        Self::open_with_client(config, host, registry)
    }

    fn open_with_client(
        config: CoreConfig,
        host: Arc<dyn Host>,
        registry: Arc<dyn RegistryClient>,
    ) -> Result<Core, CoreError> {
        Self::open_with_client_and_opener(config, host, registry, Arc::new(SystemAttachmentOpener))
    }

    fn open_with_client_and_opener(
        config: CoreConfig,
        host: Arc<dyn Host>,
        registry: Arc<dyn RegistryClient>,
        attachment_opener: Arc<dyn AttachmentOpener>,
    ) -> Result<Core, CoreError> {
        let started = std::time::Instant::now();
        fs::create_dir_all(&config.data_dir).map_err(|error| {
            let mapped = if error.kind() == io::ErrorKind::NotFound {
                errors::DESK_DATA_DIRECTORY_CREATE_NOT_FOUND(config.data_dir.display())
            } else {
                errors::DESK_DATA_DIRECTORY_CREATE_FAILED(config.data_dir.display())
            };
            mapped.and_details(vec![error.to_string()])
        })?;
        match fs::remove_dir_all(config.data_dir.join("local-agent")) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                let error =
                    errors::DESK_LEGACY_AGENT_DATA_DIRECTORY_REMOVE_FAILED(error.to_string());
                eprintln!(
                    "{}: {}",
                    error
                        .id
                        .as_deref()
                        .unwrap_or("DESK_LEGACY_AGENT_DATA_DIRECTORY_REMOVE_FAILED"),
                    error.message
                );
            }
        }

        let link_file = server_switch::startup_link(&config)?;
        let link = link_file.as_ref().map_or(LinkStatus::Unlinked {}, |file| {
            if file.revoked {
                LinkStatus::Revoked {
                    server_url: file.server_url.clone(),
                }
            } else {
                LinkStatus::Offline {
                    mode: file.mode,
                    server_url: file.server_url.clone(),
                    device_name: file.device_name.clone(),
                    reason: None,
                }
            }
        });
        let mut state = CoreState {
            store_latest: BTreeMap::new(),
            app_badges: BTreeMap::new(),
            last_transfer: None,
            transfer_error: None,
            embedded_available: config.embedded_server.is_some(),
            host_features: host.features(),
            shared: storage::load_shared(&config.data_dir)?,
            device: storage::load_device(&config.data_dir)?,
            sync: sync_state::load(&config.data_dir, link_file.as_ref())?,
            link,
            share: share::ShareState::default(),
            update: UpdateStatus::Unavailable {},
            theme: theme::load(&config.data_dir)?,
        };
        // 이전 실행의 서버 지원 여부는 현재 연결의 스냅샷으로 다시 확인한다.
        state.shared.app_comments = None;
        layout_apply::reconcile(&mut state);
        let before_builtin = state.shared.clone();
        app_commands::ensure_builtin(&mut state);
        if let Some(file) = &link_file {
            let before_sync = state.sync.clone();
            state.sync.mark_changes(&before_builtin, &state.shared);
            if state.sync != before_sync {
                state.sync.device_id = Some(file.device_id.clone());
                sync_state::save(&config.data_dir, &state.sync)?;
            }
        }
        let login_store = Arc::new(logins::Logins::open(&config.data_dir)?);

        if state.shared.workspaces.is_empty() {
            let now = state_commands::timestamp();
            let workspace = state_commands::new_workspace("작업 1".into(), now.clone());
            let desktop =
                state_commands::new_desktop(workspace.id.clone(), "데스크톱 1".into(), 0, now);
            state.device.active_workspace_id = Some(workspace.id.clone());
            state
                .device
                .active_desktop_ids
                .insert(workspace.id.clone(), desktop.id.clone());
            state.shared.workspaces.push(workspace);
            state.shared.desktops.push(desktop);
        }
        let process_windows = state
            .shared
            .windows
            .iter()
            .map(|window| (window.app_id.clone(), window.id.clone()))
            .collect::<HashSet<_>>();

        let data_runtimes = data_runtime::DataRuntimes::default();
        data_runtime::load_request_cache(
            &data_runtimes,
            &config.data_dir,
            link_file.as_ref().map(|file| file.server_url.as_str()),
        );
        let inner = Arc::new(Inner {
            store_latest: store_latest::Runtime::default(),
            app_badges: Mutex::new(app_badges::Runtime::default()),
            media_streams: media::stream::Streams::new(config.media_origin),
            embedded_server: config.embedded_server,
            data_dir: config.data_dir,
            state: Mutex::new(state),
            flusher: storage::StorageFlusher::default(),
            profiler: profiler::Profiler::default(),
            host,
            pc_roots: Mutex::new(Vec::new()),
            listeners: Mutex::new(Vec::new()),
            state_events: state_events::StateEvents::default(),
            server_url: config.server_url,
            device_name: config.device_name,
            registry,
            attachment_opener,
            link_file: Mutex::new(link_file.clone()),
            link_connecting: AtomicBool::new(false),
            shutting_down: AtomicBool::new(false),
            generation: AtomicU64::new(0),
            layout_connection_epoch: AtomicU64::new(0),
            connections_snapshot_epoch: AtomicU64::new(0),
            layout_reported_epoch: Mutex::new(None),
            layout_synced_epoch: Mutex::new(None),
            conversation_snapshot_epoch: AtomicU64::new(0),
            conversation_workspace_sync_waiting: AtomicBool::new(false),
            conversation_reconcile: conversation_reconcile::Runtime::default(),
            web_attached: Mutex::new(std::collections::HashSet::new()),
            web_follow: Mutex::new(HashMap::new()),
            client_files: client_files::ClientFiles::default(),
            layout_signal: LayoutSignal {
                sequence: Mutex::new(0),
                changed: Condvar::new(),
            },
            data_runtimes,
            processes: process_host::Processes::with_windows(process_windows),
            installation_consents: installation_consent::Consents::default(),
            store_server_consents: store_server_consent::Consents::default(),
            #[cfg(test)]
            store_transport: Mutex::new(None),
            realtime: realtime_host::RealtimeConnections::default(),
            client_services: client_services::ClientServices::default(),
            conversation_streams: conversation_stream::Streams::default(),
            source_streams: source_streams::Streams::default(),
            conversation_sends: Mutex::new(HashSet::new()),
            isolated_captures: Mutex::new(HashMap::new()),
            window_control: window_control::WindowControlRuntime::default(),
            connections: Mutex::new(Vec::new()),
            login_store,
            login_in_progress: Mutex::new(HashSet::new()),
            media_cache: media::MediaCache::new(config.cache_dir),
        });
        process_host::initialize_window_storage_archive(&inner);
        storage::start_flusher(&inner);
        {
            let state = inner.state.lock().unwrap();
            storage::save_state(&inner.data_dir, &state.shared, &state.device)?;
            inner.flusher.versions_saved(&state.shared.app_versions);
        }

        inner.profiler.span(
            "command",
            "코어 시작",
            "",
            "",
            started.elapsed().as_secs_f64() * 1000.0,
            0,
            0,
            "초기 앱과 창 준비",
        );
        let core = Core { inner, owner: true };
        app_badges::refresh(&core.inner);
        data_runtime::start_timer(Arc::downgrade(&core.inner));
        if core
            .inner
            .state
            .lock()
            .unwrap()
            .shared
            .apps
            .iter()
            .all(|app| kaleidoscope_contract::builtin::is_builtin(&app.id))
        {
            for definition_json in config.seed_definitions {
                let definition =
                    kaleidoscope_contract::validate::parse_app_definition(&definition_json)?;
                if kaleidoscope_contract::builtin::is_builtin(&definition.id) {
                    continue;
                }
                core.handle(CoreRequest::AppImport { definition_json })?;
            }
        }
        if let Some(file) = link_file.filter(|file| !file.revoked) {
            link::start_stream(Arc::clone(&core.inner), 0, file);
        }

        Ok(core)
    }

    pub fn handle(&self, request: CoreRequest) -> Result<CoreReply, CoreError> {
        let started = std::time::Instant::now();
        let meta = request.meta();
        let (app_id, app_name) = meta
            .window_id
            .as_ref()
            .and_then(|id| {
                let state = self.inner.state.lock().unwrap();
                let window = state.shared.windows.iter().find(|w| &w.id == id)?;
                let app = state.shared.apps.iter().find(|a| a.id == window.app_id)?;
                Some((app.id.clone(), app.name.clone()))
            })
            .unwrap_or_default();
        let result = self.handle_inner(request);
        if meta.op != "profiler.report" {
            self.inner.profiler.span(
                "command",
                &meta.op,
                &app_id,
                &app_name,
                started.elapsed().as_secs_f64() * 1000.0,
                0,
                0,
                "",
            );
        }
        result
    }

    /// 사용자가 고른 파일을 원시 바이트로 읽는다.
    pub fn client_read_file(&self, window_id: &str, handle: &str) -> Result<Vec<u8>, CoreError> {
        client_files::read(&self.inner, window_id, handle)
    }

    /// 클라이언트의 공개 바이트와 기기 보관 바이트를 이진 경로로 운반한다.
    pub fn client_binary(
        &self,
        operation: &str,
        window: &str,
        handle: &str,
        body: &[u8],
    ) -> Result<Vec<u8>, CoreError> {
        match operation {
            "connection.realtime.read" | "connection.realtime.send" => {
                realtime_host::dispatch::binary(&self.inner, operation, window, handle, body)
            }
            "client.blob_put" => {
                client_blobs::put(&self.inner, window, handle, None, Some(body))?;
                Ok(Vec::new())
            }
            "client.http_read" => {
                #[derive(serde::Deserialize)]
                struct Request {
                    permission: String,
                    path: String,
                    query: std::collections::BTreeMap<String, serde_json::Value>,
                }
                let request: Request = serde_json::from_slice(body)
                    .map_err(|_| errors::DESK_CLIENT_BINARY_REQUEST_INVALID())?;
                let (bytes, mime) = client_http::read(
                    &self.inner,
                    window,
                    &request.permission,
                    &request.path,
                    request.query,
                )?;
                let mut result = Vec::with_capacity(4 + mime.len() + bytes.len());
                result.extend_from_slice(&(mime.len() as u32).to_be_bytes());
                result.extend_from_slice(mime.as_bytes());
                result.extend_from_slice(&bytes);
                Ok(result)
            }
            "client.http_request" => {
                #[derive(serde::Deserialize)]
                struct Request {
                    permission: String,
                    method: kaleidoscope_contract::data::HttpMethod,
                    path: String,
                    query: std::collections::BTreeMap<String, serde_json::Value>,
                    headers: std::collections::BTreeMap<String, String>,
                }
                let size = body.get(..4).and_then(|head| <[u8; 4]>::try_from(head).ok()).map(u32::from_be_bytes)
                    .ok_or_else(errors::DESK_CLIENT_HTTP_REQUEST_HEADER_MISSING)? as usize;
                let metadata = body.get(4..4 + size).ok_or_else(errors::DESK_CLIENT_HTTP_REQUEST_META_TRUNCATED)?;
                let request: Request = serde_json::from_slice(metadata).map_err(|_| errors::DESK_CLIENT_HTTP_REQUEST_META_INVALID())?;
                let content = &body[4 + size..];
                let response = client_http::request(&self.inner, window, &request.permission, request.method, &request.path, request.query, request.headers,
                    if content.is_empty() { None } else { Some(content) })?;
                Ok(client_http::encode_response(response))
            }
            "process.write" => {
                let size = body
                    .get(..4)
                    .and_then(|head| <[u8; 4]>::try_from(head).ok())
                    .map(u32::from_be_bytes)
                    .ok_or_else(errors::PROCESS_WRITE_HEADER_MISSING)?
                    as usize;
                let checkpoint = body
                    .get(4..4 + size)
                    .ok_or_else(errors::PROCESS_WRITE_CHECKPOINT_TRUNCATED)?;
                let checkpoint = serde_json::from_slice(checkpoint)
                    .map_err(|_| errors::PROCESS_WRITE_CHECKPOINT_JSON_INVALID())?;
                let bytes = body[4 + size..].to_vec();
                process_host::handle(
                    &self.inner,
                    CoreRequest::ProcessWrite {
                        window_id: window.into(),
                        handle: handle.into(),
                        bytes,
                        checkpoint,
                    },
                )?;
                Ok(Vec::new())
            }
            _ => Err(errors::DESK_CLIENT_BINARY_OPERATION_UNKNOWN(operation)),
        }
    }

    /// 사용자가 고른 출력의 지정 위치에 원시 바이트를 쓴다.
    pub fn client_write_export(
        &self,
        window_id: &str,
        sink_id: &str,
        offset: u64,
        bytes: &[u8],
    ) -> Result<(), CoreError> {
        client_files::write(&self.inner, window_id, sink_id, offset, bytes)
    }

    fn handle_inner(&self, request: CoreRequest) -> Result<CoreReply, CoreError> {
        match request {
            request @ (CoreRequest::RealtimeSession { .. }
            | CoreRequest::RealtimeOpen { .. }
            | CoreRequest::RealtimeRead { .. }
            | CoreRequest::RealtimeAck { .. }
            | CoreRequest::RealtimeSend { .. }
            | CoreRequest::RealtimeClose { .. }
            | CoreRequest::RealtimeRelease { .. }) => {
                realtime_host::dispatch::handle(&self.inner, request)
            }
            request @ (CoreRequest::WindowControlRespond { .. }
            | CoreRequest::WindowControlCapture { .. }
            | CoreRequest::WebControl { .. }) => window_control::handle(&self.inner, request),
            CoreRequest::StoreRespondServerPermission { window_id, request_id, server, allow } => store_server_consent::respond(&self.inner, &window_id, &request_id, &server, allow),
            CoreRequest::AppRespondInstallPermission { owner, request_id, digest, allow } => installation_consent::respond(&self.inner, &owner, &request_id, &digest, allow),
            CoreRequest::ProfilerReport { inputs, frames } => {
                self.inner.profiler.report(inputs, frames);
                Ok(CoreReply::ProfilerReport {})
            }
            CoreRequest::StateGet {} => {
                let state = self.inner.state.lock().unwrap();
                Ok(CoreReply::StateGet {
                    snapshot: snapshot(&state),
                    sequence: self.inner.state_events.sequence(),
                })
            }
            CoreRequest::LinkStart { server_url } => link::start(&self.inner, server_url),
            CoreRequest::LinkUseLocal {} => server_switch::use_local(&self.inner),
            CoreRequest::LinkSyncLocalToRemote {} => server_switch::sync(&self.inner),
            CoreRequest::LinkCancel {} => link::cancel(&self.inner),
            CoreRequest::LinkUnlink {} => link::unlink(&self.inner),
            request @ (CoreRequest::CommentList { .. }
            | CoreRequest::CommentGet { .. }
            | CoreRequest::CommentCreate { .. }
            | CoreRequest::CommentReply { .. }
            | CoreRequest::CommentResolve { .. }
            | CoreRequest::CommentDelete { .. }
            | CoreRequest::CommentMarkSent { .. }
            | CoreRequest::CommentMarkRead { .. }
            | CoreRequest::CommentImage { .. }) => app_comments::handle(&self.inner, request),
            request @ (CoreRequest::ShellPreferencesSetDefault { .. }
            | CoreRequest::ShellPreferencesAnswer { .. }) => {
                shell_preferences::handle(&self.inner, request)
            }
            CoreRequest::ClientHttpRead {
                window_id,
                permission,
                path,
                query,
            } => {
                let (bytes, mime) =
                    client_http::read(&self.inner, &window_id, &permission, &path, query)?;
                Ok(CoreReply::ClientHttpRead { bytes, mime })
            }
            CoreRequest::ClientBlobPut {
                window_id,
                key,
                file_id,
                bytes,
            } => {
                client_blobs::put(
                    &self.inner,
                    &window_id,
                    &key,
                    file_id.as_deref(),
                    bytes.as_deref(),
                )?;
                Ok(CoreReply::ClientBlobPut {})
            }
            CoreRequest::ClientBlobOpen { window_id, key } => Ok(CoreReply::ClientBlobOpen {
                file: client_blobs::open(&self.inner, &window_id, &key)?,
            }),
            CoreRequest::ClientFileOpen { window_id, permission, path } => Ok(CoreReply::ClientFileOpen {
                file: client_files::open(&self.inner, &window_id, &permission, &path)?,
            }),
            CoreRequest::ClientBlobRemove { window_id, key } => {
                client_blobs::remove(&self.inner, &window_id, &key)?;
                Ok(CoreReply::ClientBlobRemove {})
            }
            CoreRequest::ClientBlobList { window_id, prefix } => Ok(CoreReply::ClientBlobList {
                keys: client_blobs::list(&self.inner, &window_id, &prefix)?,
            }),
            request @ (CoreRequest::ConversationApplyStatus { .. }
            | CoreRequest::ConversationApplyRetry { .. }) => {
                conversation_reconcile::handle(&self.inner, request)
            }
            CoreRequest::AppImport { definition_json } => {
                link::import_app(&self.inner, definition_json)
            }
            CoreRequest::AppIcon { app_id, app_version } => Ok(CoreReply::AppIcon {
                media: media::app_icon(&self.inner, &app_id, app_version)?,
            }),
            CoreRequest::DesktopWallpaperUpload {
                desktop_id,
                format,
                data_base64,
            } => {
                let wallpaper = wallpaper::upload(&self.inner, &desktop_id, format, data_base64)?;
                self.apply_state_change(|state| state_commands::store_wallpaper(state, wallpaper))
            }
            CoreRequest::DesktopWallpaperMedia { desktop_id } => {
                Ok(CoreReply::DesktopWallpaperMedia {
                    media: media::wallpaper(&self.inner, &desktop_id)?,
                })
            }
            request @ (CoreRequest::ConversationGet { .. }
            | CoreRequest::ConversationHistory { .. }
            | CoreRequest::ConversationCreate { .. }
            | CoreRequest::ConversationSwitch { .. }
            | CoreRequest::ConversationSend { .. }
            | CoreRequest::ConversationAttach { .. }
            | CoreRequest::ConversationDetach { .. }
            | CoreRequest::ConversationAttachment { .. }
            | CoreRequest::ConversationAttachmentOpen { .. }) => {
                conversation::handle(&self.inner, request)
            }
            request @ (CoreRequest::StorageGet { .. }
            | CoreRequest::StorageList { .. }
            | CoreRequest::StorageWrite { .. }
            | CoreRequest::StorageReset { .. }
            | CoreRequest::StorageMove { .. }) => app_storage::handle(&self.inner, request),
            request @ (CoreRequest::ProcessStart { .. }
            | CoreRequest::ProcessRespondPermission { .. }
            | CoreRequest::ProcessAttach { .. }
            | CoreRequest::ProcessRead { .. }
            | CoreRequest::ProcessAck { .. }
            | CoreRequest::ProcessWrite { .. }
            | CoreRequest::ProcessCloseInput { .. }
            | CoreRequest::ProcessStop { .. }
            | CoreRequest::ProcessFileUri { .. }) => process_host::handle(&self.inner, request),
            CoreRequest::FilesList {
                window_id,
                permission,
                dir,
            } => {
                let state = self.inner.state.lock().unwrap();
                files::list(&self.inner, &state, &window_id, &permission, &dir)
            }
            CoreRequest::FilesRead {
                window_id,
                permission,
                path,
            } => {
                let state = self.inner.state.lock().unwrap();
                files::read(&self.inner, &state, &window_id, &permission, &path)
            }
            request @ (CoreRequest::FilesWrite { .. }
            | CoreRequest::FilesMkdir { .. }
            | CoreRequest::FilesRename { .. }
            | CoreRequest::FilesMove { .. }
            | CoreRequest::FilesCopy { .. }
            | CoreRequest::FilesRemove { .. }
            | CoreRequest::FilesReveal { .. }
            | CoreRequest::FilesPath { .. }) => files_write::handle(&self.inner, request),
            CoreRequest::FilesPickFolder {
                window_id,
                permission,
            } => self.pick_folder(&window_id, &permission),
            CoreRequest::FilesPrepareDefaultFolder { window_id, permission } => {
                let result = files::default_folder::prepare(&self.inner, &window_id, &permission)?;
                Ok(CoreReply::FilesPrepareDefaultFolder { result })
            }
            CoreRequest::FilesAllowDefaultFolder { window_id, permission } => {
                let result = files::default_folder::allow(&self.inner, &window_id, &permission)?;
                Ok(CoreReply::FilesAllowDefaultFolder { result })
            }
            CoreRequest::FilesPick {
                window_id,
                accept,
                multiple,
            } => {
                let (cancelled, files) =
                    client_files::pick(&self.inner, &window_id, &accept, multiple)?;
                Ok(CoreReply::FilesPick { cancelled, files })
            }
            CoreRequest::FilesSavePrompt {
                window_id,
                suggested_name,
                mime,
            } => {
                let file_id =
                    client_files::save_prompt(&self.inner, &window_id, &suggested_name, &mime)?;
                Ok(CoreReply::FilesSavePrompt { file_id })
            }
            CoreRequest::ExportBegin {
                window_id,
                suggested_name,
                mime,
            } => {
                let sink_id = client_files::begin(&self.inner, &window_id, &suggested_name, &mime)?;
                Ok(CoreReply::ExportBegin {
                    cancelled: sink_id.is_none(),
                    sink_id,
                })
            }
            CoreRequest::ExportTruncate {
                window_id,
                sink_id,
                size,
            } => {
                client_files::truncate(&self.inner, &window_id, &sink_id, size)?;
                Ok(CoreReply::ExportTruncate {})
            }
            CoreRequest::ExportClose { window_id, sink_id } => {
                client_files::finish(&self.inner, &window_id, &sink_id, true)?;
                Ok(CoreReply::ExportClose {})
            }
            CoreRequest::ExportAbort { window_id, sink_id } => {
                client_files::finish(&self.inner, &window_id, &sink_id, false)?;
                Ok(CoreReply::ExportAbort {})
            }
            CoreRequest::ClientRelease { window_id } => {
                client_files::release(&self.inner, &window_id);
                Ok(CoreReply::ClientRelease {})
            }
            CoreRequest::ClientCommand {
                window_id,
                name,
                event,
            } => {
                let pointer = format!(
                    "/client/commands/{}",
                    kaleidoscope_contract::data::escape_pointer(&name)
                );
                data_runtime::act(
                    &self.inner,
                    &window_id,
                    &pointer,
                    event,
                    serde_json::Value::Null,
                    None,
                )?;
                Ok(CoreReply::ClientCommand {})
            }
            CoreRequest::FilesAllowPc {
                window_id,
                permission,
            } => self.allow_pc(&window_id, &permission),
            CoreRequest::FilesOpen {
                window_id,
                permission,
                path,
                app_id,
                rect,
            } => self.apply_state_change(|state| {
                files::open(
                    &self.inner,
                    state,
                    &window_id,
                    &permission,
                    &path,
                    &app_id,
                    rect,
                )
            }),
            request @ (CoreRequest::WebAttach { .. }
            | CoreRequest::WebPlace { .. }
            | CoreRequest::WebNavigate { .. }
            | CoreRequest::WebHistory { .. }
            | CoreRequest::WebCapture { .. }
            | CoreRequest::WebDetach { .. }) => web::handle(&self.inner, request),
            CoreRequest::ExternalOpen { window_id, url } => {
                let parsed =
                    url::Url::parse(&url).map_err(|_| errors::DESK_EXTERNAL_OPEN_URL_INVALID())?;
                if !matches!(parsed.scheme(), "http" | "https") {
                    return Err(errors::DESK_EXTERNAL_OPEN_SCHEME_UNSUPPORTED(
                        parsed.scheme(),
                    ));
                }
                if parsed.host_str().is_none() {
                    return Err(errors::DESK_EXTERNAL_OPEN_URL_INVALID());
                }
                if let Some(window_id) = window_id {
                    if !self
                        .inner
                        .state
                        .lock()
                        .unwrap()
                        .shared
                        .windows
                        .iter()
                        .any(|window| window.id == window_id)
                    {
                        return Err(errors::DESK_EXTERNAL_OPEN_WINDOW_NOT_FOUND()
                            .and_details(vec![format!("window_id: {}", &window_id)]));
                    }
                }
                self.inner.host.open_url(&url).map_err(|error| {
                    if error.kind() == io::ErrorKind::NotFound {
                        errors::DESK_EXTERNAL_OPEN_HANDLER_NOT_FOUND()
                    } else {
                        errors::DESK_EXTERNAL_OPEN_FAILED()
                    }
                })?;
                Ok(CoreReply::ExternalOpen {})
            }
            request @ (CoreRequest::HostInstructions { .. }
            | CoreRequest::ContextPrepare { .. }
            | CoreRequest::ContextCommit { .. }) => client_services::handle(&self.inner, request),
            CoreRequest::ShareSet { window_id, on } => share::set(&self.inner, &window_id, on),
            CoreRequest::ShareView { window_id, view } => {
                share::view(&self.inner, &window_id, view)
            }
            CoreRequest::ShareFreeze {} => Ok(share::freeze(&self.inner)),
            CoreRequest::ShareCapture { window_id } => share::capture(&self.inner, &window_id),
            CoreRequest::CommentCapture { window_id, bounds, surface_bounds, target_rect } => {
                comment_capture::capture(&self.inner, &window_id, bounds, surface_bounds, target_rect)
            }
            CoreRequest::ShareUnfreeze {} => Ok(share::unfreeze(&self.inner)),
            CoreRequest::UpdateRestart {} => self.restart_for_update(),
            CoreRequest::ThemeSet { theme } => self.set_theme(theme),
            CoreRequest::DataAttach { window_id, dormant } => {
                data_runtime::attach(&self.inner, &window_id, Some(dormant))
            }
            CoreRequest::DataDormant { window_id, dormant } => {
                data_runtime::dormant(&self.inner, &window_id, dormant)
            }
            CoreRequest::DataDetach { window_id } => data_runtime::detach(&self.inner, &window_id),
            CoreRequest::DataRead { window_id } => data_runtime::read(&self.inner, &window_id),
            CoreRequest::DataAct {
                window_id,
                pointer,
                event,
                item,
                modifiers,
            } => data_runtime::act(&self.inner, &window_id, &pointer, event, item, modifiers),
            CoreRequest::DataRefresh { window_id, sources } => {
                data_runtime::refresh(&self.inner, &window_id, &sources, false, true)?;
                Ok(CoreReply::DataRefresh {})
            }
            CoreRequest::DataMore { window_id, source } => {
                Ok(CoreReply::DataMore { started: data_runtime::more(&self.inner, &window_id, &source)? })
            }
            CoreRequest::DataMedia {
                window_id,
                media,
                max_px,
            } => Ok(CoreReply::DataMedia {
                media: media::get(&self.inner, &window_id, &media, max_px)?,
            }),
            CoreRequest::DataMediaOpen { window_id, media } => Ok(CoreReply::DataMediaOpen {
                playback: media::stream::open(&self.inner, &window_id, &media)?,
            }),
            CoreRequest::DataMediaClose { window_id, handle } => {
                media::stream::close(&self.inner, &window_id, &handle)?;
                Ok(CoreReply::DataMediaClose {})
            }
            CoreRequest::DataMediaStatus { window_id, handle } => Ok(CoreReply::DataMediaStatus {
                error: media::stream::status(&self.inner, &window_id, &handle)?,
            }),
            CoreRequest::DataMediaSave {
                window_id,
                source,
                suggested_name,
            } => {
                let saved = media::save(&self.inner, &window_id, &source, &suggested_name)?;
                Ok(CoreReply::DataMediaSave {
                    cancelled: saved.cancelled,
                    saved_to: saved.location,
                })
            }
            CoreRequest::ConnectionLogin {
                window_id,
                permission,
            } => connections::login(&self.inner, &window_id, &permission),
            // 작업 상태 명령도 이름으로 받는다. 여기에 나머지 갈래를 두지 않아서
            // 새 요청을 어느 처리기에도 보내지 않으면 컴파일이 멈춘다.
            request @ (CoreRequest::WorkspaceCreate { .. }
            | CoreRequest::WorkspaceRename { .. }
            | CoreRequest::WorkspaceDelete { .. }
            | CoreRequest::WorkspaceActivate { .. }
            | CoreRequest::DesktopCreate { .. }
            | CoreRequest::DesktopRename { .. }
            | CoreRequest::DesktopDelete { .. }
            | CoreRequest::DesktopActivate { .. }
            | CoreRequest::DesktopWallpaperReset { .. }
            | CoreRequest::DesktopShortcutAdd { .. }
            | CoreRequest::DesktopShortcutMove { .. }
            | CoreRequest::DesktopShortcutRemove { .. }
            | CoreRequest::WindowOpen { .. }
            | CoreRequest::WindowClose { .. }
            | CoreRequest::WindowSetState { .. }
            | CoreRequest::WindowPatchState { .. }
            | CoreRequest::WindowSetRect { .. }
            | CoreRequest::WindowRaise { .. }
            | CoreRequest::WindowMinimize { .. }
            | CoreRequest::WindowMaximize { .. }
            | CoreRequest::WindowRestore { .. }) => self.handle_state_change(request),
        }
    }

    pub fn subscribe(&self, listener: Box<dyn Fn(&CoreEvent) + Send + Sync>) {
        self.inner
            .listeners
            .lock()
            .unwrap()
            .push(state_events::without_repeated_versions(listener));
    }

    pub fn shutdown(&self) {
        {
            let _state = self.inner.state.lock().unwrap();
            self.inner.shutting_down.store(true, Ordering::SeqCst);
            self.inner.generation.fetch_add(1, Ordering::SeqCst);
        }

        self.inner.layout_signal.notify();
        self.inner.media_streams.stop();
        client_files::release_all(&self.inner);
        process_host::shutdown(&self.inner);
        installation_consent::shutdown(&self.inner);
        store_server_consent::shutdown(&self.inner);
        realtime_host::shutdown_sessions(&self.inner);
        if let Err(err) = self.flush_storage() {
            eprintln!("상태를 저장할 수 없습니다: {}", err.message);
        }
        if self.inner.flusher.stop() {
            if let Err(err) = data_runtime::save_request_cache(&self.inner) {
                eprintln!("요청 캐시를 저장할 수 없습니다: {}", err.message);
            }
        }
    }

    pub fn flush_storage(&self) -> Result<(), CoreError> {
        let state = self.inner.state.lock().unwrap();
        self.inner.save_state_locked(&state, false, false, false)
    }

    /// 앱 업데이터의 현재 상태가 바뀐 경우에만 화면에 알린다.
    pub fn set_update_status(&self, status: UpdateStatus) {
        let mut state = self.inner.state.lock().unwrap();
        if state.update == status {
            return;
        }
        state.update = status;
        let event = self.inner.state_event_locked(&state);
        drop(state);
        self.inner.emit_state(&event);
    }

    fn restart_for_update(&self) -> Result<CoreReply, CoreError> {
        self.flush_storage()?;
        let (current_version, version) = match self.inner.state.lock().unwrap().update.clone() {
            UpdateStatus::Unavailable {} => return Err(errors::DESK_UPDATE_STATUS_UNAVAILABLE()),
            UpdateStatus::Ready {
                current_version,
                version,
                ..
            } => (current_version, version),
            _ => return Err(errors::DESK_UPDATE_RESTART_NOT_READY()),
        };
        let updater = self
            .inner
            .host
            .updater()
            .ok_or_else(|| errors::DESK_UPDATE_INSTALLER_UNAVAILABLE())?;
        if let Err(reason) = updater.install() {
            self.set_update_status(UpdateStatus::Failed {
                current_version,
                version: Some(version),
                reason: reason.clone(),
            });
            return Err(errors::DESK_UPDATE_INSTALL_FAILED());
        }
        Ok(CoreReply::UpdateRestart {})
    }

    fn handle_state_change(&self, request: CoreRequest) -> Result<CoreReply, CoreError> {
        let debounced = matches!(
            request,
            CoreRequest::WindowSetState { .. }
                | CoreRequest::WindowPatchState { .. }
                | CoreRequest::WindowSetRect { .. }
                | CoreRequest::WindowRaise { .. }
                | CoreRequest::WindowMinimize { .. }
                | CoreRequest::WindowMaximize { .. }
                | CoreRequest::WindowRestore { .. }
        );
        let workspace_change = matches!(
            request,
            CoreRequest::WorkspaceRename { .. }
                | CoreRequest::WorkspaceDelete { .. }
                | CoreRequest::WorkspaceCreate { .. }
        );
        let reply = self
            .apply_state_change_mode(debounced, |state| state_commands::handle(state, request))?;
        if workspace_change {
            conversation_reconcile::workspace_changed(&self.inner);
        }
        Ok(reply)
    }

    pub(crate) fn set_state_entries(
        &self,
        window_id: &str,
        entries: std::collections::BTreeMap<String, serde_json::Value>,
    ) -> Result<(), CoreError> {
        self.apply_state_change_mode(true, |state| {
            state_commands::handle(
                state,
                CoreRequest::WindowPatchState {
                    window_id: window_id.into(),
                    patch: entries,
                },
            )
        })
        .map(|_| ())
    }

    fn apply_state_change(
        &self,
        change: impl FnOnce(&mut CoreState) -> Result<CoreReply, CoreError>,
    ) -> Result<CoreReply, CoreError> {
        self.apply_state_change_mode(false, change)
    }

    fn apply_state_change_mode(
        &self,
        debounced: bool,
        change: impl FnOnce(&mut CoreState) -> Result<CoreReply, CoreError>,
    ) -> Result<CoreReply, CoreError> {
        let (reply, event) = state_commit::commit(
            &self.inner,
            state_commit::ChangeOrigin::Local { debounced },
            change,
        )?;
        let event = event.expect("로컬 변경은 항상 상태 이벤트를 만든다");
        self.inner.emit_state(&event);
        Ok(reply)
    }

    fn pick_folder(&self, window_id: &str, permission: &str) -> Result<CoreReply, CoreError> {
        {
            let state = self.inner.state.lock().unwrap();
            files::permission(&state, window_id, permission, false)?;
            if files::scope(&state, window_id, permission)? == kaleidoscope_contract::FilesScope::Pc
            {
                return Err(errors::DESK_FOLDER_PICK_PC_SCOPE_INVALID(permission));
            }
        }

        let Some(selected_path) = self.inner.host.pick_folder() else {
            return Ok(CoreReply::FilesPickFolder { grant: None });
        };
        let root_path = fs::canonicalize(selected_path).map_err(|error| {
            if error.kind() == io::ErrorKind::NotFound {
                errors::DESK_FOLDER_PICK_PATH_NOT_FOUND()
            } else {
                errors::DESK_FOLDER_PICK_PATH_READ_FAILED()
            }
        })?;
        if !root_path.is_dir() {
            return Err(errors::DESK_FOLDER_PICK_NOT_DIRECTORY());
        }
        let root_name = root_path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| root_path.display().to_string());

        let state = self.inner.state.lock().unwrap();
        files::permission(&state, window_id, permission, false)?;
        let grant = Grant {
            window_id: window_id.to_string(),
            permission: permission.to_string(),
            root_path: root_path.to_string_lossy().into_owned(),
            root_name,
            granted_at: state_commands::timestamp(),
        };
        let grant = files::default_folder::save_grant(&self.inner, state, grant, None)?;

        Ok(CoreReply::FilesPickFolder { grant: Some(grant) })
    }

    fn allow_pc(&self, window_id: &str, permission: &str) -> Result<CoreReply, CoreError> {
        use kaleidoscope_contract::{FilesScope, PcAccess};
        let mut state = self.inner.state.lock().unwrap();
        let window = state
            .shared
            .windows
            .iter()
            .find(|w| w.id == window_id)
            .ok_or_else(|| {
                errors::DESK_PC_ACCESS_WINDOW_NOT_FOUND()
                    .and_details(vec![format!("window_id: {}", window_id)])
            })?;
        let app_id = window.app_id.clone();
        let app_version = window.app_version;
        let app_name = state
            .shared
            .apps
            .iter()
            .find(|app| app.id == app_id)
            .map(|app| app.name.as_str())
            .unwrap_or(app_id.as_str());
        let definition = app_commands::definition_for(&state.shared, &app_id, app_version)
            .ok_or_else(|| {
                errors::DESK_PC_ACCESS_APP_VERSION_NOT_FOUND(app_name, app_version)
                    .and_details(vec![format!("app_id: {}", &app_id)])
            })?;
        if !definition.permissions.iter().any(|p| matches!(p,
            kaleidoscope_contract::PermissionDecl::Files { id, scope: FilesScope::Pc, .. } if id == permission)) {
            return Err(errors::DESK_PC_ACCESS_PERMISSION_UNDECLARED(permission));
        }
        if let Some(access) = state
            .device
            .pc_access
            .iter()
            .find(|a| a.app_id == app_id && a.permission == permission)
        {
            return Ok(CoreReply::FilesAllowPc {
                access: access.clone(),
            });
        }
        let access = PcAccess {
            app_id,
            permission: permission.into(),
            granted_at: state_commands::timestamp(),
        };
        state.device.pc_access.push(access.clone());
        if let Err(err) = self.inner.save_state_locked(&state, false, true, false) {
            state.device.pc_access.pop();
            return Err(err);
        }
        let event = self.inner.state_event_locked(&state);
        drop(state);
        self.inner.emit_state(&event);
        Ok(CoreReply::FilesAllowPc { access })
    }
}

impl Inner {
    pub(crate) fn state_event_locked(&self, state: &CoreState) -> state_events::StateEvent {
        self.state_events.prepare(snapshot(state))
    }

    pub(crate) fn emit(self: &Arc<Self>, event: &CoreEvent) {
        if matches!(event, CoreEvent::AppOpenRequested { .. }) {
            self.state_events
                .deliver_open(event, |event| self.notify(event));
        } else {
            self.notify(event);
        }
    }

    fn notify(&self, event: &CoreEvent) {
        let listeners = self.listeners.lock().unwrap().clone();
        for listener in listeners {
            listener(event);
        }
    }

    pub(crate) fn emit_state(self: &Arc<Self>, event: &state_events::StateEvent) {
        share::state_changed(self);
        window_control::state_changed(self);
        self.layout_signal.notify();
        self.state_events.deliver(event, |event| self.notify(event));
        data_runtime::state_changed(self);
        conversation_stream::state_changed(self);
        process_host::state_changed(self);
        installation_consent::state_changed(self);
        store_server_consent::state_changed(self);
        realtime_host::state_changed(self);
        client_services::state_changed(self);
    }
}

pub(crate) fn supported() -> kaleidoscope_contract::Supported {
    kaleidoscope_contract::Supported::current()
}

pub(crate) fn snapshot(state: &CoreState) -> ShellSnapshot {
    ShellSnapshot {
        app_badges: state.app_badges.clone(),
        last_transfer: state.last_transfer.clone(),
        transfer_error: state.transfer_error.clone(),
        embedded_available: state.embedded_available,
        host_features: state.host_features,
        shared: state.shared.clone(),
        device: state.device.clone(),
        supported: supported(),
        link: state.link.clone(),
        sharing: share::shared_window_order(state),
        update: state.update.clone(),
        theme: state.theme,
    }
}

mod server_switch;
mod theme;
mod store_latest;
mod app_badges;
