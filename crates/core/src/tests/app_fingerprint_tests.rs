use super::*;

fn viewer(id: &str, version: u32) -> RegistryApp {
    let mut definition: Value = serde_json::from_str(MD_VIEWER).unwrap();
    definition["id"] = json!(id);
    definition["name"] = json!(format!("{id} {version}"));
    registry_app(version, &definition.to_string())
}

fn fingerprinted(id: &str, fingerprint: &str) -> RegistryApp {
    RegistryApp {
        fingerprint: Some(fingerprint.into()),
        ..viewer(id, 1)
    }
}

fn held(entries: &[(&str, &str)]) -> BTreeMap<String, String> {
    entries
        .iter()
        .map(|(id, fingerprint)| (id.to_string(), fingerprint.to_string()))
        .collect()
}

fn connect(core: &Core, client: &FakeRegistryClient, calls: usize) -> Vec<BTreeMap<String, String>> {
    crate::link::start_stream(Arc::clone(&core.inner), 0, connected_link_file());
    let deadline = Instant::now() + Duration::from_secs(10);
    while client.open_fingerprints.lock().unwrap().len() < calls {
        assert!(Instant::now() < deadline, "다시 접속하지 않았습니다");
        thread::sleep(Duration::from_millis(10));
    }
    client.open_fingerprints.lock().unwrap().clone()
}

fn cached_ids(core: &Core) -> Vec<String> {
    let shared = snapshot(core).shared;
    shared
        .apps
        .iter()
        .filter(|app| app.id.starts_with("held-"))
        .filter(|app| {
            shared.app_versions.iter().any(|version| {
                version.app_id == app.id && version.version == app.current_version
            })
        })
        .map(|app| app.id.clone())
        .collect()
}

#[test]
fn reconnect_and_restart_report_the_fingerprints_of_cached_apps() {
    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let client = registry_client();
    client.streams.lock().unwrap().extend([
        Ok(vec![DeviceEvent::AppsSnapshot {
            apps: vec![
                fingerprinted("held-one", "1111"),
                fingerprinted("held-two", "2222"),
                fingerprinted("held-gone", "3333"),
            ],
            deleted: vec![],
        }]),
        Ok(vec![DeviceEvent::AppsSnapshot {
            apps: vec![],
            deleted: vec!["held-gone".into()],
        }]),
    ]);
    let core = open_core_with_client(temp.path(), vec![], &host, client.clone());
    let calls = connect(&core, &client, 3);

    assert_eq!(calls[0], held(&[]));
    assert_eq!(
        calls[1],
        held(&[("held-gone", "3333"), ("held-one", "1111"), ("held-two", "2222")])
    );
    let remaining = held(&[("held-one", "1111"), ("held-two", "2222")]);
    assert_eq!(calls[2], remaining);
    assert_eq!(cached_ids(&core), ["held-one", "held-two"]);
    core.shutdown();
    drop(core);

    let client = registry_client();
    let reopened = open_core_with_client(temp.path(), vec![], &host, client.clone());
    assert_eq!(connect(&reopened, &client, 1)[0], remaining);
    reopened.shutdown();
}

#[test]
fn definition_changed_without_fingerprint_drops_the_old_one() {
    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let client = registry_client();
    client.streams.lock().unwrap().push_back(Ok(vec![
        DeviceEvent::AppsSnapshot {
            apps: vec![
                fingerprinted("held-one", "1111"),
                fingerprinted("held-two", "2222"),
            ],
            deleted: vec![],
        },
        DeviceEvent::AppPublished {
            app: viewer("held-one", 2),
            open: false,
            workspace_id: None,
        },
    ]));
    let core = open_core_with_client(temp.path(), vec![], &host, client.clone());
    let calls = connect(&core, &client, 2);

    assert_eq!(calls[1], held(&[("held-two", "2222")]));
    core.shutdown();
}
