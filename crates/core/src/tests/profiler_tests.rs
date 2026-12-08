use super::*;
use kaleidoscope_contract::data::{BindingValue, HttpMethod};
use kaleidoscope_contract::registry::ConnectionAccept;

fn benchmark_definition() -> String {
    let mut children: Vec<Value> = (0..24).map(|index| json!({"type":"text","value":{"expr":if index < 2 {"$state.active_tab"} else {"$state.other"}}})).collect();
    let steps: Vec<_> = ["a", "b", "c", "d"]
        .into_iter()
        .map(|key| json!({"set_state":key,"value":{"expr":"$state.active_tab + 1"}}))
        .collect();
    children.push(json!({"type":"button","label":"실행","on_click":steps}));
    json!({"id":"speed-test","name":"속도 시험","requires":{"blocks":4,"modules":{}},"state":{"active_tab":0,"other":1,"a":0,"b":0,"c":0,"d":0},"ui":{"type":"stack","direction":"column","children":children}}).to_string()
}

#[test]
fn profiler_builtin_app_renders_metrics_and_supports_share_view() {
    let dir = TempDir::new().unwrap();
    let core = open_core(dir.path(), vec![], &Arc::new(FakeHost::default()));
    let (workspace, desktop) = active_ids(&core);
    let profiler = open_window(&core, &desktop, "profiler");
    let definition = snapshot(&core)
        .shared
        .app_versions
        .iter()
        .cloned()
        .find(|version| version.app_id == "profiler")
        .unwrap()
        .definition;
    let migrated = kaleidoscope_contract::migrate_window_state(
        &definition,
        &BTreeMap::from([
            ("tab".into(), json!(4)),
            ("category".into(), json!("data.view")),
        ]),
    );
    assert_eq!(migrated["profiler_tab"], json!(0));
    assert_eq!(migrated["category"], json!("data.view"));
    assert!(!migrated.contains_key("tab"));
    let calculator = open_window(&core, &desktop, "calculator");
    core.handle(CoreRequest::ProfilerReport {
        inputs: vec![kaleidoscope_contract::UiInputSample {
            event: "input".into(),
            target: "textarea".into(),
            app_id: Some("workspace-pas".into()),
            responding: false,
            wait_ms: 1.0,
            processing_ms: 2.0,
            paint_ms: 3.0,
        }],
        frames: vec![],
    })
    .unwrap();
    core.handle(CoreRequest::DataAttach {
        window_id: calculator.clone(),
        dormant: vec![],
    })
    .unwrap();
    core.handle(CoreRequest::DataAct {
        window_id: calculator.clone(),
        pointer: "/ui/children/1/on_press".into(),
        event: json!("1"),
        item: Value::Null,
        modifiers: None,
    })
    .unwrap();
    let mut calc_state = snapshot(&core)
        .shared
        .windows
        .into_iter()
        .find(|w| w.id == calculator)
        .unwrap()
        .state;
    calc_state.get_mut("calc").unwrap()["display"] = json!("2");
    core.handle(CoreRequest::WindowSetState {
        window_id: calculator,
        state: calc_state,
    })
    .unwrap();
    core.handle(CoreRequest::DataAttach {
        window_id: profiler.clone(),
        dormant: vec![],
    })
    .unwrap();
    core.handle(CoreRequest::DataAct {
        window_id: profiler.clone(),
        pointer: "/ui/children/0/children/0/child/end/0/on_click".into(),
        event: Value::Null,
        item: Value::Null,
        modifiers: None,
    })
    .unwrap();
    let reply = crate::connections::request(
        &core.inner,
        &profiler,
        "core_profiler",
        HttpMethod::Get,
        "/snapshot",
        BTreeMap::new(),
        None,
        ConnectionAccept::Json,
    )
    .unwrap()
    .json
    .unwrap();
    assert!(reply["summary"]["total_spans"].as_u64().unwrap() > 0);
    let filtered = crate::connections::request(
        &core.inner,
        &profiler,
        "core_profiler",
        HttpMethod::Get,
        "/snapshot",
        BTreeMap::from([("category".into(), "data.view".into())]),
        None,
        ConnectionAccept::Json,
    )
    .unwrap()
    .json
    .unwrap();
    for key in ["recent_spans", "slowest_spans", "categories"] {
        let rows = filtered[key].as_array().unwrap();
        assert!(!rows.is_empty());
        assert!(rows.iter().all(|row| row["category"] == "data.view"));
    }
    for key in [
        "metrics",
        "categories",
        "apps",
        "slowest_spans",
        "slowest_bindings",
        "recent_spans",
    ] {
        assert!(!reply[key].as_array().unwrap().is_empty(), "{key}");
    }
    assert!(
        matches!(crate::data_runtime::binding_value(&core.inner, &profiler, "/ui/children/1/items"), Some(BindingValue::Ready { value, .. }) if value.as_array().is_some_and(|items| items.len() == 4))
    );
    for pointer in [
        "/ui/children/2/tabs/0/child/rows",
        "/ui/children/2/tabs/1/child/children/0/series",
        "/ui/children/2/tabs/1/child/children/1/children/0/rows",
        "/ui/children/2/tabs/1/child/children/1/children/1/rows",
        "/ui/children/2/tabs/2/child/rows",
        "/ui/children/2/tabs/3/child/rows",
        "/ui/children/2/tabs/4/child/rows",
        "/ui/children/2/tabs/5/child/rows",
    ] {
        assert!(
            matches!(crate::data_runtime::binding_value(&core.inner, &profiler, pointer), Some(BindingValue::Ready { value, .. }) if value.as_array().is_some_and(|rows| !rows.is_empty()) || value.is_object()),
            "{pointer}"
        );
    }
    let text = format!("평균 명령 응답 {} ms", reply["summary"]["avg_command_ms"]);
    core.handle(CoreRequest::ShareSet {
        window_id: profiler.clone(),
        on: true,
    })
    .unwrap();
    core.handle(CoreRequest::ShareView {
        window_id: profiler.clone(),
        view: kaleidoscope_contract::VisibleView {
            text: text.clone(),
            visual: false,
            occluded: false,
            image_base64: None,
            bounds: Rect {
                x: 0,
                y: 0,
                width: 900,
                height: 620,
            },
        },
    })
    .unwrap();
    let (share, _) = crate::share::prepare_text(&core.inner, &workspace, "conv-1").unwrap();
    assert!(
        share.contains("<kaleidoscope-share>")
            && share.contains("프로파일러")
            && share.contains(&text)
    );
    core.flush_storage().unwrap();
    core.handle(CoreRequest::DataAct {
        window_id: profiler.clone(),
        pointer: "/ui/children/0/children/0/child/end/2/on_click".into(),
        event: Value::Null,
        item: Value::Null,
        modifiers: None,
    })
    .unwrap();
    let cleared = crate::connections::request(
        &core.inner,
        &profiler,
        "core_profiler",
        HttpMethod::Get,
        "/snapshot",
        BTreeMap::new(),
        None,
        ConnectionAccept::Json,
    )
    .unwrap()
    .json
    .unwrap();
    assert_eq!(cleared["summary"]["total_spans"], 0);
    assert!(cleared["recent_spans"].as_array().unwrap().is_empty());
}

