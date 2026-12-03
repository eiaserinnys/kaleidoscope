use kaleidoscope_contract::{validate::parse_app_definition, Block};
use serde_json::{json, Value};

fn app(ui: Value, blocks: u32) -> String {
    json!({"id":"strip-media-test", "name":"띠", "requires":{"blocks":blocks,"modules":{}}, "permissions":[], "ui":ui}).to_string()
}

#[test]
fn strip_media_features_need_set_73() {
    let cases = [
        json!({"type":"list","items":[{"key":"a","title":"가","preview":{"asset":"clip"}}]}),
        json!({"type":"list","items":[{"key":"a","title":"가","image_icon":"play"}]}),
        json!({"type":"list","items":[{"key":"a","title":"가","image_badge":"0:12"}]}),
        json!({"type":"list","items":[{"key":"a","title":"가","link":"https://example.com"}]}),
        json!({"type":"list","items":[{"key":"a","title":"가","shape":"chip"}]}),
        json!({"type":"list","layout":"strip","size":"small","items":[]}),
        json!({"type":"list","layout":"pile","items":[]}),
        json!({"type":"text","value":"2","icon":"image"}),
    ];
    for ui in cases {
        let block: Block = serde_json::from_value(ui.clone()).unwrap();
        assert_eq!(block.introduced_in(), 73, "{ui}");
        assert!(parse_app_definition(&app(ui.clone(), 73)).is_ok(), "{ui}");
        assert!(parse_app_definition(&app(ui.clone(), 72)).is_err(), "{ui}");
    }
}
