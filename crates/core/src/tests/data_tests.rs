use super::*;
use kaleidoscope_contract::data::{BindingValue, SourceStatus};

#[test]
fn app_icon_uses_the_installed_exact_version_without_a_window() {
    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let definition = json!({"id":"icon-test", "name":"아이콘 시험",
        "requires":{"blocks":kaleidoscope_contract::APP_ICON_BLOCK_SET_VERSION,"modules":{"assets":1}}, "permissions":[], "state":{},
        "assets":[{"id":"builtin-weather-clear","version":1}],
        "icon":{"asset":"builtin-weather-clear","version":1},
        "ui":{"type":"text","value":"시험"}}).to_string();
    let core = open_core(temp.path(), vec![definition], &host);
    let request = |version| serde_json::from_value::<CoreRequest>(json!({
        "op":"app.icon", "app_id":"icon-test", "app_version":version
    })).unwrap();
    let reply = serde_json::to_value(core.handle(request(1)).unwrap()).unwrap();
    assert_eq!(reply["media"]["mime"], "image/svg+xml");
    assert!(core.handle(request(2)).is_err());
    assert!(serde_json::from_value::<CoreRequest>(json!({
        "op":"app.icon", "app_id":"icon-test", "app_version":1, "asset":"other"
    })).is_err());
    {
        let mut state = core.inner.state.lock().unwrap();
        let mut next = state.shared.app_versions.iter().find(|v| v.app_id == "icon-test").unwrap().clone();
        next.version = 2;
        next.definition.icon.as_mut().unwrap().asset = "builtin-weather-rain".into();
        next.definition.assets[0].id = "builtin-weather-rain".into();
        std::sync::Arc::make_mut(&mut state.shared.app_versions).push(next);
    }
    let second = serde_json::to_value(core.handle(request(2)).unwrap()).unwrap();
    assert_ne!(reply["media"]["data_base64"], second["media"]["data_base64"]);
    {
        let mut state = core.inner.state.lock().unwrap();
        let version = std::sync::Arc::make_mut(&mut state.shared.app_versions).iter_mut().find(|v| v.app_id == "icon-test" && v.version == 1).unwrap();
        version.definition.assets.clear();
    }
    assert_eq!(core.handle(request(1)).unwrap_err().id.as_deref(), Some("APP_ICON_ASSET_UNDECLARED"));
    {
        let mut state = core.inner.state.lock().unwrap();
        let version = std::sync::Arc::make_mut(&mut state.shared.app_versions).iter_mut().find(|v| v.app_id == "icon-test" && v.version == 1).unwrap();
        version.definition.icon = None;
    }
    let reply = serde_json::to_value(core.handle(request(1)).unwrap()).unwrap();
    assert!(reply["media"].is_null());
}

#[test]
fn data_action_reply_covers_state_event_sequence() {
    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let core = open_core(temp.path(), vec![connection_definition()], &host);
    let (_, desktop) = active_ids(&core);
    let window = open_window(&core, &desktop, "connection-app");
    core.handle(CoreRequest::DataAttach { window_id: window.clone(), dormant: vec![] }).unwrap();
    let sequences = Arc::new(Mutex::new(Vec::new()));
    let received = sequences.clone();
    core.subscribe(Box::new(move |event| {
        let value = serde_json::to_value(event).unwrap();
        if value["event"] == "state.changed" {
            received.lock().unwrap().push(value["sequence"].as_u64());
        }
    }));
    let reply = core.handle(CoreRequest::DataAct {
        window_id: window, pointer: "/ui/children/2/on_click".into(),
        event: json!("새 값"), item: Value::Null, modifiers: None,
    }).unwrap();
    let reply = serde_json::to_value(reply).unwrap();
    let event = sequences.lock().unwrap().iter().flatten().copied().max().expect("상태 이벤트 순번");
    assert!(reply["sequence"].as_u64().unwrap() >= event);
    let state = serde_json::to_value(core.handle(CoreRequest::StateGet {}).unwrap()).unwrap();
    assert!(state["sequence"].as_u64().unwrap() >= event);
}

#[test]
fn data_action_missing_window_uses_not_found_code() {
    let dir = TempDir::new().unwrap();
    let core = open_core(dir.path(), vec![], &Arc::new(FakeHost::default()));
    let error = core
        .handle(CoreRequest::DataAct {
            window_id: "missing-window".into(),
            pointer: "/ui/on_click".into(),
            event: Value::Null,
            item: Value::Null,
            modifiers: None,
        })
        .unwrap_err();

    assert_eq!(
        error.id.as_deref(),
        Some("DATA_ACT_ACTION_WINDOW_NOT_FOUND")
    );
    assert_eq!(error.code, ErrorCode::NotFound);
}

#[test]
fn client_inputs_include_state_literal_and_expression_and_follow_state() {
    let temp = TempDir::new().unwrap();
    let definition = json!({"id":"client-inputs","name":"입력 시험","requires":{"blocks":12,"modules":{"assets":1,"client":1}},
        "permissions":[],"state":{"count":1},"assets":[{"id":"entry","version":1}],
        "client":{"runtime":"javascript","entry":{"id":"entry","version":1},"inputs":{"state":{"state":"count"},"literal":7,"expr":{"expr":"$state.count + 1"}},"outputs":{},"actions":[],"commands":{},"state_keys":[],"storage_entries":[]},
        "ui":{"type":"text","value":"시험"}}).to_string();
    let host = Arc::new(FakeHost::default());
    let core = open_core(temp.path(), vec![definition], &host);
    let (_, desktop) = active_ids(&core);
    let window = open_window(&core, &desktop, "client-inputs");
    let CoreReply::DataAttach { view } = core
        .handle(CoreRequest::DataAttach {
            window_id: window.clone(),
            dormant: vec![],
        })
        .unwrap()
    else {
        panic!("data.attach");
    };
    assert_eq!(
        view.values.get("/client/inputs/state"),
        Some(&BindingValue::Ready { value: json!(1), more: None })
    );
    assert_eq!(
        view.values.get("/client/inputs/literal"),
        Some(&BindingValue::Ready { value: json!(7), more: None })
    );
    assert_eq!(
        view.values.get("/client/inputs/expr"),
        Some(&BindingValue::Ready { value: json!(2.0), more: None })
    );
    core.handle(CoreRequest::WindowSetState {
        window_id: window.clone(),
        state: BTreeMap::from([("count".into(), json!(3))]),
    })
    .unwrap();
    wait_until(|| {
        crate::data_runtime::binding_value(&core.inner, &window, "/client/inputs/state")
            == Some(BindingValue::Ready { value: json!(3), more: None })
    });
}