#[test]
fn app_statistics_exclude_network_and_ui_frame_spans() {
    let profiler = crate::profiler::Profiler::default();
    profiler.span("command", "send", "workspace-pas", "작업 PAS", 5.0, 0, 0, "");
    profiler.span("network", "conversation.send", "workspace-pas", "작업 PAS", 40.0, 0, 0, "");
    profiler.span("ui.frame", "event handler", "workspace-pas", "작업 PAS", 70.0, 0, 0, "");
    profiler.span("ui.frame", "렌더링", "", "", 80.0, 0, 0, "");

    let apps = profiler.snapshot("all")["apps"].as_array().unwrap().clone();

    assert_eq!(apps.len(), 1);
    assert_eq!(apps[0]["app_id"], "workspace-pas");
    assert_eq!(apps[0]["calls"], 1);
    assert_eq!(apps[0]["total_ms"], json!(5.0));
}

#[test]
fn snapshot_filters_visible_statistics_and_rounds_numbers() {
    let profiler = crate::profiler::Profiler::default();
    profiler.span("command", "시작", "", "", 1.2345, 0, 0, "");
    profiler.span("data.view", "계산", "sample", "견본", 2.3456, 2, 3, "");
    profiler.span("data.view", "계산", "", "", 4.5678, 0, 0, "");
    profiler.span("storage.flush", "저장", "", "", 6.7894, 0, 0, "");

    let all = profiler.snapshot("all");
    assert_eq!(all["metrics"][0]["label"], "평균 명령 응답");
    assert_eq!(all["summary"]["avg_command_ms"], json!(1.23));
    assert_eq!(all["metrics"][1]["subtext"], "기록 4건");

    let filtered = profiler.snapshot("data.view");
    assert_eq!(filtered["categories"].as_array().unwrap().len(), 1);
    assert_eq!(filtered["categories"][0]["category"], "data.view");
    assert_eq!(filtered["categories"][0]["avg_ms"], json!(3.46));
    assert_eq!(filtered["categories"][0]["p95_ms"], json!(4.57));
    assert_eq!(filtered["categories"][0]["total_ms"], json!(6.91));
    assert_eq!(filtered["chart_series"][0]["points"][0]["x"], "화면 계산");
    assert_eq!(filtered["chart_series"][0]["points"][0]["y"], json!(3.46));
    assert_eq!(filtered["summary"]["avg_command_ms"], json!(3.46));
    assert_eq!(filtered["summary"]["max_command_ms"], json!(4.57));
    assert_eq!(filtered["metrics"][0]["label"], "화면 계산 평균");
    assert_eq!(filtered["metrics"][1]["subtext"], "화면 계산 2건");
    let apps = filtered["apps"].as_array().unwrap();
    assert_eq!(apps.len(), 2);
    let core = apps.iter().find(|app| app["app_id"] == "core").unwrap();
    assert_eq!(core["app_name"], "코어 공통");
    assert_eq!(core["avg_ms"], json!(4.57));
    assert_eq!(filtered["recent_spans"][0]["duration_ms"], json!(4.57));

    let only_storage = crate::profiler::Profiler::default();
    only_storage.span("storage.flush", "저장", "", "", 6.7894, 0, 0, "");
    let fallback = only_storage.snapshot("all");
    assert_eq!(fallback["summary"]["avg_command_ms"], json!(6.79));
    let storage = only_storage.snapshot("storage.flush");
    assert_eq!(storage["apps"][0]["app_name"], "코어 공통");
    assert_eq!(storage["metrics"][1]["subtext"], "디스크 플러시 1건");
}

