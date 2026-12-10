use kaleidoscope_contract::{data::BindingValue, AppDefinition};
use kaleidoscope_data::{CompiledApp, SourcePlan};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    hint::black_box,
    time::Instant,
};

fn definitions() -> Vec<AppDefinition> {
    if let Ok(path) = env::var("KS_PERF_DEFS") {
        let value: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        let entries = value
            .as_array()
            .or_else(|| value.get("app_versions").and_then(Value::as_array))
            .expect("정의 배열 또는 앱 판 목록");
        let mut latest = BTreeMap::new();
        for entry in entries {
            let definition: AppDefinition =
                serde_json::from_value(entry.get("definition").unwrap_or(entry).clone()).unwrap();
            let version = entry.get("version").and_then(Value::as_u64).unwrap_or(0);
            let previous = latest
                .entry(definition.id.clone())
                .or_insert_with(|| (version, definition.clone()));
            if version > previous.0 {
                *previous = (version, definition);
            }
        }
        latest
            .into_values()
            .map(|(_, definition)| definition)
            .collect()
    } else {
        fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../../apps"))
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| {
                entry
                    .path()
                    .extension()
                    .is_some_and(|extension| extension == "json")
            })
            .map(|entry| serde_json::from_slice(&fs::read(entry.path()).unwrap()).unwrap())
            .collect()
    }
}

fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(f64::total_cmp);
    values[values.len() / 2]
}

fn measure(mut run: impl FnMut() -> usize) -> (f64, usize) {
    let mut times = Vec::new();
    let mut failures = 0;
    for _ in 0..5 {
        let start = Instant::now();
        failures = black_box(run());
        times.push(start.elapsed().as_secs_f64() * 1000.0);
    }
    (median(times), failures)
}

#[test]
#[ignore]
fn perf_probe() {
    let selected = env::var("KS_PERF_APP").ok();
    let rows = env::var("KS_PERF_ROWS").unwrap_or_else(|_| "200,1000".into());
    let rows: Vec<usize> = rows
        .split(',')
        .map(|value| value.trim().parse().unwrap())
        .collect();
    let definitions: Vec<_> = definitions()
        .into_iter()
        .filter(|definition| selected.as_ref().is_none_or(|id| &definition.id == id))
        .collect();
    for definition in definitions {
        let (compile_ms, _) = measure(|| {
            black_box(CompiledApp::compile(&definition));
            0
        });
        let app = CompiledApp::compile(&definition);
        for &count in &rows {
            let entries: Vec<Value> = (0..count).map(|index| json!({"id":index,"key":index.to_string(),"title":"sample row","name":"sample","value":index,"status":"ready"})).collect();
            let data: BTreeMap<String, Value> = definition
                .sources
                .keys()
                .map(|name| {
                    (
                        name.clone(),
                        json!({"items":entries,"data":entries,"results":entries,"count":count}),
                    )
                })
                .collect();
            let empty = BTreeMap::new();
            let plans = |skip_first: bool| {
                app.source_order()
                    .iter()
                    .skip(usize::from(skip_first))
                    .map(|name| {
                        app.plan_source_with_apps(
                            name,
                            &definition.state,
                            &data,
                            &empty,
                            &empty,
                            None,
                        )
                    })
                    .filter(|plan| {
                        matches!(plan, SourcePlan::Invalid(_) | SourcePlan::StoreInvalid(_))
                    })
                    .count()
            };
            let evaluate = || {
                let result = app.evaluate_profiled_visible(
                    &definition.state,
                    &data,
                    &empty,
                    &empty,
                    &empty,
                    None,
                    &BTreeMap::new(),
                    None,
                    &BTreeMap::new(),
                    &BTreeSet::new(),
                    &mut |_, _| {},
                );
                result
                    .values
                    .values()
                    .filter(|value| matches!(value, BindingValue::Failed { .. }))
                    .count()
            };
            let (plan_ms, plan_failed) = measure(|| plans(false));
            let (view_ms, view_failed) = measure(evaluate);
            let (complete_ms, complete_failed) = measure(|| plans(true) + evaluate());
            println!("app={} rows={} sources={} compile_ms={compile_ms:.3} plan_ms={plan_ms:.3} plan_failed={plan_failed} view_ms={view_ms:.3} view_failed={view_failed} complete_ms={complete_ms:.3} complete_failed={complete_failed}", definition.id, count, app.source_order().len());
        }
    }
}
