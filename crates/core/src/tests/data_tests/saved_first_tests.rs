use super::*;
use kaleidoscope_contract::registry::ConnectionKind;

fn definition() -> String {
    json!({
        "id":"saved-first-test","name":"보관 시험",
        "requires":{"blocks":4,"modules":{"connection":1}},
        "permissions":[{"module":"connection","id":"api","connection":"example","access":"read","label":"API"}],
        "state":{"path":"/old"},
        "sources":{"items":{"kind":"request","permission":"api","path":{"state":"path"},"refresh_secs":10}},
        "ui":{"type":"list","items":{"expr":"$data.items"}}
    }).to_string()
}

struct Fixture {
    core: Core,
    window: String,
    host: Arc<FakeHost>,
    client: Arc<FakeRegistryClient>,
    temp: TempDir,
}

fn short_ttl(core: &Core) {
    let mut state = core.inner.state.lock().unwrap();
    let version = Arc::make_mut(&mut state.shared.app_versions)
        .iter_mut()
        .find(|v| v.app_id == "saved-first-test")
        .unwrap();
    if let kaleidoscope_contract::data::SourceDecl::Request { refresh_secs, .. } =
        version.definition.sources.get_mut("items").unwrap()
    {
        *refresh_secs = Some(1);
    }
}

fn attach(core: &Core, window: &str) {
    mark_connected(core);
    *core.inner.connections.lock().unwrap() = vec![info(ConnectionKind::Relay)];
    core.handle(CoreRequest::DataAttach {
        window_id: window.into(),
        dormant: vec![],
    })
    .unwrap();
}

fn start() -> Fixture {
    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let client = registry_client();
    client.connection_replies.lock().unwrap().extend([
        ("/old".into(), response(200, json!([{"key":"A"}]))),
        ("/new".into(), response(200, json!([{"key":"Y"}]))),
    ]);
    let core = open_core_with_client(temp.path(), vec![definition()], &host, client.clone());
    let mut disk_link = connected_link_file();
    disk_link.revoked = true;
    crate::storage::save_link(temp.path(), &disk_link).unwrap();
    short_ttl(&core);
    let (_, desktop) = active_ids(&core);
    let window = open_window(&core, &desktop, "saved-first-test");
    attach(&core, &window);
    let f = Fixture {
        temp,
        host,
        client,
        core,
        window,
    };
    wait_until(|| f.value() == Some(json!([{"key":"A"}])));
    f
}

fn value(core: &Core, window: &str) -> Option<Value> {
    match crate::data_runtime::binding_value(&core.inner, window, "/ui/items")? {
        BindingValue::Ready { value, .. } => Some(value),
        _ => None,
    }
}

impl Fixture {
    fn value(&self) -> Option<Value> {
        value(&self.core, &self.window)
    }
    fn path(&self, path: &str) {
        self.core
            .handle(CoreRequest::WindowSetState {
                window_id: self.window.clone(),
                state: BTreeMap::from([("path".into(), json!(path))]),
            })
            .unwrap();
    }
    fn requests(&self) -> usize {
        self.client
            .connection_requests
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r.path == "/old")
            .count()
    }
    fn pause_updated(&self) -> mpsc::Sender<()> {
        self.client
            .connection_replies
            .lock()
            .unwrap()
            .insert("/old".into(), response(200, json!([{"key":"A2"}])));
        let (release, wait) = mpsc::channel();
        *self.client.connection_pause.lock().unwrap() = Some(wait);
        release
    }
    fn reopen(self, other_server: bool) -> Self {
        self.core.shutdown();
        drop(self.core);
        if other_server {
            let mut link = connected_link_file();
            link.server_url = "https://other.test".into();
            link.revoked = true;
            crate::storage::save_link(self.temp.path(), &link).unwrap();
        }
        let core = open_core_with_client(self.temp.path(), vec![], &self.host, self.client.clone());
        short_ttl(&core);
        if other_server {
            let mut link = connected_link_file();
            link.server_url = "https://other.test".into();
            *core.inner.link_file.lock().unwrap() = Some(link);
            core.inner.state.lock().unwrap().link = LinkStatus::Connected {
                mode: kaleidoscope_contract::ServerMode::Remote,
                server_url: "https://other.test".into(),
                device_name: "test-device".into(),
            };
            *core.inner.connections.lock().unwrap() = vec![info(ConnectionKind::Relay)];
        }
        Self { core, ..self }
    }
}