#[test]
fn ui_timing_samples_feed_input_groups_targets_and_long_frame_spans() {
    use kaleidoscope_contract::{UiFrameSample, UiInputSample};

    let profiler = crate::profiler::Profiler::default();
    profiler.report(
        vec![
            UiInputSample {
                event: "input".into(),
                target: "textarea".into(),
                app_id: Some("workspace-pas".into()),
                responding: true,
                wait_ms: 3.0,
                processing_ms: 4.0,
                paint_ms: 5.0,
            },
            UiInputSample {
                event: "input".into(),
                target: "textarea".into(),
                app_id: Some("workspace-pas".into()),
                responding: true,
                wait_ms: 7.0,
                processing_ms: 6.0,
                paint_ms: 9.0,
            },
            UiInputSample {
                event: "compositionupdate".into(),
                target: "textarea".into(),
                app_id: Some("workspace-pas".into()),
                responding: false,
                wait_ms: 2.0,
                processing_ms: 3.0,
                paint_ms: 4.0,
            },
            UiInputSample {
                event: "input".into(),
                target: "DIV".into(),
                app_id: Some("profiler".into()),
                responding: false,
                wait_ms: 99.0,
                processing_ms: 99.0,
                paint_ms: 99.0,
            },
        ],
        vec![UiFrameSample {
            ms: 61.0,
            blocking_ms: 21.0,
            script_ms: 28.0,
            forced_layout_ms: 6.0,
            render_ms: 12.0,
            top_script: Some("event handler".into()),
            input: true,
        }],
    );

    let snapshot = profiler.snapshot("all");
    let inputs = snapshot["inputs"].as_array().unwrap();
    assert_eq!(inputs.len(), 2);
    let input = inputs.iter().find(|row| row["event"] == "input").unwrap();
    assert_eq!(input["state_label"], "답하는 중");
    assert_eq!(input["calls"], 2);
    assert_eq!(input["wait_avg_ms"], json!(5.0));
    assert_eq!(input["wait_p95_ms"], json!(7.0));
    assert_eq!(input["total_max_ms"], json!(22.0));
    assert_eq!(inputs[0]["event"], "input");
    let targets = snapshot["targets"].as_array().unwrap();
    assert_eq!(targets[0]["target"], "event handler");
    assert_eq!(targets[0]["calls"], 1);
    assert_eq!(snapshot["summary"]["avg_command_ms"], json!(0.0));
    let frame = snapshot["recent_spans"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["category"] == "ui.frame")
        .unwrap();
    assert_eq!(frame["target"], "event handler");
    assert_eq!(frame["duration_ms"], json!(61.0));
    assert!(frame["detail"].as_str().unwrap().contains("입력 포함"));
}

