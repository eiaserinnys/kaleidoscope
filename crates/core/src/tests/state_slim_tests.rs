//! 상태 사건과 저장에는 앱 정의가 바뀐 때에만 정의가 실린다.
use super::*;
use kaleidoscope_contract::ServerMode;

const VERSIONS_FILE: &str = "app-versions.json";

fn big_definition(id: &str) -> String {
    json!({
        "id": id, "name": id, "requires": {"blocks": 4},
        "ui": {"type": "text", "value": "가".repeat(60_000)}
    })
    .to_string()
}

fn capture(core: &Core) -> Arc<Mutex<Vec<Value>>> {
    let events = Arc::new(Mutex::new(Vec::new()));
    let received = events.clone();
    core.subscribe(Box::new(move |event| {
        if matches!(event, CoreEvent::StateChanged { .. }) {
            received
                .lock()
                .unwrap()
                .push(serde_json::to_value(event).unwrap());
        }
    }));
    events
}

fn carries_versions(event: &Value) -> bool {
    event["app_versions_unchanged"] != json!(true)
}

/// 화면 상점처럼 사건을 차례로 반영한 앱 정의를 돌려준다.
fn applied_versions(events: &[Value]) -> Value {
    events
        .iter()
        .filter(|event| carries_versions(event))
        .last()
        .map(|event| event["snapshot"]["shared"]["app_versions"].clone())
        .unwrap_or(Value::Null)
}

fn has_version(versions: &Value, app_id: &str) -> bool {
    versions
        .as_array()
        .is_some_and(|list| list.iter().any(|item| item["app_id"] == app_id))
}

fn move_window(core: &Core, window_id: &str, x: i32) {
    core.handle(CoreRequest::WindowSetRect {
        window_id: window_id.into(),
        rect: Rect {
            x,
            y: 40,
            width: 640,
            height: 480,
        },
    })
    .unwrap();
}

/// 정의 파일 끝에 공백을 붙인다. 다시 쓰이면 사라진다.
fn mark_versions_file(data_dir: &Path) -> Vec<u8> {
    let path = data_dir.join(VERSIONS_FILE);
    let mut bytes = fs::read(&path).expect("정의 파일");
    bytes.push(b' ');
    fs::write(&path, &bytes).unwrap();
    bytes
}

fn stored_state(data_dir: &Path) -> (Vec<u8>, Value) {
    let bytes = fs::read(data_dir.join("state.json")).unwrap();
    let value = serde_json::from_slice(&bytes).unwrap();
    (bytes, value)
}

fn broken_files(data_dir: &Path) -> usize {
    fs::read_dir(data_dir)
        .unwrap()
        .filter(|entry| {
            entry
                .as_ref()
                .unwrap()
                .file_name()
                .to_string_lossy()
                .contains(".broken-")
        })
        .count()
}

#[test]
fn window_change_event_does_not_carry_app_definitions() {
    let temp = TempDir::new().unwrap();
    let core = open_core(temp.path(), vec![], &Arc::new(FakeHost::default()));
    import(&core, &big_definition("big-one"));
    import(&core, &big_definition("big-two"));
    let events = capture(&core);
    let (_, desktop) = active_ids(&core);
    let window = open_window(&core, &desktop, "big-one");
    move_window(&core, &window, 120);

    let definitions = serde_json::to_vec(&snapshot(&core).shared.app_versions)
        .unwrap()
        .len();
    let moved = events.lock().unwrap().last().unwrap().clone();
    let size = serde_json::to_vec(&moved).unwrap().len();
    println!("definitions={definitions} event={size}");
    assert!(definitions > 300_000, "{definitions}");
    assert!(
        size < definitions / 10,
        "event {size} / definitions {definitions}"
    );
    assert!(!carries_versions(&moved));
}

#[test]
fn coalesced_events_keep_the_new_definitions_for_every_subscriber() {
    let temp = TempDir::new().unwrap();
    let core = Arc::new(open_core(
        temp.path(),
        vec![],
        &Arc::new(FakeHost::default()),
    ));
    let (_, desktop) = active_ids(&core);
    let window = open_window(&core, &desktop, "calculator");
    let events = capture(&core);
    let target = Arc::downgrade(&core);
    let nested_window = window.clone();
    let ran = Arc::new(std::sync::atomic::AtomicBool::new(false));
    core.subscribe(Box::new(move |event| {
        // 전달 중에 일어난 조작은 밀렸다가 마지막 상태 사건 하나로 합쳐진다.
        if matches!(event, CoreEvent::StateChanged { .. }) && !ran.swap(true, Ordering::SeqCst) {
            let core = target.upgrade().unwrap();
            import(&core, &big_definition("late-app"));
            move_window(&core, &nested_window, 200);
        }
    }));
    move_window(&core, &window, 100);

    {
        let events = events.lock().unwrap();
        assert_eq!(events.len(), 2, "가져오기와 이동은 한 사건으로 합쳐진다");
        assert!(has_version(&applied_versions(&events), "late-app"));
    }
    let late = capture(&core);
    move_window(&core, &window, 300);
    move_window(&core, &window, 310);
    let late = late.lock().unwrap();
    assert!(carries_versions(&late[0]));
    assert!(has_version(&applied_versions(&late), "late-app"));
    assert!(!carries_versions(&late[1]));
    assert!(!carries_versions(events.lock().unwrap().last().unwrap()));
}

