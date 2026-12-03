use kaleidoscope_contract::data::{Group, ListGroup, ListItem};
use kaleidoscope_contract::validate::parse_app_definition;
use kaleidoscope_contract::Block;
use serde_json::{json, Value};

fn app(ui: Value, blocks: u32) -> String {
    json!({"id":"list-rail-test", "name":"목록", "requires":{"blocks":blocks,"modules":{}}, "permissions":[], "ui":ui}).to_string()
}

#[test]
fn new_list_features_need_set_72() {
    let cases = [
        json!({"type":"list","items":[{"key":"a","title":"가","lead_badges":[{"text":"앞"}]}]}),
        json!({"type":"list","items":[{"key":"a","title":"가","chips":[{"text":"칩"}]}]}),
        json!({"type":"list","grouped":true,"items":[{"title":"묶음","collapsible":true,"items":[{"key":"a","title":"가"}]}]}),
        json!({"type":"list","grouped":true,"items":[{"title":"묶음","collapsed":true,"items":[{"key":"a","title":"가"}]}]}),
        json!({"type":"list","layout":"strip","items":[{"key":"a","title":"가"}]}),
    ];
    for ui in cases {
        let block: Block = serde_json::from_value(ui.clone()).unwrap();
        assert_eq!(block.introduced_in(), 72);
        assert!(parse_app_definition(&app(ui.clone(), 72)).is_ok());
        assert!(parse_app_definition(&app(ui, 71)).is_err());
    }
    let old = json!({"type":"list","items":[{"key":"a","title":"가"}]});
    assert!(parse_app_definition(&app(old, 71)).is_ok());
}

#[test]
fn new_data_fields_round_trip() {
    let item = json!({"key":"a","title":"가","lead_badges":[{"text":"앞"}],"chips":[{"text":"칩"}]});
    let parsed: ListItem = serde_json::from_value(item.clone()).unwrap();
    assert_eq!(serde_json::to_value(parsed).unwrap(), item);
    let group = json!({"title":"묶음","items":[item],"collapsible":true,"collapsed":true});
    let parsed: Group<ListItem> = serde_json::from_value(group.clone()).unwrap();
    assert_eq!(serde_json::to_value(parsed).unwrap(), group);
    let parsed: ListGroup<ListItem> = serde_json::from_value(group.clone()).unwrap();
    assert_eq!(serde_json::to_value(parsed).unwrap(), group);
}