#[test]
fn profiler_report_request_records_samples_without_recording_its_own_command_span() {
    use kaleidoscope_contract::{UiFrameSample, UiInputSample};

    let dir = TempDir::new().unwrap();
    let core = open_core(dir.path(), vec![], &Arc::new(FakeHost::default()));
    let command_count = core.inner.profiler.snapshot("all")["recent_spans"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["category"] == "command")
        .count();
    let reply = core
        .handle(CoreRequest::ProfilerReport {
            inputs: vec![UiInputSample {
                event: "compositionupdate".into(),
                target: "textarea".into(),
                app_id: Some("workspace-pas".into()),
                responding: false,
                wait_ms: 1.0,
                processing_ms: 2.0,
                paint_ms: 3.0,
            }],
            frames: vec![UiFrameSample {
                ms: 51.0,
                blocking_ms: 11.0,
                script_ms: 22.0,
                forced_layout_ms: 4.0,
                render_ms: 9.0,
                top_script: None,
                input: false,
            }],
        })
        .unwrap();
    assert!(matches!(reply, CoreReply::ProfilerReport {}));
    let snapshot = core.inner.profiler.snapshot("all");
    let command_count_after = snapshot["recent_spans"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["category"] == "command")
        .count();
    assert_eq!(command_count_after, command_count);
    assert_eq!(snapshot["inputs"][0]["event"], "compositionupdate");
    let frames: Vec<_> = snapshot["recent_spans"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["category"] == "ui.frame")
        .collect();
    assert_eq!(frames.len(), 1);
    assert_eq!(frames[0]["target"], "렌더링");
}

#[test]
fn profiler_bounds_inputs_and_spans_and_clear_resets_them() {
    use kaleidoscope_contract::UiInputSample;

    let profiler = crate::profiler::Profiler::default();
    for index in 0..1_005 {
        profiler.span("command", "state.get", "", "", index as f64, 0, 0, "");
    }
    for index in 0..301 {
        profiler.report(
            vec![UiInputSample {
                event: "input".into(),
                target: "textarea".into(),
                app_id: Some("workspace-pas".into()),
                responding: false,
                wait_ms: index as f64,
                processing_ms: 0.0,
                paint_ms: 0.0,
            }],
            vec![],
        );
    }

    let snapshot = profiler.snapshot("all");
    assert_eq!(snapshot["summary"]["total_spans"], 1_000);
    assert_eq!(snapshot["recent_spans"].as_array().unwrap().len(), 100);
    assert_eq!(snapshot["inputs"][0]["calls"], 300);
    assert_eq!(snapshot["inputs"][0]["total_max_ms"], json!(300.0));

    profiler.clear();
    let cleared = profiler.snapshot("all");
    assert_eq!(cleared["summary"]["total_spans"], 0);
    assert!(cleared["inputs"].as_array().unwrap().is_empty());
}

#[test]
fn profiler_distinguishes_unsupported_method_from_unknown_path() {
    let dir = TempDir::new().unwrap();
    let core = open_core(dir.path(), vec![], &Arc::new(FakeHost::default()));

    let method_error = crate::profiler::request(
        &core.inner,
        HttpMethod::Get,
        "/clear",
        &BTreeMap::new(),
        None,
    )
    .unwrap_err();
    assert_eq!(
        method_error.id.as_deref(),
        Some("DATA_PROFILER_METHOD_NOT_ALLOWED")
    );
    assert_eq!(method_error.code, ErrorCode::InvalidRequest);
    assert!(method_error.message.contains("GET"));
    assert!(method_error.message.contains("/clear"));

    let path_error = crate::profiler::request(
        &core.inner,
        HttpMethod::Post,
        "/unknown",
        &BTreeMap::new(),
        None,
    )
    .unwrap_err();
    assert_eq!(
        path_error.id.as_deref(),
        Some("DATA_PROFILER_ROUTE_NOT_FOUND")
    );
    assert_eq!(path_error.code, ErrorCode::InvalidRequest);
}