#[test]
fn source_pipeline_fetches_in_order_and_replans_when_state_changes() {
    let temp = TempDir::new().unwrap();
    let folder = TempDir::new().unwrap();
    for (name, contents) in [
        ("a.json", r#"{"next":"b.json"}"#),
        ("b.json", r#"{"next":"c.json"}"#),
        ("c.json", r#"{"result":"첫째"}"#),
        ("other.json", r#"{"next":"d.json"}"#),
        ("d.json", r#"{"next":"e.json"}"#),
        ("e.json", r#"{"result":"둘째"}"#),
    ] {
        fs::write(folder.path().join(name), contents).unwrap();
    }
    let definition = json!({
        "id":"pipeline", "name":"연쇄", "requires":{"blocks":4,"modules":{"files":1}},
        "permissions":[{"module":"files","id":"docs","access":"read","label":"폴더"}],
        "state":{"path":"a.json"},
        "sources":{
            "z":{"kind":"file","permission":"docs","path":{"state":"path"}},
            "b":{"kind":"file","permission":"docs","path":{"expr":"$data.z.next"}},
            "a":{"kind":"file","permission":"docs","path":{"expr":"$data.b.next"}}
        },
        "ui":{"type":"text","value":{"expr":"$data.a.result"}}
    })
    .to_string();
    let host = Arc::new(FakeHost::default());
    host.choose(Some(folder.path().to_path_buf()));
    let core = open_core(temp.path(), vec![definition], &host);
    let (_, desktop) = active_ids(&core);
    let window = open_window(&core, &desktop, "pipeline");
    pick_folder(&core, &window);
    core.handle(CoreRequest::DataAttach {
        window_id: window.clone(),
        dormant: vec![],
    })
    .unwrap();
    wait_until(|| {
        crate::data_runtime::binding_value(&core.inner, &window, "/ui/value")
            == Some(BindingValue::Ready {
                value: json!("첫째"), more: None
            })
    });
    core.handle(CoreRequest::WindowSetState {
        window_id: window.clone(),
        state: BTreeMap::from([("path".into(), json!("other.json"))]),
    })
    .unwrap();
    wait_until(|| {
        crate::data_runtime::binding_value(&core.inner, &window, "/ui/value")
            == Some(BindingValue::Ready {
                value: json!("둘째"), more: None
            })
    });
    fs::write(folder.path().join("other.json"), r#"{"next":"f.json"}"#).unwrap();
    fs::write(folder.path().join("f.json"), r#"{"next":"g.json"}"#).unwrap();
    fs::write(folder.path().join("g.json"), r#"{"result":"새 값"}"#).unwrap();
    crate::data_runtime::refresh(&core.inner, &window, &["z".into()], true, true).unwrap();
    assert_eq!(
        crate::data_runtime::binding_value(&core.inner, &window, "/ui/value"),
        Some(BindingValue::Ready {
            value: json!("새 값"), more: None
        })
    );
    core.handle(CoreRequest::WindowSetState {
        window_id: window.clone(),
        state: BTreeMap::from([("path".into(), json!("missing.json"))]),
    })
    .unwrap();
    wait_until(|| {
        matches!(
            crate::data_runtime::binding_value(&core.inner, &window, "/ui/value"),
            Some(BindingValue::Failed { .. })
        )
    });
    let (sender, receiver) = mpsc::channel();
    core.subscribe(Box::new(move |event| {
        let _ = sender.send(event.clone());
    }));
    fs::write(folder.path().join("missing.json"), r#"{"next":"f.json"}"#).unwrap();
    crate::data_runtime::refresh(&core.inner, &window, &["a".into()], true, true).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut loading = false;
    while Instant::now() < deadline {
        if let Ok(CoreEvent::DataUpdate { view, .. }) =
            receiver.recv_timeout(Duration::from_millis(100))
        {
            if matches!(view.sources.get("z"), Some(SourceStatus::Loading { .. })) {
                loading = matches!(view.sources.get("a"), Some(SourceStatus::Loading { .. }));
                break;
            }
        }
    }
    assert!(loading, "하위 원천의 재시도 상태");
}

fn definition() -> String {
    json!({
        "id":"data-app","name":"Data","requires":{"blocks":4,"modules":{"files":1}},
        "permissions":[{"module":"files","id":"docs","access":"read","label":"Docs"}],
        "state":{"path":"one.json","selected":"first"},
        "sources":{
            "file":{"kind":"file","permission":"docs","path":{"state":"path"}},
            "folder":{"kind":"folder","permission":"docs"}
        },
        "ui":{"type":"stack","direction":"column","children":[
            {"type":"text","value":{"expr":"$data.file.title"}},
            {"type":"text","value":{"expr":"$state.selected"}},
            {"type":"list","items":{"expr":"$data.folder"}}
        ]}
    })
    .to_string()
}

fn collection_definition(id: &str, key: &str) -> String {
    json!({
        "id":id,
        "name":"문서 모음",
        "requires":{"blocks":6,"modules":{"storage":3}},
        "storage":{"entries":[{
            "id":"documents",
            "key":key,
            "kind":"md",
            "collection":true,
            "default":"",
            "label":"문서",
            "presentation":"hidden"
        }]},
        "ui":{"type":"text","value":"문서"}
    })
    .to_string()
}

#[test]
fn collection_document_changes_reach_only_the_declaring_app_window() {
    use kaleidoscope_contract::app_storage::{
        AppValueMeta, StorageChanged, StorageItemMeta, StorageKind, StorageUpdate,
    };

    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let core = open_core_with_client(
        temp.path(),
        vec![
            collection_definition("collection-a", "documents"),
            collection_definition("collection-b", "documents"),
        ],
        &host,
        registry_client(),
    );
    let (_, desktop) = active_ids(&core);
    let own_window = open_window(&core, &desktop, "collection-a");
    let other_window = open_window(&core, &desktop, "collection-b");
    let (tx, rx) = mpsc::channel();
    core.subscribe(Box::new(move |event| {
        let _ = tx.send(event.clone());
    }));

    crate::registry_events::apply_event(
        &core.inner,
        0,
        DeviceEvent::StorageChanged {
            app_id: "collection-a".into(),
            changed: StorageChanged {
                bucket_id: "bucket".into(),
                item: StorageItemMeta {
                    entry_id: "documents".into(),
                    key: "documents/메모.md".into(),
                    kind: StorageKind::Md,
                    revision: Some("declared-revision".into()),
                    exists: true,
                },
            },
        },
    );
    assert!(matches!(
        rx.recv_timeout(Duration::from_secs(1)).unwrap(),
        CoreEvent::StorageUpdate {
            window_id,
            update: StorageUpdate::Changed { changed }
        } if window_id == own_window && changed.item.key == "documents/메모.md"
    ));
    assert!(rx.try_recv().is_err());

    crate::registry_events::apply_event(
        &core.inner,
        0,
        DeviceEvent::AppValueChanged {
            app_id: "collection-a".into(),
            bucket_id: "bucket".into(),
            item: AppValueMeta {
                key: "documents/메모.md".into(),
                kind: StorageKind::Md,
                revision: Some("raw-revision".into()),
            },
        },
    );
    assert!(matches!(
        rx.recv_timeout(Duration::from_secs(1)).unwrap(),
        CoreEvent::StorageUpdate {
            window_id,
            update: StorageUpdate::Changed { changed }
        } if window_id == own_window && changed.item.key == "documents/메모.md"
    ));
    assert_ne!(own_window, other_window);
    assert!(rx.try_recv().is_err());
}

#[test]
fn workspace_collection_move_reaches_only_matching_workspace_window() {
    use kaleidoscope_contract::app_storage::StorageUpdate;

    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let core = open_core_with_client(
        temp.path(),
        vec![collection_definition(
            "workspace-documents",
            "workspaces/{workspace_id}/documents",
        )],
        &host,
        registry_client(),
    );
    let (workspace_a, desktop_a) = active_ids(&core);
    let window_a = open_window(&core, &desktop_a, "workspace-documents");
    let (workspace_b, desktop_b) = match core
        .handle(CoreRequest::WorkspaceCreate {
            name: "다른 작업".into(),
        })
        .unwrap()
    {
        CoreReply::WorkspaceCreate { workspace, desktop } => (workspace.id, desktop.id),
        reply => panic!("unexpected reply: {reply:?}"),
    };
    let window_b = open_window(&core, &desktop_b, "workspace-documents");
    let (tx, rx) = mpsc::channel();
    core.subscribe(Box::new(move |event| {
        let _ = tx.send(event.clone());
    }));

    crate::registry_events::apply_event(
        &core.inner,
        0,
        DeviceEvent::StorageMoved {
            app_id: "workspace-documents".into(),
            bucket_id: "bucket".into(),
            entry_id: "documents".into(),
            from_key: format!("workspaces/{workspace_a}/documents/메모.md"),
            to_key: format!("workspaces/{workspace_a}/documents/새 메모.md"),
            revision: "same-revision".into(),
        },
    );
    assert!(matches!(
        rx.recv_timeout(Duration::from_secs(1)).unwrap(),
        CoreEvent::StorageUpdate {
            window_id,
            update: StorageUpdate::Moved { moved }
        } if window_id == window_a
            && moved.from_doc == "메모.md"
            && moved.to_doc == "새 메모.md"
            && moved.revision == "same-revision"
    ));
    assert_ne!(workspace_a, workspace_b);
    assert_ne!(window_a, window_b);
    assert!(rx.try_recv().is_err());
}

#[test]
fn attach_fetches_and_state_change_sends_only_changed_values() {
    let temp = TempDir::new().unwrap();
    let folder = TempDir::new().unwrap();
    fs::write(folder.path().join("one.json"), r#"{"title":"One"}"#).unwrap();
    let host = Arc::new(FakeHost::default());
    host.choose(Some(folder.path().to_path_buf()));
    let core = open_core(temp.path(), vec![definition()], &host);
    let (_, desktop) = active_ids(&core);
    let window = open_window(&core, &desktop, "data-app");
    pick_folder(&core, &window);
    let (sender, receiver) = mpsc::channel();
    core.subscribe(Box::new(move |event| {
        let _ = sender.send(event.clone());
    }));
    let reply = core
        .handle(CoreRequest::DataAttach {
            window_id: window.clone(),
            dormant: vec![],
        })
        .unwrap();
    assert!(
        matches!(reply,CoreReply::DataAttach{view} if matches!(view.sources["file"],SourceStatus::Loading{..}))
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut ready = false;
    let mut folder_ready = false;
    while Instant::now() < deadline {
        if let Ok(CoreEvent::DataUpdate { view, .. }) =
            receiver.recv_timeout(Duration::from_millis(100))
        {
            if matches!(view.values.get("/ui/children/0/value"),Some(BindingValue::Ready{value, ..}) if value == "One")
            {
                ready = true;
            }
            if matches!(view.values.get("/ui/children/2/items"),Some(BindingValue::Ready{value, ..}) if value.as_array().is_some_and(|items| items.iter().any(|item| item["path"] == "one.json")))
            {
                folder_ready = true;
            }
            if ready && folder_ready {
                break;
            }
        }
    }
    assert!(ready, "file value arrived");
    assert!(folder_ready, "folder value arrived");
    while receiver.try_recv().is_ok() {}
    core.handle(CoreRequest::WindowSetState {
        window_id: window.clone(),
        state: BTreeMap::from([
            ("path".into(), json!("one.json")),
            ("selected".into(), json!("second")),
        ]),
    })
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut changed = false;
    while Instant::now() < deadline {
        if let Ok(CoreEvent::DataUpdate { view, .. }) =
            receiver.recv_timeout(Duration::from_millis(100))
        {
            if view.values.get("/ui/children/1/value")
                == Some(&BindingValue::Ready {
                    value: json!("second"), more: None
                })
            {
                assert!(!view.values.contains_key("/ui/children/0/value"));
                changed = true;
                break;
            }
        }
    }
    assert!(changed, "state value changed");
}

fn connection_definition() -> String {
    json!({
        "id":"connection-app","name":"Connection","requires":{"blocks":4,"modules":{"connection":1}},
        "permissions":[{"module":"connection","id":"api","connection":"example","access":"readwrite","label":"API"}],
        "state":{"path":"/old","selected":null},
        "sources":{"items":{"kind":"request","permission":"api","path":{"state":"path"},"query":{"n":3}}},
        "ui":{"type":"stack","direction":"column","children":[
            {"type":"list","items":{"expr":"$data.items"},"on_select":[
                {"set_state":"selected","value":{"expr":"$item.key"}},
                {"refresh":["items"]},
                {"call":{"permission":"api","method":"POST","path":"/save","body":{"expr":"$state.selected"}}},
                {"set_state":"selected","value":"should-not-run"}
            ]},
            {"type":"button","label":"clear","on_click":[{"set_state":"selected","value":null}]},
            {"type":"button","label":"event","on_click":[{"set_state":"selected"}]}
        ]}
    }).to_string()
}
fn info(
    kind: kaleidoscope_contract::registry::ConnectionKind,
) -> kaleidoscope_contract::registry::ConnectionInfo {
    kaleidoscope_contract::registry::ConnectionInfo {
        name: "example".into(),
        kind,
        base_url: "https://example.test".into(),
        writable: true,
        paths: vec![],
        issuer: None,
        scopes: None,
        resource: None,
    }
}
fn response(status: u16, body: Value) -> kaleidoscope_contract::registry::ConnectionReply {
    kaleidoscope_contract::registry::ConnectionReply {
        status,
        rate_limit: None,
        mime: "application/json".into(),
        json: Some(body),
        text: None,
        data_base64: None,
    }
}

#[test]
fn source_http_errors_show_target_and_status_specific_guidance() {
    use crate::connections::RequestError;
    use kaleidoscope_contract::{data::SourceFormat, registry::ConnectionKind};
    use kaleidoscope_data::SourcePlan;
    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let client = registry_client();
    let core = open_core_with_client(temp.path(), vec![connection_definition()], &host, client.clone());
    let (_, desktop) = active_ids(&core);
    let window = open_window(&core, &desktop, "connection-app");
    mark_connected(&core);
    *core.inner.connections.lock().unwrap() = vec![info(ConnectionKind::Relay)];
    let plan = SourcePlan::Request { permission: "api".into(), path: "/old".into(), query: BTreeMap::new() };
    for (status, id) in [(404, "DATA_SOURCE_RESPONSE_NOT_FOUND"), (401, "DATA_SOURCE_RESPONSE_DENIED"), (403, "DATA_SOURCE_RESPONSE_DENIED"), (500, "DATA_SOURCE_RESPONSE_SERVER_ERROR"), (422, "DATA_SOURCE_RESPONSE_STATUS_FAILED")] {
        client.connection_replies.lock().unwrap().insert("/old".into(), response(status, json!({"error":"서버 사유"})));
        let Err(RequestError::Core(error)) = crate::data_sources::fetch_named(&core.inner, &window, "items", &plan, SourceFormat::Json) else { panic!("원천 오류가 필요함"); };
        assert_eq!(error.id.as_deref(), Some(id));
        assert!(error.message.contains("연결 example"), "{}", error.message);
        assert!(!error.message.contains("이 칸의"), "{}", error.message);
        assert!(!error.message.contains("items") && !error.message.contains("/old"), "{}", error.message);
        assert!(error.details.iter().any(|d| d.contains("items")) && error.details.iter().any(|d| d.contains("/old")));
        if status == 500 || status == 422 {
            assert!(!error.message.contains("서버 사유"), "{}", error.message);
            assert_eq!(error.details.first().map(String::as_str), Some("원인: 서버 사유"));
        }
    }
}

#[test]
fn call_http_error_includes_server_reason() {
    let error = crate::connections::response_error(&response(500, json!({"error":"value out of range"})), "연결 example");
    assert!(error.message.ends_with("원인: value out of range"), "{}", error.message);
    assert!(error.details.iter().any(|detail| detail.contains("HTTP 500")));
}

#[test]
fn public_http_error_target_uses_label_or_host() {
    let definition = json!({
        "id":"public-target", "name":"공개 자료", "requires":{"blocks":4,"modules":{"http":1}},
        "permissions":[
            {"module":"http","id":"named","label":"공개 뉴스","base_url":"https://example.test","paths":["/items"]},
            {"module":"http","id":"unnamed","label":"","base_url":"https://example.test","paths":["/items"]}
        ],
        "state":{}, "ui":{"type":"text","value":"시험"}
    }).to_string();
    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let core = open_core(temp.path(), vec![definition], &host);
    let (_, desktop) = active_ids(&core);
    let window = open_window(&core, &desktop, "public-target");
    assert_eq!(crate::data_sources::request_target(&core.inner, &window, "named").as_deref(), Some("공개 뉴스"));
    assert_eq!(crate::data_sources::request_target(&core.inner, &window, "unnamed"), None);
    assert_eq!(crate::data_sources::request_host(&core.inner, &window, "unnamed").as_deref(), Some("example.test"));
}

#[test]
fn server_reason_prefers_json_fields_and_limits_text() {
    let cases = [
        (json!({"error":"첫째", "message":"둘째"}), "첫째"),
        (json!({"error":{"message":"셋째"}, "message":"둘째"}), "둘째"),
        (json!({"error":{"message":"셋째"}}), "셋째"),
        (json!({"detail":"상세 사유"}), "상세 사유"),
        (json!({"detail":{"error":"오류 사유"}}), "오류 사유"),
        (json!({"detail":{"message":"메시지 사유"}}), "메시지 사유"),
        (json!({"detail":{"error":{"code":"INVALID_CARD_REQUEST", "message":"철회된 질문에는 답할 수 없습니다"}}}), "철회된 질문에는 답할 수 없습니다"),
        (json!({"other":true}), "서버가 사유를 보내지 않았습니다"),
    ];
    for (body, expected) in cases {
        assert_eq!(crate::connections::response_reason(&response(500, body)), expected);
    }
    let mut text_reply = response(500, Value::Null);
    text_reply.json = None;
    text_reply.text = Some(format!("  {}\n끝  ", "가".repeat(300)));
    assert_eq!(crate::connections::response_reason(&text_reply), format!("{}…", "가".repeat(300)));
    text_reply.text = Some(" 앞\r\n뒤 ".into());
    assert_eq!(crate::connections::response_reason(&text_reply), "앞 뒤");
}
fn wait_until(mut predicate: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(5);
    while Instant::now() < end {
        if predicate() {
            return;
        }
        thread::sleep(Duration::from_millis(10));
    }
    panic!("상태를 기다리다 시간 초과");
}

#[test]
fn late_source_results_are_discarded_and_calls_are_ordered() {
    use kaleidoscope_contract::registry::{ConnectionAccept, ConnectionKind};
    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let client = registry_client();
    client.connection_replies.lock().unwrap().extend([
        ("/old".into(), response(200, json!([{"key":"old"}]))),
        ("/new".into(), response(200, json!([{"key":"new"}]))),
        ("/save".into(), response(500, json!({"error":"failure"}))),
    ]);
    let (release, wait) = mpsc::channel();
    *client.connection_pause.lock().unwrap() = Some(wait);
    let core = open_core_with_client(
        temp.path(),
        vec![connection_definition()],
        &host,
        client.clone(),
    );
    let (_, desktop) = active_ids(&core);
    let window = open_window(&core, &desktop, "connection-app");
    mark_connected(&core);
    *core.inner.connections.lock().unwrap() = vec![info(ConnectionKind::Relay)];
    let (tx, rx) = mpsc::channel();
    core.subscribe(Box::new(move |event| {
        let _ = tx.send(event.clone());
    }));
    core.handle(CoreRequest::DataAttach {
        window_id: window.clone(),
        dormant: vec![],
    })
    .unwrap();
    wait_until(|| !client.connection_requests.lock().unwrap().is_empty());
    core.handle(CoreRequest::WindowSetState {
        window_id: window.clone(),
        state: BTreeMap::from([
            ("path".into(), json!("/new")),
            ("selected".into(), Value::Null),
        ]),
    })
    .unwrap();
    wait_until(|| {
        client
            .connection_requests
            .lock()
            .unwrap()
            .iter()
            .any(|request| request.path == "/new")
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut new_value = false;
    while Instant::now() < deadline {
        if let Ok(CoreEvent::DataUpdate { view, .. }) = rx.recv_timeout(Duration::from_millis(100))
        {
            if matches!(view.values.get("/ui/children/0/items"), Some(BindingValue::Ready { value, .. }) if value == &json!([{"key":"new"}]))
            {
                new_value = true;
                break;
            }
        }
    }
    assert!(new_value);
    release.send(()).unwrap();
    let deadline = Instant::now() + Duration::from_millis(300);
    while Instant::now() < deadline {
        if let Ok(CoreEvent::DataUpdate { view, .. }) = rx.recv_timeout(Duration::from_millis(50)) {
            assert!(
                !matches!(view.values.get("/ui/children/0/items"), Some(BindingValue::Ready { value, .. }) if value == &json!([{"key":"old"}]))
            );
        }
    }
    let err = core
        .handle(CoreRequest::DataAct {
            window_id: window.clone(),
            pointer: "/ui/children/0/on_select".into(),
            event: json!("event"),
            item: json!({"key":"picked"}),
            modifiers: None,
        })
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Server);
    assert_eq!(
        err.id.as_deref(),
        Some("CONN_REQUEST_SERVER_RESPONSE_FAILED")
    );
    assert!(err.message.contains("원인: failure"), "{}", err.message);
    assert!(err.message.contains("연결 example의 서버"), "{}", err.message);
    assert!(err.details.iter().any(|detail| detail.contains("HTTP 500")));
    assert_eq!(
        snapshot(&core)
            .shared
            .windows
            .iter()
            .find(|w| w.id == window)
            .unwrap()
            .state["selected"],
        json!("picked")
    );
    let requests = client.connection_requests.lock().unwrap();
    let new = requests.iter().find(|r| r.path == "/new").unwrap();
    assert_eq!(new.app_id, "connection-app");
    assert_eq!(new.query.get("n").map(String::as_str), Some("3"));
    assert_eq!(new.accept, ConnectionAccept::Json);
    let tail = &requests[requests.len() - 2..];
    assert_eq!(tail[0].path, "/new");
    assert_eq!(tail[1].path, "/save");
    assert_eq!(tail[1].body, Some(json!("picked")));
}

#[test]
fn oauth_requires_login_and_media_is_resized_and_cached() {
    use kaleidoscope_contract::{data::MediaRef, registry::ConnectionKind};
    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let core = open_core(temp.path(), vec![connection_definition()], &host);
    let (_, desktop) = active_ids(&core);
    let window = open_window(&core, &desktop, "connection-app");
    *core.inner.connections.lock().unwrap() = vec![info(ConnectionKind::Oauth)];
    let (tx, rx) = mpsc::channel();
    core.subscribe(Box::new(move |event| {
        let _ = tx.send(event.clone());
    }));
    core.handle(CoreRequest::DataAttach {
        window_id: window,
        dormant: vec![],
    })
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut login = false;
    while Instant::now() < deadline {
        if let Ok(CoreEvent::DataUpdate { view, .. }) = rx.recv_timeout(Duration::from_millis(100))
        {
            if matches!(view.sources.get("items"),Some(SourceStatus::LoginRequired{permission}) if permission=="api")
            {
                login = true;
                break;
            }
        }
    }
    assert!(login);

    let temp = TempDir::new().unwrap();
    let folder = TempDir::new().unwrap();
    image::RgbaImage::from_pixel(80, 40, image::Rgba([255, 0, 0, 128]))
        .save(folder.path().join("test.png"))
        .unwrap();
    let host = Arc::new(FakeHost::default());
    host.choose(Some(folder.path().to_path_buf()));
    let core = open_core(temp.path(), vec![definition()], &host);
    let (_, desktop) = active_ids(&core);
    let window = open_window(&core, &desktop, "data-app");
    pick_folder(&core, &window);
    let media = MediaRef::Resource(kaleidoscope_contract::data::ResourceMediaRef {
        permission: "docs".into(),
        path: "test.png".into(),
        query: BTreeMap::new(),
        crop: None,
    });
    let first = core
        .handle(CoreRequest::DataMedia {
            window_id: window.clone(),
            media: media.clone(),
            max_px: Some(20),
        })
        .unwrap();
    let count = core.inner.media_cache.len();
    let second = core
        .handle(CoreRequest::DataMedia {
            window_id: window,
            media,
            max_px: Some(20),
        })
        .unwrap();
    assert_eq!(first, second);
    assert_eq!(count, core.inner.media_cache.len());
    assert!(
        matches!(first,CoreReply::DataMedia{media} if media.mime=="image/png" && media.width==Some(20) && media.height==Some(10))
    );
}

fn gif_media(frame_count: usize) -> (Vec<u8>, kaleidoscope_contract::data::MediaData) {
    use image::codecs::gif::GifEncoder;
    use kaleidoscope_contract::data::{MediaRef, ResourceMediaRef};

    let mut bytes = Vec::new();
    {
        let mut encoder = GifEncoder::new(&mut bytes);
        for index in 0..frame_count {
            let image = image::RgbaImage::from_pixel(
                80,
                40,
                image::Rgba([255, (index * 255) as u8, 0, 255]),
            );
            encoder.encode_frame(image::Frame::new(image)).unwrap();
        }
    }
    let temp = TempDir::new().unwrap();
    let folder = TempDir::new().unwrap();
    fs::write(folder.path().join("test.gif"), &bytes).unwrap();
    let host = Arc::new(FakeHost::default());
    host.choose(Some(folder.path().to_path_buf()));
    let core = open_core(temp.path(), vec![definition()], &host);
    let (_, desktop) = active_ids(&core);
    let window = open_window(&core, &desktop, "data-app");
    pick_folder(&core, &window);
    let CoreReply::DataMedia { media } = core
        .handle(CoreRequest::DataMedia {
            window_id: window,
            media: MediaRef::Resource(ResourceMediaRef {
                permission: "docs".into(),
                path: "test.gif".into(),
                query: BTreeMap::new(),
                crop: None,
            }),
            max_px: Some(20),
        })
        .unwrap()
    else {
        panic!("expected media reply")
    };
    (bytes, media)
}

#[test]
fn animated_gif_media_keeps_original_bytes_and_dimensions() {
    use base64::{engine::general_purpose::STANDARD, Engine};

    let (original, media) = gif_media(2);
    assert_eq!(media.mime, "image/gif");
    assert_eq!(STANDARD.decode(media.data_base64).unwrap(), original);
    assert_eq!((media.width, media.height), (Some(80), Some(40)));
}

#[test]
fn single_frame_gif_media_is_resized_as_before() {
    let (_, media) = gif_media(1);
    assert_eq!(media.mime, "image/jpeg");
    assert_eq!((media.width, media.height), (Some(20), Some(10)));
}

#[test]
fn remote_asset_without_server_reports_media_load_error() {
    use kaleidoscope_contract::data::{AssetMediaRef, MediaRef};
    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let definition = json!({
        "id":"remote-media-app",
        "name":"원격 미디어",
        "requires":{"blocks":4,"modules":{"assets":1}},
        "permissions":[],
        "state":{},
        "assets":[{"id":"remote-image","version":1}],
        "ui":{"type":"media","kind":"audio","src":{"asset":"remote-image"}}
    })
    .to_string();
    let core = open_core(temp.path(), vec![definition], &host);
    let (_, desktop) = active_ids(&core);
    let window = open_window(&core, &desktop, "remote-media-app");

    let error = expect_error(
        core.handle(CoreRequest::DataMedia {
            window_id: window,
            media: MediaRef::Asset(AssetMediaRef {
                asset: "remote-image".into(),
                version: None,
                crop: None,
            }),
            max_px: None,
        }),
        ErrorCode::Server,
    );
    assert_eq!(error.id.as_deref(), Some("MEDIA_LOAD_SERVER_NOT_CONNECTED"));
    assert_eq!(
        error.message,
        "kaleidoscope 서버에 연결되어 있지 않아 미디어를 불러올 수 없습니다. 서버를 연결한 뒤 다시 시도하세요."
    );
}

#[test]
fn missing_media_file_preserves_registered_file_error() {
    use kaleidoscope_contract::data::{MediaRef, ResourceMediaRef};
    let temp = TempDir::new().unwrap();
    let folder = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    host.choose(Some(folder.path().to_path_buf()));
    let core = open_core(temp.path(), vec![definition()], &host);
    let (_, desktop) = active_ids(&core);
    let window = open_window(&core, &desktop, "data-app");
    pick_folder(&core, &window);

    let error = expect_error(
        core.handle(CoreRequest::DataMedia {
            window_id: window,
            media: MediaRef::Resource(ResourceMediaRef {
                permission: "docs".into(),
                path: "missing.png".into(),
                query: BTreeMap::new(),
                crop: None,
            }),
            max_px: None,
        }),
        ErrorCode::NotFound,
    );
    assert_eq!(error.id.as_deref(), Some("FILE_PATH_NOT_FOUND"));
    assert_eq!(
        error.message,
        "경로 missing.png: 파일이나 상위 폴더를 찾을 수 없습니다. 파일 관리자에서 경로를 확인하세요."
    );
    assert!(error.details.iter().any(|detail| !detail.is_empty()));
}

#[test]
fn rejected_public_media_path_omits_query_secrets_from_message() {
    use kaleidoscope_contract::data::{MediaRef, ResourceMediaRef};
    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let definition = json!({
        "id":"public-media-app",
        "name":"공개 미디어",
        "requires":{"blocks":4,"modules":{"http":1}},
        "permissions":[{"module":"http","id":"public","label":"공개","base_url":"https://example.com","paths":["/allowed/"]}],
        "state":{},
        "ui":{"type":"text","value":"시험"}
    })
    .to_string();
    let core = open_core(temp.path(), vec![definition], &host);
    let (_, desktop) = active_ids(&core);
    let window = open_window(&core, &desktop, "public-media-app");

    let error = expect_error(
        core.handle(CoreRequest::DataMedia {
            window_id: window,
            media: MediaRef::Resource(ResourceMediaRef {
                permission: "public".into(),
                path: "/outside?token=secret-value".into(),
                query: BTreeMap::new(),
                crop: None,
            }),
            max_px: None,
        }),
        ErrorCode::PermissionDenied,
    );
    assert_eq!(error.id.as_deref(), Some("MEDIA_LOAD_HTTP_PATH_FORBIDDEN"));
    assert!(error.message.contains("/outside"));
    assert!(!error.message.contains("token"));
    assert!(!error.message.contains("secret-value"));
}

#[test]
fn explicit_null_and_absent_action_value_are_distinct() {
    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let core = open_core(temp.path(), vec![connection_definition()], &host);
    let (_, desktop) = active_ids(&core);
    let window = open_window(&core, &desktop, "connection-app");
    core.handle(CoreRequest::DataAttach {
        window_id: window.clone(),
        dormant: vec![],
    })
    .unwrap();
    core.handle(CoreRequest::DataAct {
        window_id: window.clone(),
        pointer: "/ui/children/1/on_click".into(),
        event: json!("event"),
        item: Value::Null,
        modifiers: None,
    })
    .unwrap();
    assert_eq!(
        snapshot(&core).shared.windows[0].state["selected"],
        Value::Null
    );
    core.handle(CoreRequest::DataAct {
        window_id: window.clone(),
        pointer: "/ui/children/2/on_click".into(),
        event: json!("event"),
        item: Value::Null,
        modifiers: None,
    })
    .unwrap();
    assert_eq!(
        snapshot(&core).shared.windows[0].state["selected"],
        json!("event")
    );
}

#[test]
fn failed_relay_has_retry_and_read_permission_rejects_post() {
    use kaleidoscope_contract::registry::ConnectionKind;
    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let client = registry_client();
    client
        .connection_replies
        .lock()
        .unwrap()
        .insert("/old".into(), response(500, json!({"reason":"error"})));
    let core = open_core_with_client(temp.path(), vec![connection_definition()], &host, client);
    let (_, desktop) = active_ids(&core);
    let window = open_window(&core, &desktop, "connection-app");
    mark_connected(&core);
    *core.inner.connections.lock().unwrap() = vec![info(ConnectionKind::Relay)];
    let (tx, rx) = mpsc::channel();
    core.subscribe(Box::new(move |event| {
        let _ = tx.send(event.clone());
    }));
    core.handle(CoreRequest::DataAttach {
        window_id: window.clone(),
        dormant: vec![],
    })
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut failed = false;
    while Instant::now() < deadline {
        if let Ok(CoreEvent::DataUpdate { view, .. }) = rx.recv_timeout(Duration::from_millis(100))
        {
            if matches!(view.values.get("/ui/children/0/items"),Some(BindingValue::Failed{id,retry,..}) if id.as_deref() == Some("DATA_SOURCE_RESPONSE_SERVER_ERROR") && retry == &vec!["items".to_owned()])
            {
                failed = true;
                break;
            }
        }
    }
    assert!(failed, "서버 오류와 다시 받기 원천");
    {
        let mut state = core.inner.state.lock().unwrap();
        let version = std::sync::Arc::make_mut(&mut state.shared.app_versions)
            .iter_mut()
            .find(|v| v.app_id == "connection-app")
            .unwrap();
        if let kaleidoscope_contract::PermissionDecl::Connection { access, .. } =
            &mut version.definition.permissions[0]
        {
            *access = kaleidoscope_contract::FileAccess::Read;
        }
    }
    let err = core
        .handle(CoreRequest::DataAct {
            window_id: window,
            pointer: "/ui/children/0/on_select".into(),
            event: json!("x"),
            item: json!({"key":"x"}),
            modifiers: None,
        })
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::PermissionDenied);
}

#[test]
fn closing_window_discards_pending_fetch() {
    use kaleidoscope_contract::registry::ConnectionKind;
    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let client = registry_client();
    client
        .connection_replies
        .lock()
        .unwrap()
        .insert("/old".into(), response(200, json!([{"key":"old"}])));
    let (release, wait) = mpsc::channel();
    *client.connection_pause.lock().unwrap() = Some(wait);
    let core = open_core_with_client(
        temp.path(),
        vec![connection_definition()],
        &host,
        client.clone(),
    );
    let (_, desktop) = active_ids(&core);
    let window = open_window(&core, &desktop, "connection-app");
    mark_connected(&core);
    *core.inner.connections.lock().unwrap() = vec![info(ConnectionKind::Relay)];
    let (tx, rx) = mpsc::channel();
    core.subscribe(Box::new(move |event| {
        let _ = tx.send(event.clone());
    }));
    core.handle(CoreRequest::DataAttach {
        window_id: window.clone(),
        dormant: vec![],
    })
    .unwrap();
    wait_until(|| !client.connection_requests.lock().unwrap().is_empty());
    core.handle(CoreRequest::WindowClose {
        window_id: window.clone(),
    })
    .unwrap();
    while rx.try_recv().is_ok() {}
    release.send(()).unwrap();
    assert!(!matches!(
        rx.recv_timeout(Duration::from_millis(300)),
        Ok(CoreEvent::DataUpdate { .. })
    ));
    assert!(matches!(
        core.handle(CoreRequest::DataAttach {
            window_id: window,
            dormant: vec![]
        }),
        Err(CoreError {
            id: Some(id),
            code: ErrorCode::NotFound,
            ..
        }) if id == "DATA_RUNTIME_ATTACH_WINDOW_NOT_FOUND"
    ));
}

#[test]
fn source_safety_failed_refresh_keeps_value_and_reports_error_in_layout() {
    use kaleidoscope_contract::registry::ConnectionKind;
    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let client = registry_client();
    client
        .connection_replies
        .lock()
        .unwrap()
        .insert("/old".into(), response(200, json!([{"key":"cached"}])));
    let core = open_core_with_client(
        temp.path(),
        vec![connection_definition()],
        &host,
        client.clone(),
    );
    let (_, desktop) = active_ids(&core);
    let window = open_window(&core, &desktop, "connection-app");
    mark_connected(&core);
    *core.inner.connections.lock().unwrap() = vec![info(ConnectionKind::Relay)];
    let (tx, rx) = mpsc::channel();
    core.subscribe(Box::new(move |event| {
        let _ = tx.send(event.clone());
    }));
    core.handle(CoreRequest::DataAttach {
        window_id: window.clone(),
        dormant: vec![],
    })
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut loaded = false;
    while Instant::now() < deadline {
        if let Ok(CoreEvent::DataUpdate { view, .. }) = rx.recv_timeout(Duration::from_millis(100))
        {
            if matches!(
                view.values.get("/ui/children/0/items"),
                Some(BindingValue::Ready { .. })
            ) {
                loaded = true;
                break;
            }
        }
    }
    assert!(loaded);
    client
        .connection_replies
        .lock()
        .unwrap()
        .insert("/old".into(), response(500, json!({"error":"failure"})));
    core.handle(CoreRequest::DataRefresh {
        window_id: window.clone(),
        sources: vec!["items".into()],
    })
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut failed = false;
    while Instant::now() < deadline {
        if let Ok(CoreEvent::DataUpdate { view, .. }) = rx.recv_timeout(Duration::from_millis(100))
        {
            if matches!(
                view.sources.get("items"),
                Some(SourceStatus::Failed {
                    has_value: true,
                    id,
                    message,
                    details,
                    ..
                }) if id.as_deref() == Some("DATA_SOURCE_RESPONSE_SERVER_ERROR")
                    && message == "연결 example의 서버에 오류가 났습니다."
                    && details.first().map(String::as_str) == Some("원인: failure")
            ) {
                assert!(!view.values.contains_key("/ui/children/0/items"));
                failed = true;
                break;
            }
        }
    }
    assert!(failed);
    let CoreReply::DataAttach { view } = core
        .handle(CoreRequest::DataAttach {
            window_id: window.clone(),
            dormant: vec![],
        })
        .unwrap()
    else {
        panic!("data.attach");
    };
    assert!(
        matches!(view.values.get("/ui/children/0/items"), Some(BindingValue::Ready { value, .. }) if value == &json!([{"key":"cached"}]))
    );
    let errors = crate::data_runtime::layout_errors(&core.inner);
    let entry = errors
        .iter()
        .find(|entry| entry.window_id == window && entry.pointer == "/sources/items")
        .expect("원천 실패가 배치 보고에 실린다");
    assert_eq!(
        entry.code.as_deref(),
        Some("DATA_SOURCE_RESPONSE_SERVER_ERROR")
    );
    assert!(
        entry.details.iter().any(|detail| detail == "HTTP 상태: 500"),
        "원천 실패 원인이 실린다: {:?}",
        entry.details
    );
}

#[cfg(unix)]
#[test]
fn source_safety_folder_source_filters_hidden_and_outside_symlinks() {
    use kaleidoscope_contract::data::SourceFormat;
    use kaleidoscope_data::SourcePlan;
    use std::os::unix::fs::symlink;
    let temp = TempDir::new().unwrap();
    let folder = TempDir::new().unwrap();
    let outside = TempDir::new().unwrap();
    fs::create_dir(folder.path().join("nested")).unwrap();
    fs::write(folder.path().join("nested/b.json"), "{}").unwrap();
    fs::write(folder.path().join("A.json"), "{}").unwrap();
    fs::write(folder.path().join(".hidden.json"), "{}").unwrap();
    fs::write(outside.path().join("outside.json"), "{}").unwrap();
    symlink(
        outside.path().join("outside.json"),
        folder.path().join("outside.json"),
    )
    .unwrap();
    let host = Arc::new(FakeHost::default());
    host.choose(Some(folder.path().to_path_buf()));
    let core = open_core(temp.path(), vec![definition()], &host);
    let (_, desktop) = active_ids(&core);
    let window = open_window(&core, &desktop, "data-app");
    pick_folder(&core, &window);
    let plan = SourcePlan::Folder {
        permission: "docs".into(),
        dir: String::new(),
        recursive: true,
        extensions: vec!["json".into()],
    };
    let value =
        crate::data_sources::fetch(&core.inner, &window, &plan, SourceFormat::Json).unwrap();
    let paths: Vec<_> = value
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["path"].as_str().unwrap())
        .collect();
    assert_eq!(paths, ["A.json", "nested/b.json"]);
}

#[test]
fn concurrent_actions_preserve_both_state_keys() {
    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let definition = json!({
        "id":"state-app", "name":"State", "requires":{"blocks":4},
        "state":{"a":null,"b":null},
        "ui":{"type":"stack","direction":"column","children":[
            {"type":"button","label":"a","on_click":{"set_state":"a"}},
            {"type":"button","label":"b","on_click":{"set_state":"b"}}
        ]}
    })
    .to_string();
    let core = Arc::new(open_core(temp.path(), vec![definition], &host));
    let (_, desktop) = active_ids(&core);
    let window = open_window(&core, &desktop, "state-app");
    core.handle(CoreRequest::DataAttach {
        window_id: window.clone(),
        dormant: vec![],
    })
    .unwrap();
    for _ in 0..20 {
        core.handle(CoreRequest::WindowSetState {
            window_id: window.clone(),
            state: BTreeMap::from([("a".into(), Value::Null), ("b".into(), Value::Null)]),
        })
        .unwrap();
        let barrier = Arc::new(std::sync::Barrier::new(3));
        let handles: Vec<_> = (0..2)
            .map(|index| {
                let core = Arc::clone(&core);
                let barrier = Arc::clone(&barrier);
                let window = window.clone();
                thread::spawn(move || {
                    barrier.wait();
                    core.handle(CoreRequest::DataAct {
                        window_id: window,
                        pointer: format!("/ui/children/{index}/on_click"),
                        event: json!("set"),
                        item: Value::Null,
                        modifiers: None,
                    })
                    .unwrap();
                })
            })
            .collect();
        barrier.wait();
        for handle in handles {
            handle.join().unwrap();
        }
        let actual = snapshot(&core)
            .shared
            .windows
            .into_iter()
            .find(|item| item.id == window)
            .unwrap()
            .state;
        assert_eq!(actual["a"], json!("set"));
        assert_eq!(actual["b"], json!("set"));
    }
}

#[test]
fn reattach_during_version_notification_uses_new_definition() {
    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let app = |label: &str| {
        json!({
            "id":"versioned", "name":"Versioned", "requires":{"blocks":4},
            "ui":{"type":"text","value":{"expr":format!("'{label}'")}}
        })
        .to_string()
    };
    let core = Arc::new(open_core(temp.path(), vec![app("old")], &host));
    let (_, desktop) = active_ids(&core);
    let window = open_window(&core, &desktop, "versioned");
    core.handle(CoreRequest::DataAttach {
        window_id: window.clone(),
        dormant: vec![],
    })
    .unwrap();
    let (sender, receiver) = mpsc::channel();
    let target = Arc::downgrade(&core);
    let window_for_listener = window.clone();
    core.subscribe(Box::new(move |event| {
        if let CoreEvent::StateChanged { snapshot, .. } = event {
            if snapshot
                .shared
                .windows
                .iter()
                .any(|item| item.id == window_for_listener && item.app_version == 2)
            {
                let reply = target.upgrade().unwrap().handle(CoreRequest::DataAttach {
                    window_id: window_for_listener.clone(),
                    dormant: vec![],
                });
                let _ = sender.send(reply);
            }
        }
    }));
    core.handle(CoreRequest::AppImport {
        definition_json: app("new"),
    })
    .unwrap();
    let CoreReply::DataAttach { view } = receiver
        .recv_timeout(Duration::from_secs(3))
        .unwrap()
        .unwrap()
    else {
        panic!("data.attach");
    };
    assert_eq!(
        view.values["/ui/value"],
        BindingValue::Ready {
            value: json!("new"), more: None
        }
    );
}

#[test]
fn reattach_during_state_notification_uses_new_state() {
    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let definition = json!({
        "id":"state-view", "name":"State view", "requires":{"blocks":4},
        "state":{"selection":"old"},
        "ui":{"type":"text","value":{"expr":"$state.selection"}}
    })
    .to_string();
    let core = Arc::new(open_core(temp.path(), vec![definition], &host));
    let (_, desktop) = active_ids(&core);
    let window = open_window(&core, &desktop, "state-view");
    core.handle(CoreRequest::DataAttach {
        window_id: window.clone(),
        dormant: vec![],
    })
    .unwrap();
    let (sender, receiver) = mpsc::channel();
    let target = Arc::downgrade(&core);
    let window_for_listener = window.clone();
    core.subscribe(Box::new(move |event| {
        if let CoreEvent::StateChanged { snapshot, .. } = event {
            if snapshot
                .shared
                .windows
                .iter()
                .any(|item| item.id == window_for_listener && item.state["selection"] == "new")
            {
                let reply = target.upgrade().unwrap().handle(CoreRequest::DataAttach {
                    window_id: window_for_listener.clone(),
                    dormant: vec![],
                });
                let _ = sender.send(reply);
            }
        }
    }));
    core.handle(CoreRequest::WindowSetState {
        window_id: window,
        state: BTreeMap::from([("selection".into(), json!("new"))]),
    })
    .unwrap();
    let CoreReply::DataAttach { view } = receiver
        .recv_timeout(Duration::from_secs(3))
        .unwrap()
        .unwrap()
    else {
        panic!("data.attach");
    };
    assert_eq!(
        view.values["/ui/value"],
        BindingValue::Ready {
            value: json!("new"), more: None
        }
    );
}

#[test]
fn path_change_failed_fetch_clears_prior_value() {
    use kaleidoscope_contract::registry::ConnectionKind;
    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let client = registry_client();
    client.connection_replies.lock().unwrap().extend([
        ("/old".into(), response(200, json!([{"key":"previous"}]))),
        ("/new".into(), response(500, json!({"error":"failure"}))),
    ]);
    let core = open_core_with_client(temp.path(), vec![connection_definition()], &host, client);
    let (_, desktop) = active_ids(&core);
    let window = open_window(&core, &desktop, "connection-app");
    mark_connected(&core);
    *core.inner.connections.lock().unwrap() = vec![info(ConnectionKind::Relay)];
    let (tx, rx) = mpsc::channel();
    core.subscribe(Box::new(move |event| {
        let _ = tx.send(event.clone());
    }));
    core.handle(CoreRequest::DataAttach {
        window_id: window.clone(),
        dormant: vec![],
    })
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        assert!(Instant::now() < deadline, "initial value");
        if let Ok(CoreEvent::DataUpdate { view, .. }) = rx.recv_timeout(Duration::from_millis(100))
        {
            if matches!(view.values.get("/ui/children/0/items"), Some(BindingValue::Ready { value, .. }) if value == &json!([{"key":"previous"}]))
            {
                break;
            }
        }
    }
    core.handle(CoreRequest::WindowSetState {
        window_id: window.clone(),
        state: BTreeMap::from([
            ("path".into(), json!("/new")),
            ("selected".into(), Value::Null),
        ]),
    })
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        assert!(Instant::now() < deadline, "failed refresh");
        if let Ok(CoreEvent::DataUpdate { view, .. }) = rx.recv_timeout(Duration::from_millis(100))
        {
            if matches!(view.sources.get("items"), Some(SourceStatus::Failed { .. })) {
                assert!(matches!(
                    view.sources.get("items"),
                    Some(SourceStatus::Failed {
                        has_value: false,
                        ..
                    })
                ));
                break;
            }
        }
    }
    let CoreReply::DataAttach { view } = core
        .handle(CoreRequest::DataAttach {
            window_id: window,
            dormant: vec![],
        })
        .unwrap()
    else {
        panic!("data.attach");
    };
    assert!(!matches!(
        view.values.get("/ui/children/0/items"),
        Some(BindingValue::Ready { .. })
    ));
    assert!(view.source_meta["items"].updated_at.is_none());
}

#[test]
fn app_storage_unavailable_never_looks_like_a_null_default() {
    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let definition = json!({
        "id":"storage-app","name":"Storage","requires":{"blocks":6,"modules":{"storage":1}},
        "state":{},"permissions":[],
        "storage":{"entries":[{"id":"choice","key":"settings/choice","kind":"json","schema":{"type":["string","null"]},"default":null,"label":"선택","presentation":"hidden"}]},
        "ui":{"type":"text","value":{"expr":"$storage.choice"}}
    }).to_string();
    let core = open_core(temp.path(), vec![definition], &host);
    let (_, desktop) = active_ids(&core);
    let window = open_window(&core, &desktop, "storage-app");
    let link_file = connected_link_file();
    *core.inner.link_file.lock().unwrap() = Some(link_file.clone());
    core.inner.state.lock().unwrap().link = LinkStatus::Offline {
        mode: link_file.mode,
        server_url: link_file.server_url,
        device_name: link_file.device_name,
        reason: Some(kaleidoscope_contract::errors::CONN_EVENTS_STATUS_FAILED()),
    };
    assert!(!core.inner.link_connecting.load(Ordering::SeqCst));
    let error = crate::app_storage::read(&core.inner, &window, "choice").unwrap_err();
    assert_eq!(error.id.as_deref(), Some("STORAGE_SERVER_NOT_CONNECTED"));
    assert_eq!(error.code, ErrorCode::Unavailable);
    assert_eq!(
        error.message,
        "kaleidoscope 서버에 연결되어 있지 않아 저장소를 사용할 수 없습니다. 서버를 연결한 뒤 다시 시도하세요."
    );
    core.handle(CoreRequest::DataAttach {
        window_id: window.clone(),
        dormant: vec![],
    })
    .unwrap();
    wait_until(|| {
        let view = core
            .handle(CoreRequest::DataAttach {
                window_id: window.clone(),
                dormant: vec![],
            })
            .unwrap();
        matches!(view, CoreReply::DataAttach { view } if matches!(view.values.get("/ui/value"), Some(BindingValue::Failed { .. })))
    });
}

#[test]
fn app_storage_list_and_get_wait_for_apps_snapshot_during_startup() {
    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let registry = registry_client();
    let definition = json!({
        "id":"storage-startup-race","name":"저장소 시작 경합 시험",
        "requires":{"blocks":6,"modules":{"storage":3}},
        "state":{},"permissions":[],
        "storage":{"entries":[{"id":"documents","key":"documents","collection":true,"kind":"md","default":"","label":"문서","presentation":"hidden"}]},
        "ui":{"type":"text","value":"시험"}
    }).to_string();
    let core = Arc::new(open_core_with_client(
        temp.path(),
        vec![definition],
        &host,
        registry,
    ));
    let (_, desktop) = active_ids(&core);
    let window = open_window(&core, &desktop, "storage-startup-race");
    let link_file = connected_link_file();
    *core.inner.link_file.lock().unwrap() = Some(link_file.clone());
    core.inner.state.lock().unwrap().link = LinkStatus::Offline {
        mode: link_file.mode,
        server_url: link_file.server_url,
        device_name: link_file.device_name,
        reason: None,
    };
    core.inner.link_connecting.store(true, Ordering::SeqCst);

    let (started_tx, started_rx) = std::sync::mpsc::channel();
    let (finished_tx, finished_rx) = std::sync::mpsc::channel();
    for request in [
        CoreRequest::StorageList {
            window_id: window.clone(),
            entry: "documents".into(),
        },
        CoreRequest::StorageGet {
            window_id: window.clone(),
            entry: "documents".into(),
            doc: Some("notes.md".into()),
        },
    ] {
        let core = core.clone();
        let started = started_tx.clone();
        let finished = finished_tx.clone();
        std::thread::spawn(move || {
            started.send(()).unwrap();
            finished.send(core.handle(request)).unwrap();
        });
    }
    started_rx.recv_timeout(Duration::from_secs(1)).unwrap();
    started_rx.recv_timeout(Duration::from_secs(1)).unwrap();
    assert!(matches!(
        finished_rx.recv_timeout(Duration::from_millis(50)),
        Err(std::sync::mpsc::RecvTimeoutError::Timeout)
    ));
    assert!(matches!(
        finished_rx.recv_timeout(Duration::from_millis(50)),
        Err(std::sync::mpsc::RecvTimeoutError::Timeout)
    ));

    assert!(crate::registry_events::apply_event(
        &core.inner,
        0,
        kaleidoscope_contract::registry::DeviceEvent::AppsSnapshot {
            apps: vec![],
            deleted: vec![]
        },
    ));
    mark_layout_synced(&core);
    let first = finished_rx
        .recv_timeout(Duration::from_secs(1))
        .unwrap()
        .unwrap();
    let second = finished_rx
        .recv_timeout(Duration::from_secs(1))
        .unwrap()
        .unwrap();
    assert!([&first, &second].iter().any(|reply| matches!(
        reply,
        CoreReply::StorageList { result } if result.items.len() == 1 && result.items[0].doc == "notes.md"
    )));
    assert!([&first, &second].iter().any(|reply| matches!(
        reply,
        CoreReply::StorageGet { result } if result.content == json!("# 시험 문서")
    )));
}

#[test]
fn storage_failed_while_offline_is_reloaded_after_connecting() {
    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let registry = registry_client();
    let definition = json!({
        "id":"storage-reconnect","name":"Storage","requires":{"blocks":6,"modules":{"storage":1}},
        "state":{},"permissions":[],
        "storage":{"entries":[{"id":"choice","key":"settings/choice","kind":"json","schema":{"type":"string"},"default":"local","label":"선택","presentation":"hidden"}]},
        "ui":{"type":"text","value":{"expr":"$storage.choice"}}
    }).to_string();
    let core = open_core_with_client(temp.path(), vec![definition], &host, registry);
    let (_, desktop) = active_ids(&core);
    let window = open_window(&core, &desktop, "storage-reconnect");
    *core.inner.link_file.lock().unwrap() = Some(connected_link_file());
    core.inner.state.lock().unwrap().link = LinkStatus::Offline {
        mode: kaleidoscope_contract::ServerMode::Remote,
        server_url: "https://registry.test".into(),
        device_name: "test-device".into(),
        reason: Some(kaleidoscope_contract::errors::CONN_EVENTS_STATUS_FAILED()),
    };
    core.handle(CoreRequest::DataAttach {
        window_id: window.clone(),
        dormant: vec![],
    })
    .unwrap();
    wait_until(|| {
        matches!(
            crate::data_runtime::binding_value(&core.inner, &window, "/ui/value"),
            Some(BindingValue::Failed { .. })
        )
    });
    mark_connected(&core);
    mark_layout_synced(&core);
    crate::data_runtime::state_changed(&core.inner);
    wait_until(
        || matches!(crate::data_runtime::binding_value(&core.inner, &window, "/ui/value"), Some(BindingValue::Ready { value, .. }) if value == "one.json"),
    );
}

#[test]
fn hidden_window_reloads_failed_storage_when_it_becomes_visible() {
    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let client = registry_client();
    let definition = json!({
        "id":"storage-hidden","name":"Storage","requires":{"blocks":6,"modules":{"storage":1}},
        "state":{},"permissions":[],
        "storage":{"entries":[{"id":"choice","key":"settings/choice","kind":"json","schema":{"type":"string"},"default":"local","label":"선택","presentation":"hidden"}]},
        "ui":{"type":"text","value":{"expr":"$storage.choice"}}
    }).to_string();
    let core = open_core_with_client(temp.path(), vec![definition], &host, client.clone());
    let (_, desktop) = active_ids(&core);
    let window = open_window(&core, &desktop, "storage-hidden");
    *core.inner.link_file.lock().unwrap() = Some(connected_link_file());
    core.inner.state.lock().unwrap().link = LinkStatus::Offline {
        mode: kaleidoscope_contract::ServerMode::Remote,
        server_url: "https://registry.test".into(),
        device_name: "test-device".into(),
        reason: Some(kaleidoscope_contract::errors::CONN_EVENTS_STATUS_FAILED()),
    };
    core.handle(CoreRequest::DataAttach {
        window_id: window.clone(),
        dormant: vec![],
    })
    .unwrap();
    wait_until(|| {
        matches!(
            crate::data_runtime::binding_value(&core.inner, &window, "/ui/value"),
            Some(BindingValue::Failed { .. })
        )
    });
    core.handle(CoreRequest::WindowMinimize {
        window_id: window.clone(),
    })
    .unwrap();
    mark_connected(&core);
    mark_layout_synced(&core);
    crate::data_runtime::state_changed(&core.inner);
    thread::sleep(Duration::from_millis(100));
    assert!(client.storage_workspace.lock().unwrap().is_empty());
    core.handle(CoreRequest::WindowRestore {
        window_id: window.clone(),
    })
    .unwrap();
    wait_until(
        || matches!(crate::data_runtime::binding_value(&core.inner, &window, "/ui/value"), Some(BindingValue::Ready { value, .. }) if value == "one.json"),
    );
}

#[test]
fn source_failed_while_offline_is_retried_after_connecting() {
    use kaleidoscope_contract::registry::ConnectionKind;
    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let client = registry_client();
    client
        .connection_replies
        .lock()
        .unwrap()
        .insert("/old".into(), response(200, json!([{"key":"restored"}])));
    let core = open_core_with_client(temp.path(), vec![connection_definition()], &host, client);
    let (_, desktop) = active_ids(&core);
    let window = open_window(&core, &desktop, "connection-app");
    *core.inner.connections.lock().unwrap() = vec![info(ConnectionKind::Relay)];
    *core.inner.link_file.lock().unwrap() = Some(connected_link_file());
    core.inner.state.lock().unwrap().link = LinkStatus::Offline {
        mode: kaleidoscope_contract::ServerMode::Remote,
        server_url: "https://registry.test".into(),
        device_name: "test-device".into(),
        reason: Some(kaleidoscope_contract::errors::CONN_EVENTS_STATUS_FAILED()),
    };
    core.handle(CoreRequest::DataAttach {
        window_id: window.clone(),
        dormant: vec![],
    })
    .unwrap();
    wait_until(|| {
        matches!(
            crate::data_runtime::binding_value(&core.inner, &window, "/ui/children/0/items"),
            Some(BindingValue::Failed { .. })
        )
    });
    mark_connected(&core);
    crate::data_runtime::state_changed(&core.inner);
    wait_until(
        || matches!(crate::data_runtime::binding_value(&core.inner, &window, "/ui/children/0/items"), Some(BindingValue::Ready { value, .. }) if value == json!([{"key":"restored"}])),
    );
}

#[test]
fn hidden_window_retries_failed_source_when_it_becomes_visible() {
    use kaleidoscope_contract::registry::ConnectionKind;
    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let client = registry_client();
    client
        .connection_replies
        .lock()
        .unwrap()
        .insert("/old".into(), response(200, json!([{"key":"restored"}])));
    let core = open_core_with_client(
        temp.path(),
        vec![connection_definition()],
        &host,
        client.clone(),
    );
    let (_, desktop) = active_ids(&core);
    let window = open_window(&core, &desktop, "connection-app");
    *core.inner.connections.lock().unwrap() = vec![info(ConnectionKind::Relay)];
    *core.inner.link_file.lock().unwrap() = Some(connected_link_file());
    core.inner.state.lock().unwrap().link = LinkStatus::Offline {
        mode: kaleidoscope_contract::ServerMode::Remote,
        server_url: "https://registry.test".into(),
        device_name: "test-device".into(),
        reason: Some(kaleidoscope_contract::errors::CONN_EVENTS_STATUS_FAILED()),
    };
    core.handle(CoreRequest::DataAttach {
        window_id: window.clone(),
        dormant: vec![],
    })
    .unwrap();
    wait_until(|| {
        matches!(
            crate::data_runtime::binding_value(&core.inner, &window, "/ui/children/0/items"),
            Some(BindingValue::Failed { .. })
        )
    });
    core.handle(CoreRequest::WindowMinimize {
        window_id: window.clone(),
    })
    .unwrap();
    mark_connected(&core);
    crate::data_runtime::state_changed(&core.inner);
    assert!(client.connection_requests.lock().unwrap().is_empty());
    core.handle(CoreRequest::WindowRestore {
        window_id: window.clone(),
    })
    .unwrap();
    wait_until(
        || matches!(crate::data_runtime::binding_value(&core.inner, &window, "/ui/children/0/items"), Some(BindingValue::Ready { value, .. }) if value == json!([{"key":"restored"}])),
    );
}

#[test]
fn reconnect_replaces_in_flight_source_and_discards_its_late_failure() {
    use kaleidoscope_contract::registry::ConnectionKind;
    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let client = registry_client();
    client
        .connection_replies
        .lock()
        .unwrap()
        .insert("/old".into(), response(200, json!([{"key":"restored"}])));
    let (release, pause) = mpsc::channel();
    *client.connection_pause.lock().unwrap() = Some(pause);
    let core = open_core_with_client(
        temp.path(),
        vec![connection_definition()],
        &host,
        client.clone(),
    );
    let (_, desktop) = active_ids(&core);
    let window = open_window(&core, &desktop, "connection-app");
    mark_connected(&core);
    *core.inner.connections.lock().unwrap() = vec![info(ConnectionKind::Relay)];
    core.handle(CoreRequest::DataAttach {
        window_id: window.clone(),
        dormant: vec![],
    })
    .unwrap();
    wait_until(|| client.connection_requests.lock().unwrap().len() == 1);
    let (release_retry, pause_retry) = mpsc::channel();
    *client.connection_pause.lock().unwrap() = Some(pause_retry);
    core.inner.state.lock().unwrap().link = LinkStatus::Offline {
        mode: kaleidoscope_contract::ServerMode::Remote,
        server_url: "https://registry.test".into(),
        device_name: "test-device".into(),
        reason: None,
    };
    crate::data_runtime::state_changed(&core.inner);
    mark_connected(&core);
    crate::data_runtime::state_changed(&core.inner);
    client.connection_replies.lock().unwrap().insert(
        "/old".into(),
        response(500, json!({"error":"late failure"})),
    );
    release.send(()).unwrap();
    wait_until(|| client.connection_requests.lock().unwrap().len() == 2);
    assert!(!matches!(
        crate::data_runtime::binding_value(&core.inner, &window, "/ui/children/0/items"),
        Some(BindingValue::Failed { .. })
    ));
    client
        .connection_replies
        .lock()
        .unwrap()
        .insert("/old".into(), response(200, json!([{"key":"restored"}])));
    release_retry.send(()).unwrap();
    wait_until(
        || matches!(crate::data_runtime::binding_value(&core.inner, &window, "/ui/children/0/items"), Some(BindingValue::Ready { value, .. }) if value == json!([{"key":"restored"}])),
    );
    assert!(
        matches!(crate::data_runtime::binding_value(&core.inner, &window, "/ui/children/0/items"), Some(BindingValue::Ready { value, .. }) if value == json!([{"key":"restored"}]))
    );
}

#[test]
fn storage_binding_drops_unlinked_defaults_when_the_link_goes_offline() {
    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let definition = json!({
        "id":"storage-transition","name":"Storage","requires":{"blocks":6,"modules":{"storage":1}},
        "state":{},"permissions":[],
        "storage":{"entries":[{"id":"choice","key":"settings/choice","kind":"json","schema":{"type":"string"},"default":"local","label":"선택","presentation":"hidden"}]},
        "ui":{"type":"text","value":{"expr":"$storage.choice"}}
    }).to_string();
    let core = open_core(temp.path(), vec![definition], &host);
    let (_, desktop) = active_ids(&core);
    let window = open_window(&core, &desktop, "storage-transition");
    core.handle(CoreRequest::DataAttach {
        window_id: window.clone(),
        dormant: vec![],
    })
    .unwrap();
    wait_until(
        || matches!(crate::data_runtime::binding_value(&core.inner, &window, "/ui/value"), Some(BindingValue::Ready { value, .. }) if value == "local"),
    );
    *core.inner.link_file.lock().unwrap() = Some(connected_link_file());
    core.inner.state.lock().unwrap().link = LinkStatus::Offline {
        mode: kaleidoscope_contract::ServerMode::Remote,
        server_url: "https://registry.test".into(),
        device_name: "test-device".into(),
        reason: Some(kaleidoscope_contract::errors::CONN_EVENTS_STATUS_FAILED()),
    };
    let event = {
        let state = core.inner.state.lock().unwrap();
        core.inner.state_event_locked(&state)
    };
    core.inner.emit_state(&event);
    wait_until(|| {
        matches!(
            crate::data_runtime::binding_value(&core.inner, &window, "/ui/value"),
            Some(BindingValue::Failed { .. })
        )
    });
}

#[test]
fn storage_actions_and_remote_change_replan_file_source() {
    let temp = TempDir::new().unwrap();
    let folder = TempDir::new().unwrap();
    fs::write(folder.path().join("one.json"), r#"{"title":"One"}"#).unwrap();
    fs::write(folder.path().join("two.json"), r#"{"title":"Two"}"#).unwrap();
    let host = Arc::new(FakeHost::default());
    host.choose(Some(folder.path().to_path_buf()));
    let registry = Arc::new(FakeRegistryClient::default());
    let definition = json!({
        "id":"storage-flow","name":"Storage flow","requires":{"blocks":6,"modules":{"storage":1,"files":1}},
        "permissions":[{"module":"files","id":"docs","access":"read","label":"Docs"}],
        "state":{"seen":null},
        "storage":{"entries":[{"id":"path","key":"workspaces/{workspace_id}/path","kind":"json","schema":{"type":"string"},"default":"one.json","label":"경로","presentation":"hidden"}]},
        "sources":{"file":{"kind":"file","permission":"docs","path":{"expr":"$storage.path"}}},
        "ui":{"type":"stack","direction":"column","children":[
            {"type":"text","value":{"expr":"$data.file.title"}},
            {"type":"text","value":{"expr":"$storage.path"}},
            {"type":"button","label":"저장","on_click":[{"set_storage":{"entry":"path","value":"two.json"}},{"set_state":"seen","value":{"expr":"$storage.path"}}]}
        ]}
    }).to_string();
    let core = open_core_with_client(temp.path(), vec![definition], &host, registry.clone());
    let (workspace, desktop) = active_ids(&core);
    let window = open_window(&core, &desktop, "storage-flow");
    pick_folder(&core, &window);
    mark_connected(&core);
    mark_layout_synced(&core);
    core.handle(CoreRequest::DataAttach {
        window_id: window.clone(),
        dormant: vec![],
    })
    .unwrap();
    wait_until(
        || matches!(core.handle(CoreRequest::DataAttach { window_id: window.clone() , dormant: vec![]}).unwrap(), CoreReply::DataAttach {view} if view.values.get("/ui/children/0/value") == Some(&BindingValue::Ready { value: json!("One"), more: None })),
    );
    core.handle(CoreRequest::DataAct {
        window_id: window.clone(),
        pointer: "/ui/children/2/on_click".into(),
        event: Value::Null,
        item: Value::Null,
        modifiers: None,
    })
    .unwrap();
    let current = snapshot(&core);
    assert_eq!(
        current
            .shared
            .windows
            .iter()
            .find(|w| w.id == window)
            .unwrap()
            .state["seen"],
        "two.json"
    );
    wait_until(
        || matches!(core.handle(CoreRequest::DataAttach { window_id: window.clone() , dormant: vec![]}).unwrap(), CoreReply::DataAttach {view} if view.values.get("/ui/children/0/value") == Some(&BindingValue::Ready { value: json!("Two"), more: None })),
    );
    assert_eq!(*registry.storage_workspace.lock().unwrap(), workspace);
    let revision = "remote-revision".to_string();
    *registry.storage_value.lock().unwrap() = Some((json!("one.json"), revision.clone()));
    crate::registry_events::apply_event(
        &core.inner,
        0,
        DeviceEvent::StorageChanged {
            app_id: "storage-flow".into(),
            changed: kaleidoscope_contract::app_storage::StorageChanged {
                bucket_id: "bucket".into(),
                item: kaleidoscope_contract::app_storage::StorageItemMeta {
                    entry_id: "path".into(),
                    key: format!("workspaces/{workspace}/path"),
                    kind: kaleidoscope_contract::app_storage::StorageKind::Json,
                    revision: Some(revision),
                    exists: true,
                },
            },
        },
    );
    wait_until(
        || matches!(core.handle(CoreRequest::DataAttach { window_id: window.clone() , dormant: vec![]}).unwrap(), CoreReply::DataAttach {view} if view.values.get("/ui/children/0/value") == Some(&BindingValue::Ready { value: json!("One"), more: None })),
    );
    core.handle(CoreRequest::WindowSetState {
        window_id: window.clone(),
        state: BTreeMap::from([("seen".into(), json!("before"))]),
    })
    .unwrap();
    *registry.storage_value.lock().unwrap() = Some((json!("one.json"), "newer-revision".into()));
    let error = core
        .handle(CoreRequest::DataAct {
            window_id: window.clone(),
            pointer: "/ui/children/2/on_click".into(),
            event: Value::Null,
            item: Value::Null,
            modifiers: None,
        })
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::Conflict);
    assert_eq!(
        snapshot(&core)
            .shared
            .windows
            .iter()
            .find(|w| w.id == window)
            .unwrap()
            .state["seen"],
        "before"
    );
}

#[test]
fn agent_three_definitions_are_imported_by_this_core() {
    let temp = TempDir::new().unwrap();
    let host = Arc::new(FakeHost::default());
    let core = open_core(temp.path(), vec![], &host);
    let definition = include_str!("../../../../examples/workspace-pas-v2.json");
    let reply = core
        .handle(CoreRequest::AppImport {
            definition_json: definition.to_string(),
        })
        .unwrap();
    assert!(matches!(reply, CoreReply::AppImport { app, .. } if app.id == "workspace-pas-v2"));
}

#[test]
fn storage_change_recalculates_source_metadata_bindings() {
    let temp = TempDir::new().unwrap();
    let folder = TempDir::new().unwrap();
    fs::write(folder.path().join("one.json"), "{}").unwrap();
    let host = Arc::new(FakeHost::default());
    host.choose(Some(folder.path().to_path_buf()));
    let registry = Arc::new(FakeRegistryClient::default());
    let definition = json!({
        "id":"metadata-storage", "name":"메타 시험", "requires":{"blocks":6,"modules":{"storage":1,"files":1}},
        "permissions":[{"module":"files","id":"docs","access":"read","label":"파일"}], "state":{},
        "storage":{"entries":[{"id":"path","key":"workspaces/{workspace_id}/path","kind":"json","schema":{"type":"string"},"default":"one.json","label":"경로","presentation":"hidden"}]},
        "sources":{"file":{"kind":"file","permission":"docs","path":{"expr":"$storage.path = 'none' ? null : $storage.path"}}},
        "ui":{"type":"text","value":{"expr":"$data_meta.file.updated_at"}}
    }).to_string();
    let core = open_core_with_client(temp.path(), vec![definition], &host, registry.clone());
    let (workspace, desktop) = active_ids(&core);
    let window = open_window(&core, &desktop, "metadata-storage");
    pick_folder(&core, &window);
    mark_connected(&core);
    mark_layout_synced(&core);
    let (sender, receiver) = mpsc::channel();
    core.subscribe(Box::new(move |event| {
        let _ = sender.send(event.clone());
    }));
    core.handle(CoreRequest::DataAttach {
        window_id: window.clone(),
        dormant: vec![],
    })
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut received_time = false;
    while Instant::now() < deadline {
        if let Ok(CoreEvent::DataUpdate { view, .. }) =
            receiver.recv_timeout(Duration::from_millis(100))
        {
            if matches!(view.values.get("/ui/value"), Some(BindingValue::Ready { value, .. }) if value.is_string())
            {
                received_time = true;
                break;
            }
        }
    }
    assert!(received_time, "원천의 수신 시각을 받지 못했습니다");
    while receiver.try_recv().is_ok() {}
    *registry.storage_value.lock().unwrap() = Some((json!("none"), "changed".into()));
    crate::registry_events::apply_event(
        &core.inner,
        0,
        DeviceEvent::StorageChanged {
            app_id: "metadata-storage".into(),
            changed: kaleidoscope_contract::app_storage::StorageChanged {
                bucket_id: "bucket".into(),
                item: kaleidoscope_contract::app_storage::StorageItemMeta {
                    entry_id: "path".into(),
                    key: format!("workspaces/{workspace}/path"),
                    kind: kaleidoscope_contract::app_storage::StorageKind::Json,
                    revision: Some("changed".into()),
                    exists: true,
                },
            },
        },
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut cleared = false;
    while Instant::now() < deadline {
        if let Ok(CoreEvent::DataUpdate { view, .. }) =
            receiver.recv_timeout(Duration::from_millis(100))
        {
            if matches!(view.values.get("/ui/value"), Some(BindingValue::Ready { value, .. }) if value.is_null())
            {
                cleared = true;
                break;
            }
        }
    }
    assert!(
        cleared,
        "원천이 꺼졌을 때 수신 시각이 초기화되지 않았습니다"
    );
}

#[test]
fn folder_and_file_sources_must_protect_data_dir() {
    use kaleidoscope_contract::data::SourceFormat;
    use kaleidoscope_data::SourcePlan;
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("sandbox");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("readme.json"), "{}").unwrap();
    let host = Arc::new(FakeHost::default());
    host.choose(Some(root.clone()));
    let core = open_core(&root.join("private-data"), vec![definition()], &host);
    fs::write(root.join("private-data/link.json"), "{}").unwrap();
    let (_, desktop) = active_ids(&core);
    let window = open_window(&core, &desktop, "data-app");
    let unselected_plan = SourcePlan::Folder {
        permission: "docs".into(),
        dir: String::new(),
        recursive: false,
        extensions: vec![],
    };
    assert!(matches!(
        crate::data_sources::fetch(&core.inner, &window, &unselected_plan, SourceFormat::Json),
        Err(crate::connections::RequestError::Core(error))
            if error.id.as_deref() == Some("FILE_ACCESS_FOLDER_NOT_CHOSEN")
    ));
    pick_folder(&core, &window);
    for recursive in [false, true] {
        let plan = SourcePlan::Folder {
            permission: "docs".into(),
            dir: String::new(),
            recursive,
            extensions: vec![],
        };
        let entries =
            crate::data_sources::fetch(&core.inner, &window, &plan, SourceFormat::Json).unwrap();
        let paths = entries
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| entry["path"].as_str().unwrap())
            .collect::<Vec<_>>();
        assert!(paths.contains(&"readme.json"));
        assert!(!paths.iter().any(|path| path.starts_with("private-data")));
    }
    let plan = SourcePlan::File {
        permission: "docs".into(),
        path: "private-data/link.json".into(),
        format: SourceFormat::Json,
    };
    assert!(
        matches!(crate::data_sources::fetch(&core.inner, &window, &plan, SourceFormat::Json), Err(crate::connections::RequestError::Core(error)) if error.code == ErrorCode::PermissionDenied)
    );
}

mod liveness_tests;
mod rate_limit_tests;
mod paging_tests;
mod read_tests;
mod write_refresh_tests;

#[test]
fn action_modifiers_are_available_in_expressions_with_false_defaults() {
    let temp = TempDir::new().unwrap();
    let definition = json!({
        "id":"modifier-test", "name":"수정 키", "requires":{"blocks":4,"modules":{}},
        "permissions":[], "state":{"result":null},
        "ui":{"type":"button","label":"선택", "on_click":[{"set_state":"result","value":{"expr":"$modifiers"}}]}
    }).to_string();
    let host = Arc::new(FakeHost::default());
    let core = open_core(temp.path(), vec![definition], &host);
    let (_, desktop) = active_ids(&core);
    let window = open_window(&core, &desktop, "modifier-test");
    core.handle(CoreRequest::DataAttach {
        window_id: window.clone(),
        dormant: vec![],
    })
    .unwrap();
    for (modifiers, expected) in [
        (
            Some(kaleidoscope_contract::client::EventModifiers {
                shift: true,
                alt: false,
                ctrl: true,
                meta: false,
            }),
            json!({"shift":true,"alt":false,"ctrl":true,"meta":false}),
        ),
        (
            None,
            json!({"shift":false,"alt":false,"ctrl":false,"meta":false}),
        ),
    ] {
        core.handle(CoreRequest::DataAct {
            window_id: window.clone(),
            pointer: "/ui/on_click".into(),
            event: Value::Null,
            item: Value::Null,
            modifiers,
        })
        .unwrap();
        assert_eq!(snapshot(&core).shared.windows[0].state["result"], expected);
    }
}

mod saved_first_tests;