#[test]
fn receiving_the_same_definition_again_changes_nothing() {
    let temp = TempDir::new().unwrap();
    let core = open_core_with_client(
        temp.path(),
        vec![],
        &Arc::new(FakeHost::default()),
        registry_client(),
    );
    let app = registry_app(1, &big_definition("shared-app"));
    let publish = || {
        assert!(crate::registry_events::apply_event(
            &core.inner,
            0,
            DeviceEvent::AppsSnapshot {
                apps: vec![app.clone()],
                deleted: vec!["gone-app".into()]
            },
        ));
    };
    let events = capture(&core);
    publish();
    assert!(has_version(
        &applied_versions(&events.lock().unwrap()),
        "shared-app"
    ));
    core.flush_storage().unwrap();
    let marked = mark_versions_file(temp.path());
    events.lock().unwrap().clear();

    publish();
    let (_, desktop) = active_ids(&core);
    let window = open_window(&core, &desktop, "shared-app");
    move_window(&core, &window, 90);
    core.flush_storage().unwrap();

    let events = events.lock().unwrap();
    assert!(!events.is_empty());
    assert!(events.iter().all(|event| !carries_versions(event)));
    assert_eq!(fs::read(temp.path().join(VERSIONS_FILE)).unwrap(), marked);
}

#[test]
fn window_move_saves_compact_state_without_definitions() {
    let temp = TempDir::new().unwrap();
    let core = open_core(temp.path(), vec![], &Arc::new(FakeHost::default()));
    import(&core, &big_definition("big-one"));
    let (_, desktop) = active_ids(&core);
    let window = open_window(&core, &desktop, "big-one");
    core.flush_storage().unwrap();
    let marked = mark_versions_file(temp.path());

    move_window(&core, &window, 150);
    core.flush_storage().unwrap();

    let (bytes, value) = stored_state(temp.path());
    println!(
        "state.json={} app-versions.json={}",
        bytes.len(),
        marked.len()
    );
    assert!(value.get("app_versions").is_none());
    assert!(!bytes.contains(&b'\n'));
    assert_eq!(value["windows"][0]["rect"]["x"], 150);
    assert_eq!(fs::read(temp.path().join(VERSIONS_FILE)).unwrap(), marked);
}

#[test]
fn old_format_state_file_opens_without_loss_and_is_rewritten() {
    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let core = open_core(temp.path(), vec![], &host);
    import(&core, &big_definition("big-one"));
    let (_, desktop) = active_ids(&core);
    open_window(&core, &desktop, "big-one");
    let before = snapshot(&core).shared;
    drop(core);

    let mut old = serde_json::to_value(&before).unwrap();
    old["format"] = json!(1);
    fs::write(
        temp.path().join("state.json"),
        serde_json::to_vec_pretty(&old).unwrap(),
    )
    .unwrap();
    let _ = fs::remove_file(temp.path().join(VERSIONS_FILE));

    let reopened = open_core(temp.path(), vec![], &host);
    assert_eq!(snapshot(&reopened).shared, before);
    assert_eq!(broken_files(temp.path()), 0);
    reopened.flush_storage().unwrap();
    let (bytes, value) = stored_state(temp.path());
    assert!(value.get("app_versions").is_none());
    assert!(!bytes.contains(&b'\n'));
    drop(reopened);

    let again = open_core(temp.path(), vec![], &host);
    assert_eq!(snapshot(&again).shared, before);
    assert_eq!(broken_files(temp.path()), 0);
}

#[test]
fn server_switch_round_trip_keeps_each_servers_definitions() {
    let temp = TempDir::new().unwrap();
    let core = open_core(temp.path(), vec![], &Arc::new(FakeHost::default()));
    let remote = |name: &str| LinkFile {
        revoked: false,
        format: 1,
        mode: ServerMode::Remote,
        server_url: format!("https://{name}.example"),
        device_id: format!("device-{name}"),
        device_name: "시험".into(),
        token: "token".into(),
    };
    let activate = |name: &str| {
        crate::server_switch::activate(&core.inner, remote(name), 0).unwrap();
    };
    let publish = |id: &str| {
        let app = registry_app(1, &big_definition(id));
        assert!(crate::registry_events::apply_event(
            &core.inner,
            0,
            DeviceEvent::AppPublished {
                app,
                open: false,
                workspace_id: None
            },
        ));
    };
    let ids = || {
        let versions = serde_json::to_value(snapshot(&core).shared.app_versions).unwrap();
        (
            has_version(&versions, "first-app"),
            has_version(&versions, "second-app"),
        )
    };

    activate("first");
    publish("first-app");
    activate("second");
    assert_eq!(ids(), (false, false));
    publish("second-app");
    activate("first");
    assert_eq!(ids(), (true, false));
    activate("second");
    assert_eq!(ids(), (false, true));
    assert!(fs::read_dir(temp.path().join("server-states"))
        .unwrap()
        .all(|entry| entry.unwrap().path().join(VERSIONS_FILE).exists()));
}