#[test]
fn identical_binding_expressions_are_aggregated_with_first_pointer() {
    let profiler = crate::profiler::Profiler::default();
    profiler.binding("sample", "견본", "/first", "$state.value", Some(1.234));
    profiler.binding("sample", "견본", "/second", "$state.value", Some(3.452));
    profiler.binding("sample", "견본", "/third", "$state.value", None);
    profiler.binding("sample", "견본", "/fourth", "$state.other", Some(0.123));
    profiler.binding("sample", "견본", "/fourth", "$state.other", None);
    profiler.binding("other", "다른 앱", "/first", "$state.value", Some(0.456));

    let snapshot = profiler.snapshot("all");
    assert_eq!(snapshot["summary"]["binding_skip_ratio_pct"], json!(33.33));
    let bindings = snapshot["slowest_bindings"].as_array().unwrap();
    assert_eq!(bindings.len(), 3);
    let row = bindings
        .iter()
        .find(|row| row["key"] == "sample:$state.value")
        .unwrap();
    assert_eq!(row["binding"], "/first");
    assert_eq!(row["calls"], 2);
    assert_eq!(row["skipped_calls"], 1);
    assert_eq!(row["avg_ms"], json!(2.34));
    assert_eq!(row["max_ms"], json!(3.45));
    assert_eq!(row["total_ms"], json!(4.69));
}

#[test]
fn action_preserves_completed_state_when_later_step_fails() {
    let dir = TempDir::new().unwrap();
    let def = json!({"id":"failure-test","name":"실패 시험","requires":{"blocks":4,"modules":{}},"state":{"first":0,"second":0},"ui":{"type":"button","label":"실행","on_click":[{"set_state":"first","value":1},{"set_state":"second","value":{"expr":"$error('중단')"}}]}}).to_string();
    let core = open_core(dir.path(), vec![def], &Arc::new(FakeHost::default()));
    let (_, desktop) = active_ids(&core);
    let window = open_window(&core, &desktop, "failure-test");
    core.handle(CoreRequest::DataAttach {
        window_id: window.clone(),
        dormant: vec![],
    })
    .unwrap();
    let error = core
        .handle(CoreRequest::DataAct {
            window_id: window.clone(),
            pointer: "/ui/on_click".into(),
            event: Value::Null,
            item: Value::Null,
            modifiers: None,
        })
        .unwrap_err();
    assert_eq!(error.id.as_deref(), Some("DATA_ACT_STEP_INVALID"));
    assert_eq!(error.code, ErrorCode::InvalidRequest);
    assert!(error.message.contains("/ui/on_click"));
    assert!(error.message.contains("중단"), "{}", error.message);
    let state = snapshot(&core)
        .shared
        .windows
        .into_iter()
        .find(|w| w.id == window)
        .unwrap()
        .state;
    assert_eq!(state["first"], 1);
    assert_eq!(state["second"], 0);
}

