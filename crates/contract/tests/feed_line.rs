use kaleidoscope_contract::{data::Badge, validate::parse_app_definition, Block};
use serde_json::{json, Value};

fn app(ui: Value, blocks: u32) -> String {
    json!({"id":"feed-line-test", "name":"피드", "requires":{"blocks":blocks,"modules":{}}, "permissions":[], "ui":ui}).to_string()
}

#[test]
fn feed_line_features_need_set_74() {
    let cases = [
        json!({"type":"feed","entries":[{"key":"a","body":"내용","layout":"line"}]}),
        json!({"type":"feed","entries":[{"key":"a","body":"내용","expandable":true}]}),
        json!({"type":"feed","entries":[{"key":"a","body":"내용","selectable":false}]}),
        json!({"type":"feed","entries":[{"key":"a","body":"내용","preview_lines":3}]}),
        json!({"type":"feed","entries":[{"key":"a","body":"내용","badges":[{"text":"표식","optional":true}]}]}),
        json!({"type":"feed","entries":[{"key":"a","body":"내용","children":[{"key":"b","body":"하위","layout":"line"}]}]}),
        json!({"type":"feed","grouped":true,"entries":[{"title":"묶음","items":[{"key":"a","body":"내용","selectable":false}]}]}),
        json!({"type":"feed","timeline":true,"entries":[]}),
        json!({"type":"feed","timeline":false,"entries":[]}),
    ];
    for ui in cases {
        let block: Block = serde_json::from_value(ui.clone()).unwrap();
        assert_eq!(block.introduced_in(), 74, "{ui}");
        assert!(parse_app_definition(&app(ui.clone(), 74)).is_ok(), "{ui}");
        assert!(parse_app_definition(&app(ui.clone(), 73)).is_err(), "{ui}");
    }
    let old = json!({"type":"feed","entries":[{"key":"a","body":"내용","badges":["표식", {"text":"다른 표식"}]}]});
    assert_eq!(serde_json::from_value::<Block>(old.clone()).unwrap().introduced_in(), 4);
    assert!(parse_app_definition(&app(old, 4)).is_ok());
}

#[test]
fn preview_lines_must_be_between_one_and_three() {
    for lines in [0, 4] {
        let ui = json!({"type":"feed","entries":[{"key":"a","body":"내용","preview_lines":lines}]});
        assert!(parse_app_definition(&app(ui, 74)).is_err(), "{lines}");
    }
}

#[test]
fn badge_accepts_text_and_optional_object() {
    for value in [json!("표식"), json!({"text":"표식","optional":true})] {
        let badge: Badge = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(serde_json::to_value(badge).unwrap(), value);
    }
}
