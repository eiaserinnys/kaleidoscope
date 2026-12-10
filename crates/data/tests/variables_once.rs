use kaleidoscope_contract::{data::BindingValue, AppDefinition};
use kaleidoscope_data::{CompiledApp, SourcePlan};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

fn definition(sources: Value, ui: Value) -> AppDefinition {
    serde_json::from_value(json!({
        "id":"sample", "name":"Sample", "requires":{"blocks":4,"modules":{"connection":1}},
        "sources":sources, "ui":ui
    }))
    .unwrap()
}

#[test]
fn source_plans_keep_data_reference_forms_and_data_independent_results() {
    let app = CompiledApp::compile(&definition(
        json!({
            "dot":{"kind":"request","permission":"api","path":{"expr":"'/items/' & $data.a.id"},"query":{"id":{"expr":"$data.a.id"}}},
            "lookup":{"kind":"request","permission":"api","path":{"expr":"'/items/' & $lookup($data, 'a').id"},"query":{"id":{"expr":"$lookup($data, 'a').id"}}},
            "alias":{"kind":"request","permission":"api","path":{"expr":"($d := $data; '/items/' & $d.a.id)"},"query":{"id":{"expr":"($d := $data; $d.a.id)"}}},
            "independent":{"kind":"request","permission":"api","path":{"expr":"'/items/' & $state.id"},"query":{"id":{"state":"id"}}}
        }),
        json!({"type":"text","value":"sample"}),
    ));
    let state = BTreeMap::from([("id".into(), json!("42"))]);
    let data = BTreeMap::from([("a".into(), json!({"id":"42"}))]);
    let empty = BTreeMap::new();
    let expected = SourcePlan::Request {
        permission: "api".into(),
        path: "/items/42".into(),
        query: BTreeMap::from([("id".into(), "42".into())]),
    };
    for name in ["dot", "lookup", "alias", "independent"] {
        assert_eq!(
            app.plan_source_with_data_and_storage(name, &state, &data, &empty, &empty),
            expected,
            "{name}"
        );
    }
    assert_eq!(
        app.plan_source_with_data_and_storage("independent", &state, &empty, &empty, &empty),
        expected
    );
}

#[test]
fn visible_evaluation_preserves_nested_when_values_and_counts() {
    let app = CompiledApp::compile(&definition(
        json!({}),
        json!({
            "type":"stack", "direction":"column", "children":[
                {"type":"when", "value":{"expr":"$state.outer"}, "child":
                    {"type":"when", "value":{"expr":"$state.middle"}, "child":
                        {"type":"when", "value":{"expr":"$state.inner"}, "child":
                            {"type":"text", "value":{"expr":"$state.message"}}}}},
                {"type":"when", "value":{"expr":"false"}, "child":{"type":"text", "value":{"expr":"'hidden'"}}}
            ]
        }),
    ));
    let state = BTreeMap::from([
        ("outer".into(), json!(true)),
        ("middle".into(), json!(true)),
        ("inner".into(), json!(true)),
        ("message".into(), json!("visible")),
    ]);
    let empty = BTreeMap::new();
    let mut observed = 0;
    let result = app.evaluate_profiled_visible(
        &state,
        &empty,
        &empty,
        &empty,
        &empty,
        None,
        &BTreeMap::new(),
        None,
        &BTreeMap::new(),
        &BTreeSet::new(),
        &mut |_, _| observed += 1,
    );
    let target = "/ui/children/0/child/child/child/value";
    assert!(
        matches!(&result.values[target], BindingValue::Ready { value, .. } if value == "visible")
    );
    assert_eq!(result.computed.len(), 5);
    assert_eq!(observed, 5);
    assert_eq!(app.binding_dependencies().len() - result.computed.len(), 1);
    assert!(!result.values.contains_key("/ui/children/1/child/value"));
}