#[test]
fn responsiveness_benchmark_compares_legacy_and_optimized_paths() {
    let definition = benchmark_definition();
    let app = kaleidoscope_contract::validate::parse_app_definition(&definition).unwrap();
    let compiled = kaleidoscope_data::CompiledApp::compile(&app);
    let legacy_dir = TempDir::new().unwrap();
    let legacy = open_core(
        legacy_dir.path(),
        vec![definition.clone()],
        &Arc::new(FakeHost::default()),
    );
    let (_, desktop) = active_ids(&legacy);
    let legacy_id = open_window(&legacy, &desktop, "speed-test");
    let mut values = app.state.clone();
    let started = Instant::now();
    for iteration in 0..70 {
        if iteration < 30 {
            values.insert("active_tab".into(), json!(iteration));
        } else {
            let key = ["a", "b", "c", "d"][(iteration - 30) % 4];
            values.insert(key.into(), json!(30.0));
        }
        let mut state = legacy.inner.state.lock().unwrap();
        crate::state_commands::handle(
            &mut state,
            CoreRequest::WindowSetState {
                window_id: legacy_id.clone(),
                state: values.clone(),
            },
        )
        .unwrap();
        crate::storage::save_state(&legacy.inner.data_dir, &state.shared, &state.device).unwrap();
        crate::sync_state::save(&legacy.inner.data_dir, &state.sync).unwrap();
        let _ = compiled.evaluate_with_data_meta(
            &values,
            &BTreeMap::new(),
            &BTreeMap::new(),
            &BTreeMap::new(),
            &BTreeMap::new(),
            &BTreeMap::new(),
            None,
        );
    }
    let legacy_ms = started.elapsed().as_secs_f64() * 1000.0;
    let dir = TempDir::new().unwrap();
    let core = open_core(dir.path(), vec![definition], &Arc::new(FakeHost::default()));
    let (_, desktop) = active_ids(&core);
    let window = open_window(&core, &desktop, "speed-test");
    core.handle(CoreRequest::DataAttach {
        window_id: window.clone(),
        dormant: vec![],
    })
    .unwrap();
    let mut values = app.state.clone();
    let started = Instant::now();
    for iteration in 0..30 {
        values.insert("active_tab".into(), json!(iteration));
        core.handle(CoreRequest::WindowSetState {
            window_id: window.clone(),
            state: values.clone(),
        })
        .unwrap();
    }
    for _ in 0..10 {
        core.handle(CoreRequest::DataAct {
            window_id: window.clone(),
            pointer: "/ui/children/24/on_click".into(),
            event: Value::Null,
            item: Value::Null,
            modifiers: None,
        })
        .unwrap();
    }
    core.flush_storage().unwrap();
    let optimized_ms = started.elapsed().as_secs_f64() * 1000.0;
    let stored = crate::storage::load_shared(dir.path()).unwrap();
    let actual = snapshot(&core).shared;
    let legacy_state = snapshot(&legacy)
        .shared
        .windows
        .into_iter()
        .find(|window| window.id == legacy_id)
        .unwrap()
        .state;
    assert_eq!(
        stored
            .windows
            .iter()
            .find(|w| w.id == window)
            .unwrap()
            .state,
        actual
            .windows
            .iter()
            .find(|w| w.id == window)
            .unwrap()
            .state
    );
    assert_eq!(
        stored
            .windows
            .iter()
            .find(|w| w.id == window)
            .unwrap()
            .state,
        legacy_state
    );
    let summary = core.inner.profiler.snapshot("all")["summary"].clone();
    println!("개선 전 {legacy_ms:.3} ms, 회당 {:.3} ms; 개선 후 {optimized_ms:.3} ms, 회당 {:.3} ms; 향상 {:.2}배; 생략 {}, 저장 병합 {}, 액션 병합 {}", legacy_ms / 40.0, optimized_ms / 40.0, legacy_ms / optimized_ms, summary["skipped_bindings"], summary["coalesced_disk_writes"], summary["batched_action_steps"]);
    assert!(summary["skipped_bindings"].as_u64().unwrap() > 0);
    assert!(summary["coalesced_disk_writes"].as_u64().unwrap() > 0);
    assert_eq!(summary["batched_action_steps"], 30);
    assert!(
        optimized_ms < legacy_ms,
        "개선 전 {legacy_ms:.3} ms, 개선 후 {optimized_ms:.3} ms"
    );
}

#[test]
fn deferred_save_and_immediate_change_keep_latest_state() {
    let dir = TempDir::new().unwrap();
    let core = open_core(
        dir.path(),
        vec![benchmark_definition()],
        &Arc::new(FakeHost::default()),
    );
    let (_, desktop) = active_ids(&core);
    let window = open_window(&core, &desktop, "speed-test");
    let mut values = snapshot(&core)
        .shared
        .windows
        .into_iter()
        .find(|w| w.id == window)
        .unwrap()
        .state;
    values.insert("active_tab".into(), json!(7));
    core.handle(CoreRequest::WindowSetState {
        window_id: window.clone(),
        state: values,
    })
    .unwrap();
    let second = open_window(&core, &desktop, "calculator");
    let stored = crate::storage::load_shared(dir.path()).unwrap();
    assert_eq!(
        stored
            .windows
            .iter()
            .find(|w| w.id == window)
            .unwrap()
            .state["active_tab"],
        7
    );
    assert!(stored.windows.iter().any(|w| w.id == second));
    drop(core);
    let stored = crate::storage::load_shared(dir.path()).unwrap();
    assert!(stored.windows.iter().any(|w| w.id == second));
}