#[test]
fn expired_cache_is_shown_before_refresh() {
    let f = start();
    f.path("/new");
    wait_until(|| f.value() == Some(json!([{"key":"Y"}])));
    thread::sleep(Duration::from_millis(1100));
    let release = f.pause_updated();
    f.path("/old");
    wait_until(|| f.requests() >= 2);
    assert_eq!(f.value(), Some(json!([{"key":"A"}])));
    release.send(()).unwrap();
    wait_until(|| f.value() == Some(json!([{"key":"A2"}])));
}

#[test]
fn saved_cache_is_shown_after_restart_before_refresh() {
    let f = start();
    let release = f.pause_updated();
    let f = f.reopen(false);
    attach(&f.core, &f.window);
    wait_until(|| f.requests() >= 2);
    assert_eq!(f.value(), Some(json!([{"key":"A"}])));
    release.send(()).unwrap();
    wait_until(|| f.value() == Some(json!([{"key":"A2"}])));
}

#[test]
fn saved_cache_from_another_server_is_not_shown() {
    let f = start();
    let release = f.pause_updated();
    let f = f.reopen(true);
    f.core
        .handle(CoreRequest::DataAttach {
            window_id: f.window.clone(),
            dormant: vec![],
        })
        .unwrap();
    wait_until(|| f.requests() >= 2);
    assert_eq!(f.value(), None);
    release.send(()).unwrap();
    wait_until(|| f.value() == Some(json!([{"key":"A2"}])));
}

fn elapsed_until_ready(core: &Core, window: &str, start: Instant) -> Duration {
    wait_until(|| value(core, window).is_some());
    start.elapsed()
}

#[test]
#[ignore]
fn cache_probe() {
    let mut expired = Vec::new();
    let mut restarted = Vec::new();
    for _ in 0..5 {
        let f = start();
        f.path("/new");
        wait_until(|| f.value() == Some(json!([{"key":"Y"}])));
        thread::sleep(Duration::from_millis(1100));
        let release = f.pause_updated();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(1000));
            let _ = release.send(());
        });
        let began = Instant::now();
        f.path("/old");
        expired.push(elapsed_until_ready(&f.core, &f.window, began));
        wait_until(|| f.value() == Some(json!([{"key":"A2"}])));

        let f = start();
        let release = f.pause_updated();
        let f = f.reopen(false);
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(1000));
            let _ = release.send(());
        });
        let began = Instant::now();
        attach(&f.core, &f.window);
        restarted.push(elapsed_until_ready(&f.core, &f.window, began));
        wait_until(|| f.value() == Some(json!([{"key":"A2"}])));
    }
    expired.sort();
    restarted.sort();
    println!(
        "cache_probe TTL 복귀 중앙값: {:.3} ms",
        expired[2].as_secs_f64() * 1000.0
    );
    println!(
        "cache_probe 재시작 중앙값: {:.3} ms",
        restarted[2].as_secs_f64() * 1000.0
    );
}

#[test]
fn cache_flush_does_not_wait_for_state_lock() {
    let f = start();
    let path = f.temp.path().join("request-cache.json");
    wait_until(|| path.exists());
    std::fs::remove_file(&path).unwrap();
    let state = f.core.inner.state.lock().unwrap();
    f.core.inner.flusher.cache_changed();
    let deadline = Instant::now() + Duration::from_secs(2);
    while !path.exists() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(10));
    }
    let written = path.exists();
    drop(state);
    assert!(written, "상태 잠금을 잡은 동안에도 캐시 파일을 써야 한다");
}

#[test]
fn unchanged_response_does_not_rewrite_cache() {
    let f = start();
    let path = f.temp.path().join("request-cache.json");
    wait_until(|| path.exists());
    thread::sleep(Duration::from_millis(100));
    std::fs::remove_file(&path).unwrap();
    let requests = f.requests();
    crate::data_runtime::refresh(&f.core.inner, &f.window, &["items".into()], true, true).unwrap();
    assert!(f.requests() > requests);
    assert_eq!(f.value(), Some(json!([{"key":"A"}])));
    thread::sleep(Duration::from_millis(300));
    assert!(
        !path.exists(),
        "같은 응답을 받았을 때 캐시 파일을 다시 쓰지 않아야 한다"
    );
}
