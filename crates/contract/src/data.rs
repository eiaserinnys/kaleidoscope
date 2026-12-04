//! 앱 데이터: 원천, 식 바인딩, 동작, 블록이 받는 데이터 모양 (블록 세트 4판, 계약 6판, 카드 #809)
//!
//! 블록 세트 4판의 블록은 서비스의 데이터 모양을 모른다. 앱 정의가 데이터를 어디서 받을지(원천)와 받은 것을
//! 블록이 받는 모양으로 바꾸는 식(JSONata)을 적고, 코어가 계산해 화면에는 결과만 보낸다.
//!
//! # 흐름
//! 1. 원천([`SourceDecl`]): 앱 정의의 `sources`에 이름을 붙여 적는다. 연결(`request`), 기기 폴더의 파일(`file`),
//!    폴더 목록(`folder`) 셋이다. 코어가 받아 창마다 들고 있다. 원자료는 화면에 가지 않는다.
//! 2. 바인딩([`Binding`]): 4판 블록의 값 자리에 리터럴, 창 상태(`{ "state": 키 }`), 식(`{ "expr": "..." }`)을 쓴다.
//!    리터럴과 상태는 화면이 스스로 푼다. 식은 코어가 계산해 `data.attach` 응답과 `data.update` 이벤트로 보낸다.
//! 3. 동작([`Actions`]): 블록 이벤트(누르기, 고르기, 바꾸기)에 상태 쓰기, 원천 다시 받기, 연결 부르기를 순서대로 건다.
//!    화면은 `data.act`로 동작 자리만 알리고, 코어가 식을 계산해 실행한다.
//!
//! # 식
//! - 언어는 JSONata(<https://jsonata.org>)다. 코어와 오케스트레이터는 jsonata-core(Rust, 참조 시험 1686/1686)로
//!   읽고 계산한다. 앱 정의를 받을 때 모든 식을 읽어 보고, 읽지 못하면 거부한다.
//! - 식이 보는 것(변수). 입력 문서(`$`)는 비어 있다.
//!   - `$state`: 그 창의 상태 객체(앱 정의 `state`의 키들).
//!   - `$data`: 원천 이름 → 받은 값. 아직 값이 없는 원천은 없다(undefined).
//!   - `$storage`: 선언된 저장 항목 id → JSON 값 또는 md 문자열. `$storage_meta.bucket_id`는 현재 계정 × 앱 칸 id다.
//!   - `$event`, `$item`: 동작 안에서만. `$event`는 블록 이벤트의 값(고른 항목의 `key`, 입력한 글, 켜고 끈 값 등),
//!     `$item`은 목록, 표, 트리, 흐름에서 그 항목 전체다.
//! - 원천의 값 자리(`path`, `query`, `dir`)는 `$state`, `$storage`, `$storage_meta`와 다른 원천 `$data.이름`을 본다. 원천 참조는 순환할 수 없다.
//! - 식이 원천을 읽는 것은 `$data.이름` 꼴로만 알아본다. 코어는 이 꼴로 식이 기대는 원천을 정하고, 그 원천의 상태
//!   (불러오는 중, 실패, 로그인 필요)를 그 식의 값에 붙인다. `$data["이름"]`이나 `$lookup($data, ...)`처럼 쓰면
//!   계산은 되지만 그 원천의 상태가 바인딩 전체로 전파되지 않는다. 보조 원천의 실패와 무관하게 요약을 계산할 때 쓴다.
//! - 식 하나의 계산은 [`EXPR_TIMEOUT_MS`] 안에 끝나야 하고, 넘으면 그 값은 실패다.
//! - 결과가 undefined면 null로 보낸다. 결과 JSON이 [`DATA_VALUE_MAX_BYTES`]를 넘으면 실패다.
//! - JSONata는 결과가 하나뿐이면 배열을 벗겨 그 값 하나를 낸다(거르기에 한 줄만 걸릴 때 등). 그래서 화면은 배열을
//!   받는 자리(`list`의 `items`와 묶음의 `items`, `table`의 `rows`, `tree`의 `items`와 `children`, `feed`의
//!   `entries`, `badges`, `select`의 `options`)에 배열이 아닌 값이 오면 그 하나를 담은 배열로 보고, null이면 빈
//!   배열로 본다. 코어는 결과를 바꾸지 않고 그대로 보낸다.
//!
//! # 바인딩 자리 (JSON Pointer)
//! 식의 값은 앱 정의 JSON 안에서 그 바인딩 자리의 JSON Pointer(RFC 6901)를 열쇠로 오간다. 예: `ui` 뿌리가 `stack`이고
//! 둘째 자식이 `list`면 그 `items`는 `/ui/children/1/items`다. 동작 자리도 같은 규칙이다(`/ui/children/1/on_select`).
//! 화면은 블록 트리를 그리며 같은 규칙으로 자리를 만든다. 열쇠는 앱 정의의 JSON 필드 이름과 배열 순서 그대로다
//! (`tabs`의 `/tabs/0/child`, `toolbar`의 `/start/0`, `properties`의 `/fields/2/value`, `button`의 `/confirm/body`).
//! `set_storage` 값은 `/ui/.../set_storage/value` 자리다. [`ui_bindings`]와 [`ui_actions`]가 이 규칙의 정본이다.
//!
//! # 원천의 상태와 값의 상태
//! - 코어는 창이 이어지면(`data.attach`) 입력이 갖춰진 원천을 받는다. 입력(식이나 상태로 정한 `path` 등)이 null이면
//!   부르지 않고 `idle`이다. 창 상태가 바뀌어 입력이 달라지면 다시 받는다.
//! - 다시 받는 때: 입력이 바뀜, `refresh` 동작, `data.refresh`, `refresh_secs`마다(창이 이어져 있는 동안만),
//!   `file`과 `folder`는 쉘 창이 포커스를 다시 얻을 때도. `request` 원천은 `watch`를 선언하면 상류 스트림의
//!   알림이 올 때도 다시 받는다(계약 48판). 스트림은 `streams`가 정본이고, 알림 내용은 값으로 쓰지 않는다.
//!   `optional`을 켠 `request` 원천은 값이 없어도(첫 받기 전, 첫 받기 실패) 그 원천을 읽는 식을 기다리게 하거나
//!   실패시키지 않고 그 원천을 없는 값으로 읽게 한다(계약 71판). 실패는 원천 상태와 창 알림으로 그대로 알린다.
//! - 식의 값([`BindingValue`]): 기대는 원천에 값이 있으면(다시 받는 중이거나 다시 받다 실패했어도) 그 값으로 계산해
//!   `ready`다. 값이 없는 원천이 있으면 `login_required`, `failed`, `loading` 순으로 그 원천의 상태를 따른다.
//!   `idle` 원천과 값이 없는 `optional` 원천은 값 없이(undefined) 계산한다.
//! - 이미 값이 있는 원천을 다시 받다 실패하면 값은 그대로 두고 원천 상태만 `failed`가 된다. 화면은 창 아래에
//!   오류 한 줄과 다시 받기를 보인다.

use std::collections::{BTreeMap, BTreeSet};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{AppDefinition, Block, JsonValue, SetState, StateRef};

/// 식 하나의 계산 제한 시간.
pub const EXPR_TIMEOUT_MS: u64 = 1000;
/// 식 하나의 결과 JSON의 최대 바이트 수.
pub const DATA_VALUE_MAX_BYTES: usize = 16 * 1024 * 1024;
/// 원천 하나가 받는 JSON이나 글의 최대 바이트 수(연결 응답, 파일).
pub const SOURCE_MAX_BYTES: u64 = 16 * 1024 * 1024;
/// `folder` 원천이 내는 항목의 최대 수. 넘으면 앞에서부터 이만큼만 내고 원천은 `ready`다.
pub const FOLDER_SOURCE_MAX_ENTRIES: usize = 5000;
/// `refresh_secs`의 최솟값.
pub const SOURCE_REFRESH_MIN_SECS: u32 = 10;
/// (계약 48판) `watch.coalesce_secs`의 기본값(초).
pub const WATCH_COALESCE_DEFAULT_SECS: u32 = 2;
/// (계약 48판) `watch.coalesce_secs`의 최솟값(초).
pub const WATCH_COALESCE_MIN_SECS: u32 = 1;
/// 스트림과 `watch`를 처음 지원하는 모듈 `connection` 판.
pub const STREAM_CONNECTION_VERSION: u32 = 4;
/// 앱 기본 화면에서 한 호스트에 허용하는 지속 호출 예산.
pub const CALL_BUDGET_PER_MINUTE: f64 = 6.0;
/// 연결 요청 하나를 기다리는 시간(원천 받기, 동작의 연결 부르기, 이미지와 소리).
pub const CONNECTION_TIMEOUT_SECS: u64 = 60;
/// 이미지와 소리 원본 하나의 최대 바이트 수.
pub const MEDIA_MAX_BYTES: u64 = 20 * 1024 * 1024;
/// 기기 로그인(`connection.login`)에서 사용자가 브라우저 로그인을 마치기를 기다리는 시간.
pub const LOGIN_TIMEOUT_SECS: u64 = 300;

/// 버튼 아이콘으로 쓸 수 있는 이름. Lucide(<https://lucide.dev>) 아이콘 이름이고 쉘이 이 목록만 싣는다.
pub const ICON_NAMES: &[&str] = &[
    "scaling", "rotate-cw-square", "crop", "grid-2x2", "shrink", "package",
    "image-down", "file-output", "arrow-right-left", "pipette", "paint-bucket",
    "blend", "stamp", "scan-text", "qr-code",
    "scissors", "flip-horizontal-2", "gauge", "repeat", "list-video", "music-2",
    "images", "timer", "audio-lines", "scissors-line-dashed", "fast-forward",
    "repeat-2", "list-music",
    "arrow-down",
    "arrow-left",
    "arrow-right",
    "arrow-up",
    "arrow-up-down",
    "bell",
    "bookmark",
    "calendar",
    "check",
    "chevron-down",
    "chevron-left",
    "chevron-right",
    "chevron-up",
    "circle-alert",
    "circle-check",
    "circle-x",
    "clipboard-copy",
    "clock",
    "copy",
    "download",
    "ellipsis",
    "external-link",
    "eye",
    "eye-off",
    "file",
    "file-text",
    "film",
    "filter",
    "folder",
    "folder-open",
    "heart",
    "history",
    "house",
    "image",
    "image-play",
    "info",
    "link",
    "list-filter",
    "list-tree",
    "lock",
    "lock-open",
    "log-in",
    "log-out",
    "maximize-2",
    "message-square",
    "minimize-2",
    "minus",
    "music",
    "pause",
    "pencil",
    "play",
    "plus",
    "power",
    "refresh-cw",
    "rotate-ccw",
    "save",
    "search",
    "send",
    "settings",
    "share",
    "skip-back",
    "skip-forward",
    "square",
    "star",
    "sticker",
    "tag",
    "trash-2",
    "triangle-alert",
    "upload",
    "user",
    "users",
    "video",
    "x",
    "zoom-in",
    "zoom-out",
];

/// 53판부터 쓸 수 있는 아이콘 이름. 목록, `button`, `button_grid`에서 `requires.blocks` 53 이상이 필요하다.
pub(crate) const EXTENDED_ICONS: &[&str] = &[
    "scissors",
    "flip-horizontal-2",
    "gauge",
    "repeat",
    "list-video",
    "music-2",
    "images",
    "timer",
    "audio-lines",
    "scissors-line-dashed",
    "fast-forward",
    "repeat-2",
    "list-music",
];

// ---------------------------------------------------------------------------
// 앱 정의에 쓰는 것
// ---------------------------------------------------------------------------

/// 4판 블록의 값 자리. 리터럴, 창 상태, 식 가운데 하나다.
///
/// - `{ "state": "키" }`: 창 상태 하나. 화면이 스스로 푼다.
/// - `{ "expr": "JSONata 식" }`: 코어가 계산한 값. 규칙은 이 모듈 머리글에 있다.
/// - 그 밖의 JSON: 그대로의 값. `state`나 `expr` 하나만 가진 객체는 리터럴로 쓸 수 없다(검사가 거부한다).
#[derive(Debug, Clone, PartialEq, Serialize, TS, JsonSchema)]
#[serde(untagged)]
#[ts(export, export_to = "contract.ts")]
pub enum Binding {
    State(StateRef),
    Expr(ExprRef),
    Client(ClientRef),
    Item(ItemRef),
    ParentItem(ParentItemRef),
    Message(MessageRef),
    Literal(JsonValue),
}

impl<'de> Deserialize<'de> for Binding {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = JsonValue::deserialize(deserializer)?;
        if value.is_object() {
            macro_rules! reference {
                ($ty:ty, $variant:ident) => {
                    if let Ok(reference) = serde_json::from_value::<$ty>(value.clone()) {
                        return Ok(Self::$variant(reference));
                    }
                };
            }
            reference!(StateRef, State);
            reference!(ExprRef, Expr);
            reference!(ClientRef, Client);
            reference!(ItemRef, Item);
            reference!(ParentItemRef, ParentItem);
            reference!(MessageRef, Message);
        }
        Ok(Self::Literal(value))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(export, export_to = "contract.ts")]
pub struct ItemRef {
    pub item: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(export, export_to = "contract.ts")]
pub struct ParentItemRef {
    pub parent_item: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(export, export_to = "contract.ts")]
pub struct MessageRef {
    pub message: MessageKey,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(untagged)]
#[ts(export, export_to = "contract.ts")]
pub enum MessageKey {
    Key(String),
    Item(ItemRef),
}

/// 창에서 실행하는 클라이언트가 발행한 값.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(export, export_to = "contract.ts")]
pub struct ClientRef {
    pub client: String,
}

/// 식 바인딩. 예: `{ "expr": "$data.cards.cards[status = 'running']" }`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(export, export_to = "contract.ts")]
pub struct ExprRef {
    pub expr: String,
}

/// 요청 원천의 다음 쪽과 응답 항목의 위치.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(export, export_to = "contract.ts")]
pub struct PageDecl {
    pub param: String,
    pub next: String,
    #[serde(default)]
    #[ts(optional, as = "Option<String>")]
    pub items: String,
}

/// (계약 48판, 모듈 `connection` 4판) 앱 정의의 상류 SSE 스트림 하나. `permission`은
/// 읽기 가능한 connection 권한 id이고, 코어가 그 연결의 기기 로그인으로 `path`를 연다.
/// `path`는 원천 요청과 같은 연결 `paths` 접두사 검사를 지나는 고정 문자열이며, `query`도 고정 문자열 맵이다.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(export, export_to = "contract.ts")]
pub struct StreamDecl {
    pub permission: String,
    pub path: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[ts(optional, as = "Option<BTreeMap<String, String>>")]
    pub query: BTreeMap<String, String>,
}

/// 요청 원천의 `watch`. 스트림의 어떤 알림이 오면 그 원천을 다시 받는다. 알림 내용으로 값을 고쳐 쓰지 않는다.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(export, export_to = "contract.ts")]
pub struct WatchDecl {
    /// 앱 정의 `streams`의 스트림 이름.
    pub stream: String,
    /// 알림 하나와 맞출 규칙. 하나 이상이어야 하고, 하나라도 맞으면 다시 받는다.
    pub on: Vec<WatchRule>,
    /// 알림을 한 번으로 합치는 창(초). 기본 2초, 1초보다 짧게 둘 수 없다.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub coalesce_secs: Option<u32>,
}

/// 알림 하나와 맞출 규칙. SSE `event:` 이름이 `event`와 같고, `where`의 칸마다 알림 `data:`를 JSON으로 읽은
/// 최상위 값이 바인딩 값과 같으면 맞는다. 바인딩 값이 null이면 그 칸은 무엇이든 맞는다. `where`가 없으면
/// 이름만 본다. 알림 `data:`가 JSON이 아니면 `where`가 있는 규칙은 맞지 않는다.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(export, export_to = "contract.ts")]
pub struct WatchRule {
    /// SSE `event:` 이름. 이름 없는 프레임은 `message`다.
    pub event: String,
    #[serde(default, rename = "where", skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub where_: Option<BTreeMap<String, Binding>>,
}

/// 원천 하나. `kind`로 가른다. 이름은 소문자로 시작하고 소문자, 숫자, `_`로 1~32자다(식에서 `$data.이름`으로 읽는다).
/// 값 자리([`Binding`])의 식은 `$state`만 본다. 값이 null이면 그 원천을 부르지 않는다(`idle`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[ts(export, export_to = "contract.ts")]
pub enum SourceDecl {
    /// 연결, 공개 HTTPS 또는 기기 성능 모듈에 GET을 보낸다. `permission`은 해당 모듈의 권한 id다.
    /// `path`는 연결의 주소 아래 경로로 `/`로 시작한다. `query`의 값은 문자열로 바꿔 붙인다(null이면 그 키를 뺀다).
    /// 응답이 2xx가 아니면 실패다.
    Request {
        permission: String,
        path: Binding,
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        #[ts(optional, as = "Option<BTreeMap<String, Binding>>")]
        query: BTreeMap<String, Binding>,
        #[serde(default)]
        #[ts(optional, as = "Option<SourceFormat>")]
        format: SourceFormat,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        refresh_secs: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        page: Option<PageDecl>,
        /// (계약 48판) 이 원천을 다시 받을 때를 정하는 상류 스트림의 알림 규칙.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        watch: Option<WatchDecl>,
        /// (계약 71판) 켜면 값이 없는 동안(첫 받기 전, 첫 받기 실패) 그 원천을 읽는 식이 기다리거나 실패하지 않고
        /// 그 원천을 없는 값으로 읽는다. 첫 받기가 실패하면 창 알림과 다시 받기는 그대로 나온다.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        #[ts(optional, as = "Option<bool>")]
        optional: bool,
    },
    /// 정적 스토어의 색인 또는 앱 상세를 읽는다.
    Store(StoreSource),
    /// 기기마다 고른 폴더(모듈 `files`)의 파일 하나를 읽는다. `path`는 [`FileRef`]의 경로 규칙을 따른다.
    /// 없는 파일이면 실패다. `json`이면 JSON으로 읽고, 읽지 못하면 실패다.
    File {
        permission: String,
        path: Binding,
        #[serde(default)]
        #[ts(optional, as = "Option<SourceFormat>")]
        format: SourceFormat,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        refresh_secs: Option<u32>,
    },
    /// 기기마다 고른 폴더(모듈 `files`)의 항목 목록. 값은 [`FolderEntry`] 배열이다.
    /// `dir`이 없으면 고른 폴더 자체다. `recursive`면 하위 폴더까지 내려간다. `extensions`가 있으면 그 확장자의
    /// 파일과(재귀가 아니면) 폴더만 낸다. 이름이 `.`로 시작하는 항목은 뺀다. 폴더 먼저, 그다음 경로순(대소문자 무시).
    Folder {
        permission: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        dir: Option<Binding>,
        #[serde(default)]
        #[ts(optional, as = "Option<bool>")]
        recursive: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[ts(optional, as = "Option<Vec<String>>")]
        extensions: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        refresh_secs: Option<u32>,
    },
}

/// 스토어 원천은 종류별로 필요한 값을 선언한다.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(tag = "store", rename_all = "snake_case", deny_unknown_fields)]
#[ts(export, export_to = "contract.ts")]
pub enum StoreSource {
    Index { permission: String, server: Binding, #[serde(default, skip_serializing_if = "Option::is_none")] #[ts(optional)] refresh_secs: Option<u32> },
    App { permission: String, server: Binding, id: Binding, #[serde(default, skip_serializing_if = "Option::is_none")] #[ts(optional)] refresh_secs: Option<u32> },
    Indexes { permission: String, servers: Binding },
}

/// 한 앱이 한 호스트에 보내는 원천의 분당 호출 계산값.
#[derive(Debug, Clone, PartialEq)]
pub struct HostCallBudget {
    pub host: String,
    pub default_per_minute: f64,
    pub all_per_minute: f64,
}

/// 앱 정의의 기본 화면과 전체 원천을 호스트별 분당 호출 수로 계산한다.
/// 목록 끝에 닿아 호출하는 `data.more`는 자동 호출이 아니므로 넣지 않는다.
/// 쪽을 둘 이상 받은 원천은 `refresh_secs` 자동 다시 받기를 쉰다.
pub fn call_budget(definition: &AppDefinition) -> Vec<HostCallBudget> {
    let dormant = default_dormant(&definition.ui, &definition.state);
    let live = live_sources(definition, &dormant);
    let mut budgets: BTreeMap<String, (f64, f64)> = BTreeMap::new();

    for (name, source) in &definition.sources {
        let host = match source {
            SourceDecl::Store(StoreSource::Indexes { .. }) => None,
            SourceDecl::Store(store) => Some(format!("store:{}", match store {
                StoreSource::Index { permission, .. } | StoreSource::App { permission, .. } => permission,
                StoreSource::Indexes { .. } => unreachable!(),
            })),
            SourceDecl::Request { permission, .. } => definition
                .permissions
                .iter()
                .find(|decl| decl.id() == permission)
                .and_then(|decl| match decl {
                    crate::PermissionDecl::Http { base_url, .. } => url::Url::parse(base_url)
                        .ok()?.host_str().map(str::to_owned),
                    crate::PermissionDecl::Connection { connection, .. } => Some(connection.clone()),
                    _ => None,
                }),
            SourceDecl::File { .. } | SourceDecl::Folder { .. } => None,
        };
        let Some(host) = host else {
            continue;
        };
        let budget = budgets.entry(host).or_default();
        let Some(refresh_secs) = source.refresh_secs() else {
            continue;
        };
        let per_minute = 60.0 / f64::from(refresh_secs);
        budget.1 += per_minute;
        if live.contains(name) {
            budget.0 += per_minute;
        }
    }

    budgets
        .into_iter()
        .map(
            |(host, (default_per_minute, all_per_minute))| HostCallBudget {
                host,
                default_per_minute,
                all_per_minute,
            },
        )
        .collect()
}

fn default_dormant(ui: &Block, state: &BTreeMap<String, JsonValue>) -> Vec<String> {
    let mut dormant = Vec::new();
    walk_blocks(ui, "/ui", &mut |pointer, block| match block {
        Block::Tabs { tabs, selected, .. } => {
            let selected = selected
                .as_ref()
                .and_then(|selected| state.get(&selected.state))
                .and_then(JsonValue::as_u64)
                .and_then(|index| usize::try_from(index).ok())
                .filter(|index| *index < tabs.len())
                .unwrap_or(0);
            for (index, _) in tabs.iter().enumerate() {
                if index != selected {
                    dormant.push(format!("{pointer}/tabs/{index}/child"));
                }
            }
        }
        Block::Section {
            collapsed: true, ..
        } => dormant.push(format!("{pointer}/child")),
        _ => {}
    });
    dormant
}

/// 화면에서 실제 사용하는 원천과 그 원천이 기대는 상류 원천을 돌려준다.
/// dormant에는 화면에 보이지 않는 블록의 포인터 앞부분을 넣는다.
pub fn live_sources(definition: &AppDefinition, dormant: &[String]) -> BTreeSet<String> {
    let mut live = BTreeSet::new();
    for (pointer, expr) in all_exprs(definition) {
        if pointer.starts_with("/sources/") || pointer.starts_with("/agent/") {
            continue;
        }
        if dormant.iter().any(|prefix| {
            pointer == *prefix
                || pointer
                    .strip_prefix(prefix)
                    .is_some_and(|tail| tail.starts_with('/'))
        }) {
            continue;
        }
        let refs = data_refs(expr)
            .into_iter()
            .chain(data_meta_refs(expr))
            .collect::<Vec<_>>();
        if reads_all_data(expr, "$data")
            || reads_all_data(expr, "$data_meta")
            || (pointer.starts_with("/client/") && !refs.is_empty())
        {
            return definition.sources.keys().cloned().collect();
        }
        live.extend(refs);
    }

    let mut pending: Vec<_> = live.iter().cloned().collect();
    while let Some(name) = pending.pop() {
        if let Some(source) = definition.sources.get(&name) {
            for dependency in source_data_refs(source) {
                if definition.sources.contains_key(&dependency) && live.insert(dependency.clone()) {
                    pending.push(dependency);
                }
            }
        }
    }
    live
}

fn reads_all_data(expr: &str, variable: &str) -> bool {
    expr.match_indices(variable).any(|(index, _)| {
        expr.as_bytes()
            .get(index + variable.len())
            .is_none_or(|byte| *byte != b'.' && !byte.is_ascii_alphanumeric() && *byte != b'_')
    })
}

impl SourceDecl {
    pub fn permission(&self) -> &str {
        match self {
            SourceDecl::Store(StoreSource::Index { permission, .. } | StoreSource::App { permission, .. } | StoreSource::Indexes { permission, .. }) => permission,
            SourceDecl::Request { permission, .. }
            | SourceDecl::File { permission, .. }
            | SourceDecl::Folder { permission, .. } => permission,
        }
    }

    pub fn refresh_secs(&self) -> Option<u32> {
        match self {
            SourceDecl::Store(StoreSource::Index { refresh_secs, .. } | StoreSource::App { refresh_secs, .. }) => *refresh_secs,
            SourceDecl::Store(StoreSource::Indexes { .. }) => None,
            SourceDecl::Request { refresh_secs, .. }
            | SourceDecl::File { refresh_secs, .. }
            | SourceDecl::Folder { refresh_secs, .. } => *refresh_secs,
        }
    }
}

/// 원천이 받은 것을 읽는 방법.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "contract.ts")]
pub enum SourceFormat {
    /// JSON으로 읽는다.
    #[default]
    Json,
    /// 글 그대로(UTF-8) 문자열 하나로 둔다. 로그처럼 식에서 `$split`으로 나눠 쓴다.
    Text,
}

/// 블록 이벤트에 거는 동작. 상태 키 하나에 이벤트 값을 쓰는 짧은 꼴(`{ "set_state": "키" }`)이나 동작 목록이다.
/// 목록은 코어가 순서대로 실행하고, 하나가 실패하면 거기서 멈춘다(앞에서 쓴 상태는 그대로 둔다).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(untagged)]
#[ts(export, export_to = "contract.ts")]
pub enum Actions {
    One(SetState),
    Client(ClientAction),
    PickFiles(PickFilesAction),
    SaveFile(SaveFileAction),
    Many(Vec<Action>),
    OpenUrl(OpenUrlAction),
    // 기존 동작 배열을 먼저 읽고 단독 지역 동작을 읽는다.
    CopyText(CopyTextAction),
}

/// 동작 하나.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(untagged)]
#[ts(export, export_to = "contract.ts")]
pub enum Action {
    SetState(SetStateAction),
    Refresh(RefreshAction),
    Call(CallAction),
    SetStorage(SetStorageAction),
    Worker(WorkerAction),
    StoreAllowServer(StoreAllowServerAction),
    StoreInstall(StoreInstallAction),
    StoreRemove(StoreRemoveAction),
    ShellOpen(ShellOpenAction),
    ShellAddShortcut(ShellAddShortcutAction),
    ShellImport(ShellImportAction),
    Client(ClientAction),
    PickFiles(PickFilesAction),
    SaveFile(SaveFileAction),
    // 기존 동작 배열을 먼저 읽고 단독 지역 동작을 읽는다.
    CopyText(CopyTextAction),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(export, export_to = "contract.ts")]
pub struct StoreAllowServerAction { #[serde(rename = "store.allow_server")] pub store_allow_server: StoreAllowServerSpec }
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(export, export_to = "contract.ts")]
pub struct StoreAllowServerSpec { pub permission: String, pub server: Binding }
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(export, export_to = "contract.ts")]
pub struct StoreInstallAction { #[serde(rename = "store.install")] pub store_install: StoreInstallSpec }
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(export, export_to = "contract.ts")]
pub struct StoreInstallSpec {
    pub permission: String,
    pub server: Binding,
    pub id: Binding,
    pub release: Binding,
    /// 명시적 스토어 판 전환 요청. 생략은 false이며 store 모듈 4판부터다.
    #[serde(default, skip_serializing_if = "crate::is_false")]
    #[ts(optional, as = "Option<bool>")]
    pub replace: bool,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(export, export_to = "contract.ts")]
pub struct StoreRemoveAction { #[serde(rename = "store.remove")] pub store_remove: StoreRemoveSpec }
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(export, export_to = "contract.ts")]
pub struct StoreRemoveSpec {
    pub permission: String,
    pub id: Binding,
    /// 출처 없는 앱(커스텀 앱)을 이 기기에서 지우는 요청. 생략은 false이며 store 모듈 4판부터다.
    #[serde(default, skip_serializing_if = "crate::is_false")]
    #[ts(optional, as = "Option<bool>")]
    pub allow_custom: bool,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(export, export_to = "contract.ts")]
pub struct ShellOpenAction { #[serde(rename = "shell.open")] pub shell_open: ShellAppSpec }
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(export, export_to = "contract.ts")]
pub struct ShellAppSpec { pub app_id: Binding }
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(export, export_to = "contract.ts")]
pub struct ShellAddShortcutAction { #[serde(rename = "shell.add_shortcut")] pub shell_add_shortcut: ShellAppSpec }
/// 앱 정의 파일 하나를 골라 이 기기에 가져온다. 인자가 없다.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(export, export_to = "contract.ts")]
pub struct ShellImportAction { #[serde(rename = "shell.import_app")] pub shell_import_app: ShellImportSpec }
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(export, export_to = "contract.ts")]
pub struct ShellImportSpec {}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(export, export_to = "contract.ts")]
pub struct ClientAction {
    pub client: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub args: Option<JsonValue>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(export, export_to = "contract.ts")]
pub struct FileAccept {
    pub mime: String,
    #[serde(default)]
    pub extensions: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(export, export_to = "contract.ts")]
pub struct PickFilesAction {
    pub pick_files: PickFilesSpec,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(export, export_to = "contract.ts")]
pub struct PickFilesSpec {
    pub accept: Vec<FileAccept>,
    #[serde(default)]
    pub multiple: bool,
    pub client: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(export, export_to = "contract.ts")]
pub struct SaveFileAction {
    pub save_file: SaveFileSpec,
}

/// 바인딩이 낸 글을 이 기기의 클립보드에 쓴다. 단독으로 쓴다.
#[derive(Debug, Clone, PartialEq, Serialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(export, export_to = "contract.ts")]
pub struct CopyTextAction {
    pub copy_text: Binding,
}

/// (블록 세트 36판) 바인딩이 낸 공개 HTTPS 주소를 기본 브라우저로 연다.
#[derive(Debug, Clone, PartialEq, Serialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(export, export_to = "contract.ts")]
pub struct OpenUrlAction {
    pub open_url: Binding,
}

// serde 구조체의 시퀀스 해석이 untagged 동작의 다른 variant로 새지 않게 한다.
macro_rules! object_action {
    ($name:ident, $field:ident: $ty:ty) => {
        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Fields { $field: $ty }
                let map = serde_json::Map::<String, JsonValue>::deserialize(deserializer)?;
                let fields: Fields = serde_json::from_value(JsonValue::Object(map))
                    .map_err(serde::de::Error::custom)?;
                Ok(Self { $field: fields.$field })
            }
        }
    };
}
object_action!(PickFilesAction, pick_files: PickFilesSpec);
object_action!(SaveFileAction, save_file: SaveFileSpec);
object_action!(CopyTextAction, copy_text: Binding);
object_action!(OpenUrlAction, open_url: Binding);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(export, export_to = "contract.ts")]
pub struct SaveFileSpec {
    pub suggested_name: Binding,
    pub mime: String,
    pub client: String,
}

/// 서버 워커의 선언된 동작을 호출한다.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(export, export_to = "contract.ts")]
pub struct WorkerAction {
    pub worker: WorkerCallSpec,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(export, export_to = "contract.ts")]
pub struct WorkerCallSpec {
    pub action: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub args: Option<Binding>,
}

/// 저장소 항목 하나에 값을 쓴다. 예: `{ "set_storage": { "entry": "selection", "value": { "expr": "$event" } } }`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(export, export_to = "contract.ts")]
pub struct SetStorageAction {
    pub set_storage: SetStorageSpec,
}

/// 저장소 쓰기 규칙. 문서 모음 항목은 `doc`으로 대상을 지정하고 고정 항목은 생략한다.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(export, export_to = "contract.ts")]
pub struct SetStorageSpec {
    pub entry: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub doc: Option<crate::StringOrStateRef>,
    /// 빠졌으면 `$event`, 적혀 있으면 null도 값이다.
    #[serde(
        default,
        deserialize_with = "present_binding",
        skip_serializing_if = "Option::is_none"
    )]
    #[ts(optional)]
    pub value: Option<Binding>,
}

/// 창 상태 키 하나에 값을 쓴다. `value`를 빼면 `$event`를 쓴다. `"value": null`은 null을 쓴다(상태 비우기).
/// 예: `{ "set_state": "file", "value": { "expr": "$item.file" } }`, `{ "set_state": "conversation", "value": null }`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(export, export_to = "contract.ts")]
pub struct SetStateAction {
    pub set_state: String,
    /// 빠졌으면 None, 적혀 있으면 null이어도 `Some(Binding::Literal(null))`이다.
    #[serde(
        default,
        deserialize_with = "present_binding",
        skip_serializing_if = "Option::is_none"
    )]
    #[ts(optional)]
    pub value: Option<Binding>,
}

/// 필드가 있으면 null도 값으로 읽는다(`Option`의 기본 읽기는 null을 None으로 본다).
fn present_binding<'de, D>(deserializer: D) -> Result<Option<Binding>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Binding::deserialize(deserializer).map(Some)
}

/// 원천을 다시 받는다. 빈 배열이면 모든 원천이다. 기본은 받기를 마칠 때까지 기다린다(실패해도 동작은 이어 간다).
/// `wait`가 `false`이면 받기를 시작만 하고 다음 단계와 동작 응답이 그 원천을 기다리지 않는다(블록 세트 69판).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(export, export_to = "contract.ts")]
pub struct RefreshAction {
    pub refresh: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub wait: Option<bool>,
}

/// 연결을 부른다. 응답이 2xx가 아니면 실패다. 응답 본문은 쓰지 않는다(바뀐 것은 `refresh`로 다시 받는다).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(export, export_to = "contract.ts")]
pub struct CallAction {
    pub call: CallSpec,
}

/// 모듈 부르기. `permission`은 연결, 공개 HTTPS 또는 기기 성능 권한이고, GET이 아니면 쓰기가 허용돼야 한다.
/// `body`는 JSON으로 보낸다.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(export, export_to = "contract.ts")]
pub struct CallSpec {
    pub permission: String,
    pub method: HttpMethod,
    pub path: Binding,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[ts(optional, as = "Option<BTreeMap<String, Binding>>")]
    pub query: BTreeMap<String, Binding>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub body: Option<Binding>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(rename_all = "UPPERCASE")]
#[ts(export, export_to = "contract.ts")]
pub enum HttpMethod {
    Get,
    Post,
    Put,
    Patch,
    Delete,
}

impl HttpMethod {
    pub fn as_str(self) -> &'static str {
        match self {
            HttpMethod::Get => "GET",
            HttpMethod::Post => "POST",
            HttpMethod::Put => "PUT",
            HttpMethod::Patch => "PATCH",
            HttpMethod::Delete => "DELETE",
        }
    }
}

// ---------------------------------------------------------------------------
// 블록이 받는 데이터 모양 (식이 내는 값). 화면은 모르는 필드를 넘기고, 모양이 틀린 항목은 그리지 않는다.
// ---------------------------------------------------------------------------

/// 이미지와 소리 원본 하나. 식이 이 모양의 객체를 내면 블록이 `data.media`로 받아 그린다.
/// `permission`의 모듈이 `connection`이면 `path`는 연결의 주소 아래 경로(`/`로 시작)이고 `query`를 붙인다.
/// `files`면 `path`는 고른 폴더 기준 상대 경로다. `crop`은 그리는 방법이라 원본을 가르지 않는다.
/// `blob`은 이 기기의 앱 저장소(`client.device_storage`)에 든 파일의 키다. 블록 세트 52판이 필요하다.
/// `app_icon`은 설치된 다른 앱의 아이콘이다. `$apps` 항목의 `icon`이 이 모양이다.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(untagged)]
#[ts(export, export_to = "contract.ts")]
pub enum MediaRef {
    Resource(ResourceMediaRef),
    Asset(AssetMediaRef),
    Blob(BlobMediaRef),
    AppIcon(AppIconMediaRef),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(export, export_to = "contract.ts")]
pub struct ResourceMediaRef {
    pub permission: String,
    pub path: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[ts(optional, as = "Option<BTreeMap<String, String>>")]
    pub query: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub crop: Option<Crop>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(export, export_to = "contract.ts")]
pub struct AssetMediaRef {
    pub asset: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub version: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub crop: Option<Crop>,
}

/// 기기 저장소에 든 파일을 미디어로 쓴다. `blob`은 앱 정의 `client.device_storage.prefixes`에 든 키이며,
/// 파일 확장자가 MIME을 정한다. 앱은 저장할 때 실제 확장자를 보존한다.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(export, export_to = "contract.ts")]
pub struct BlobMediaRef {
    pub blob: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub crop: Option<Crop>,
}

/// 설치된 다른 앱의 아이콘. `app_icon`은 앱 id, `app_version`은 그 앱의 판이다. `$apps` 항목의 `icon`이 이 모양이다.
/// 이 참조를 그리는 창의 앱은 스토어 권한(`$apps`를 읽는 권한)을 선언해야 한다. 블록 세트 63판이 필요하다.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(export, export_to = "contract.ts")]
pub struct AppIconMediaRef {
    pub app_icon: String,
    pub app_version: u32,
}

/// `data.media.save`가 저장할 첨부의 원천. 화면이 이미 들고 있는 참조나 바이트를 그대로 넘긴다.
/// `media`는 창이 읽을 수 있는 미디어 참조이고, 코어가 `data.media`와 같은 권한 검사를 한 뒤 원본을 읽는다.
/// `bytes`는 대화 첨부처럼 참조 없이 이미 받아 둔 내용이다.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[ts(export, export_to = "contract.ts")]
pub enum MediaSaveSource {
    Media { media: MediaRef },
    Bytes { mime: String, data_base64: String },
}

/// 이미지에서 보일 부분. 원본 가로와 세로에 대한 비율(0~1)이고 `x`, `y`는 왼쪽 위다.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[ts(export, export_to = "contract.ts")]
pub struct Crop {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// 배지. 글만 쓰거나(`"진행 중"`) 색을 붙인다(`{ "text": "진행 중", "color": "#315da8" }`).
/// 색은 `#rgb`나 `#rrggbb`이고, 쉘이 글자 대비를 맞춘다.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(untagged)]
#[ts(export, export_to = "contract.ts")]
pub enum Badge {
    Text(String),
    Colored {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        color: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        optional: Option<bool>,
    },
}

/// 표 내용 칸의 표시 값.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[ts(export, export_to = "contract.ts")]
pub struct TableCellContent {
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub subtitle: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub color: Option<String>,
    #[serde(default)]
    #[ts(optional, as = "Option<Vec<Badge>>")]
    pub badges: Vec<Badge>,
    /// 참이면 제목을 보통 굵기와 흐린 색으로 보여 덜 띄게 한다. "자료 없음"처럼 중요하지 않은 칸에 쓴다.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub muted: Option<bool>,
}

/// 표에서 고른 행과 열의 안정 식별자.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[ts(export, export_to = "contract.ts")]
pub struct TableCellAddress {
    pub row: String,
    pub column: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "contract.ts")]
pub enum MetricTone {
    Default,
    Muted,
    Positive,
    Negative,
    Warning,
    Error,
}

/// `map` 블록의 지점 하나.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[ts(export, export_to = "contract.ts")]
pub struct MapPoint {
    pub key: String,
    pub lat: f64,
    pub lng: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub sublabel: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub size: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub tone: Option<MetricTone>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub badge: Option<Badge>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "contract.ts")]
pub enum MetricAlign {
    Start,
    End,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(untagged)]
#[ts(export, export_to = "contract.ts")]
pub enum MetricValue {
    Number(f64),
    Text(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[ts(export, export_to = "contract.ts")]
pub struct MetricItem {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub key: Option<String>,
    pub label: String,
    pub value: MetricValue,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub unit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub subtext: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub tone: Option<MetricTone>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub align: Option<MetricAlign>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub featured: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub badge: Option<Badge>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub image: Option<MediaRef>,
}

fn default_span() -> u32 {
    1
}

/// 단추 격자 항목이 지원하는 변형.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "contract.ts")]
pub enum ButtonGridVariant {
    #[default]
    Default,
    Primary,
    Danger,
    Ghost,
    Chip,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[ts(export, export_to = "contract.ts")]
pub struct KeypadButton {
    pub key: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub sublabel: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub icon: Option<String>,
    #[serde(default)]
    #[ts(optional, as = "Option<ButtonGridVariant>")]
    pub variant: ButtonGridVariant,
    #[serde(default = "default_span")]
    #[ts(optional, as = "Option<u32>")]
    pub span: u32,
    #[serde(default)]
    #[ts(optional, as = "Option<bool>")]
    pub disabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub shortcut: Option<String>,
}

/// 일반 단추 격자가 받는 항목. 이전 이름과 같은 구조를 쓴다.
pub type ButtonGridItem = KeypadButton;

/// 단추 격자가 받는 현재 항목을 검사한다.
pub fn validate_button_grid_items(
    value: &JsonValue,
    columns: u32,
) -> Result<Vec<KeypadButton>, String> {
    if !(1..=8).contains(&columns) {
        return Err("button_grid columns는 1부터 8까지입니다".into());
    }
    let normalized = match value {
        serde_json::Value::Null => serde_json::json!([]),
        serde_json::Value::Array(_) => value.clone(),
        _ => serde_json::json!([value]),
    };
    let buttons: Vec<KeypadButton> = serde_json::from_value(normalized)
        .map_err(|_| "button_grid buttons 형식이 올바르지 않습니다".to_string())?;
    let mut keys = std::collections::HashSet::new();
    let mut shortcuts = std::collections::HashSet::new();
    for button in &buttons {
        if button.key.trim().is_empty() || !keys.insert(&button.key) {
            return Err("button_grid 단추 키가 비었거나 중복됩니다".into());
        }
        if button.span == 0 || button.span > columns {
            return Err("button_grid 단추 span이 열 범위를 벗어났습니다".into());
        }
        if button
            .shortcut
            .as_ref()
            .is_some_and(|key| key.is_empty() || !shortcuts.insert(key))
        {
            return Err("button_grid 단축키가 비었거나 중복됩니다".into());
        }
        if button
            .icon
            .as_ref()
            .is_some_and(|icon| !ICON_NAMES.contains(&icon.as_str()))
        {
            return Err("button_grid에 쉘에 없는 아이콘이 있습니다".into());
        }
    }
    Ok(buttons)
}

/// 이전 함수 이름을 사용하는 코드를 위한 호환 별칭.
pub fn validate_keypad_buttons(
    value: &JsonValue,
    columns: u32,
) -> Result<Vec<KeypadButton>, String> {
    validate_button_grid_items(value, columns)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[ts(export, export_to = "contract.ts")]
pub struct ChartSeries {
    pub key: String,
    pub name: String,
    pub points: Vec<ChartPoint>,
    /// (62판) 계열의 색. `#rgb`, `#rrggbb` 또는 팔레트 이름 `series-1`~`series-8`, `muted`. 팔레트 이름은 밝은 테마와 어두운 테마를 따른다. 형식이 다르면 계열 차례대로 팔레트 색을 쓴다.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub color: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[ts(export, export_to = "contract.ts")]
pub struct ChartPoint {
    pub x: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub y: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub open: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub high: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub low: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub close: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub label: Option<String>,
}

/// `list` 항목.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "contract.ts")]
pub struct ListItem {
    /// 고르기와 비교에 쓰는 열쇠. 목록 안에서 겹치지 않는다. 고르면 `$event`가 이 값이다.
    pub key: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub selectable: Option<bool>,
    /// 쉘이 제공하는 아이콘 이름. 목록 줄에서는 그림보다 먼저 표시한다.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub subtitle: Option<String>,
    /// 오른쪽에 작게 보이는 부가 정보(시각, 개수).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub meta: Option<String>,
    /// 항목의 표시 색(`#rrggbb`). 앞의 점이나 막대로 보인다.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(optional, as = "Option<Vec<Badge>>")]
    pub badges: Vec<Badge>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(optional, as = "Option<Vec<Badge>>")]
    pub lead_badges: Vec<Badge>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(optional, as = "Option<Vec<Badge>>")]
    pub chips: Vec<Badge>,
    /// 줄 보기에서는 앞의 작은 그림, 격자 보기에서는 칸의 그림.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub image: Option<MediaRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub preview: Option<MediaRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub image_icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub image_badge: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub link: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub shape: Option<ListItemShape>,
    /// 상태 점. `icons`에서는 아이콘 오른쪽 위에, `rows`에서는 줄 앞 그림의 오른쪽 아래(그림이 없으면 제목 뒤)에 그린다.
    /// `true`는 주의(빨간) 점이고 tone 문자열은 그 의미 색이다. `grid`는 점을 그리지 않는다.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub dot: Option<ListDot>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "contract.ts")]
pub enum ListItemShape { Chip }

/// `list` 항목의 상태 점 값. 켜고 끄는 불리언이거나 점 색을 고르는 의미 색이다.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(untagged)]
#[ts(export, export_to = "contract.ts")]
pub enum ListDot {
    On(bool),
    Tone(MetricTone),
}

/// 묶음 하나(`grouped`인 `list`와 `feed`). 머리에 제목과 부가 정보(개수 등)를 보인다.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "contract.ts")]
pub struct Group<T> {
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub meta: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub collapsible: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub collapsed: Option<bool>,
    pub items: Vec<T>,
}

/// `list` 묶음의 상태. 준비된 묶음은 이 필드를 생략한다.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "contract.ts")]
pub struct ListGroupStatus {
    pub state: ListGroupState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub code: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "contract.ts")]
pub enum ListGroupState { Loading, Empty, Error }

/// 목록 전용 묶음 데이터. `action`은 앱 정의에 선언된 슬롯 키다.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "contract.ts")]
pub struct ListGroup<T> {
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub meta: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub collapsible: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub collapsed: Option<bool>,
    pub items: Vec<T>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub status: Option<ListGroupStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub action: Option<String>,
}

/// 묶음 자료가 고를 수 있는 앱 정의의 동작 자리.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, JsonSchema)]
#[serde(deny_unknown_fields)]
#[ts(export, export_to = "contract.ts")]
pub struct GroupAction {
    pub key: String,
    pub label: String,
    pub on_click: Actions,
}

/// `tree` 항목. `by: children`이면 `children`으로 내려가고, `by: path`면 `path`를 `/`로 나눠 폴더를 만든다.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "contract.ts")]
pub struct TreeItem {
    pub key: String,
    /// 없으면 `path`의 마지막 이름이다.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub title: Option<String>,
    /// (블록 세트 67판) 제목 아래 작은 보조색 한 줄. `list` 항목의 `subtitle`과 같은 뜻과 모양이다.
    /// 있으면 그 줄이 두 줄 높이가 되고, 넘치면 말줄임한다.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub subtitle: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub meta: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(optional, as = "Option<Vec<Badge>>")]
    pub badges: Vec<Badge>,
    /// (블록 세트 67판) 줄 앞의 작은 그림. `list` 항목의 그림과 같은 미디어 참조를 쓴다.
    /// 그림이 없는 줄은 지금처럼 아이콘 자리를 비우고, 자식이 있는 줄은 펼침 화살표 뒤에 그린다.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub image: Option<MediaRef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(optional, as = "Option<Vec<TreeItem>>")]
    pub children: Vec<TreeItem>,
    /// 있으면 그 줄에 확인 상자를 그린다. 참이면 확인된 상태다. 없으면 확인 상자를 그리지 않는다.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub checked: Option<bool>,
    /// 참이면 그 항목의 행을 글칸으로 그린다. 블록의 `on_edit`이 있을 때만 쓴다.
    #[serde(default, skip_serializing_if = "crate::is_false")]
    #[ts(optional, as = "Option<bool>")]
    pub editing: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "contract.ts")]
pub enum FeedLayout { Line }

/// `feed` 항목. 이름(색과 초상)과 본문 줄들. 본문은 줄바꿈을 지키고 글을 고르고 복사할 수 있다.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "contract.ts")]
pub struct FeedEntry {
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub layout: Option<FeedLayout>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub expandable: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub preview_lines: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub selectable: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub name: Option<String>,
    /// 이름의 색(`#rrggbb`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub color: Option<String>,
    /// 이름 옆의 작은 원형 초상.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub image: Option<MediaRef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(optional, as = "Option<Vec<FeedMedia>>")]
    pub media: Vec<FeedMedia>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub link: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub meta: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(optional, as = "Option<Vec<Badge>>")]
    pub badges: Vec<Badge>,
    /// 스레드 깊이(0부터). `children`으로 중첩해 넘기면 쉘이 깊이를 계산한다.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub depth: Option<u32>,
    /// 본문. 문자열 하나나 문자열 배열(문단마다 하나, 예: 한국어와 영어).
    pub body: FeedBody,
    #[serde(default)]
    #[ts(optional, as = "Option<Tone>")]
    pub tone: Tone,
    /// 대댓글·하위 스레드 항목.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(optional, as = "Option<Vec<FeedEntry>>")]
    pub children: Vec<FeedEntry>,
    /// 참이면 처음부터 접힌 모습으로 그린다. `collapsible`인 피드에서 접고 펼 수 있다.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub collapsed: Option<bool>,
    /// 있으면 그 줄에 확인 상자를 그린다. 참이면 확인된 상태다. 없으면 확인 상자를 그리지 않는다.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub checked: Option<bool>,
    /// 참이면 항목마다 테두리와 머리 배경을 둔 표 행으로 그린다.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub table: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "contract.ts")]
pub struct FeedMedia {
    pub image: MediaRef,
    #[serde(default)]
    #[ts(optional, as = "Option<FeedMediaKind>")]
    pub kind: FeedMediaKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub alt: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "contract.ts")]
pub enum FeedMediaKind { #[default] Image, Video, Animation }

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(untagged)]
#[ts(export, export_to = "contract.ts")]
pub enum FeedBody {
    One(String),
    Many(Vec<String>),
}

/// 글의 결. `muted`는 눈에 덜 띄게, `error`는 오류 색으로.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "contract.ts", rename = "FeedTone")]
pub enum Tone {
    #[default]
    Default,
    Muted,
    Error,
}

/// `select`의 선택지. 문자열만 쓰면 값과 이름이 같다.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(untagged)]
#[ts(export, export_to = "contract.ts")]
pub enum SelectOption {
    Plain(String),
    Labeled {
        value: JsonValue,
        label: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        description: Option<String>,
    },
}

/// `select`에서 선택지를 이름으로 묶는다.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "contract.ts")]
pub struct SelectGroup {
    pub name: String,
    pub options: Vec<SelectOption>,
}

/// `folder` 원천의 항목.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "contract.ts")]
pub struct FolderEntry {
    pub name: String,
    /// 고른 폴더 기준 상대 경로.
    pub path: String,
    pub kind: crate::FileKind,
    /// 확장자(점 없이, 소문자). 없으면 빈 문자열.
    pub ext: String,
    /// 파일 크기(바이트). 폴더는 0.
    #[ts(type = "number")]
    pub size: u64,
    /// 마지막으로 바뀐 시각(RFC 3339 UTC).
    pub modified: String,
}

// ---------------------------------------------------------------------------
// 코어가 화면에 보내는 것
// ---------------------------------------------------------------------------

/// 창 하나의 데이터 모습. `data.attach` 응답 전체이고, `data.update`는 바뀐 것만 같은 모양으로 보낸다.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, TS)]
#[ts(export, export_to = "contract.ts")]
pub struct DataView {
    /// 원천 이름 → 상태.
    pub sources: BTreeMap<String, SourceStatus>,
    /// 원천의 마지막 성공 시각과 신선도.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[ts(optional, as = "Option<BTreeMap<String, SourceMeta>>")]
    pub source_meta: BTreeMap<String, SourceMeta>,
    /// 식 바인딩 자리(JSON Pointer) → 값. 리터럴과 상태 바인딩은 담지 않는다(화면이 스스로 푼다).
    pub values: BTreeMap<String, BindingValue>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "contract.ts")]
pub enum SourceState {
    Idle,
    Loading,
    Ready,
    Failed,
    LoginRequired,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "contract.ts")]
pub struct SourceMeta {
    pub state: SourceState,
    pub updated_at: Option<String>,
    pub updated_time: Option<String>,
    pub stale: bool,
    pub message: Option<String>,
}

/// 원천 하나의 상태. `state`로 가른다.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "state", rename_all = "snake_case")]
#[ts(export, export_to = "contract.ts")]
pub enum SourceStatus {
    /// 입력이 null이라 부르지 않았다. 값이 없다.
    Idle {},
    /// 받는 중이다. 이전 값이 있으면 식은 그 값으로 계산된다.
    Loading { has_value: bool },
    /// 받았다.
    Ready { updated_at: String },
    /// 받다가 실패했다. 이전 값이 있으면 식은 그 값으로 계산된다.
    Failed {
        message: String,
        has_value: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        id: Option<String>,
        /// 오류 원인. 없으면 빈 배열이고 옛 값에도 없다.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[ts(optional, as = "Option<Vec<String>>")]
        details: Vec<String>,
    },
    /// 연결이 기기 로그인(`oauth`)인데 이 기기에 로그인 정보가 없거나 원천이 401을 돌려줬다.
    LoginRequired { permission: String },
}

/// 식 바인딩 하나의 값. `status`로 가른다. 규칙은 이 모듈 머리글의 「원천의 상태와 값의 상태」에 있다.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "status", rename_all = "snake_case")]
#[ts(export, export_to = "contract.ts")]
pub enum BindingValue {
    Ready {
        value: JsonValue,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        more: Option<BindingMore>,
    },
    /// 기대는 원천을 처음 받는 중이다. 블록은 불러오는 모습을 보인다.
    Loading {},
    /// 기대는 원천을 받지 못했거나 식이 실패했다. 블록은 오류와(`retry`가 있으면) 다시 받기를 보인다.
    /// `retry`는 `data.refresh`에 넘길 원천 이름이다. 식 오류면 빈 배열이다.
    Failed {
        message: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        id: Option<String>,
        #[serde(default)]
        retry: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        details: Option<Vec<String>>,
    },
    /// 기대는 원천의 연결에 로그인해야 한다. 블록은 로그인 단추를 보이고 `connection.login`을 부른다.
    LoginRequired {
        permission: String,
    },
}

/// 목록이 다음 쪽을 받을 수 있는 상태.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "contract.ts")]
pub struct BindingMore {
    pub source: String,
    pub state: MoreState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub id: Option<String>,
    #[serde(default)]
    pub retry: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "contract.ts")]
pub enum MoreState { Ready, Loading, Failed }

/// `data.media` 응답의 내용.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "contract.ts")]
pub struct MediaData {
    pub mime: String,
    /// 표준 base64.
    pub data_base64: String,
    /// 이미지면 보내는 그림의 가로와 세로(px). 소리와 영상은 null.
    pub width: Option<u32>,
    pub height: Option<u32>,
}

/// 쉘 재생기의 원본. 폴더 소리와 영상만 스트림으로 전달한다.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[ts(export, export_to = "contract.ts")]
pub enum MediaPlayback {
    Inline { media: MediaData },
    Stream { handle: String, url: String, mime: String },
}

// ---------------------------------------------------------------------------
// 바인딩 자리와 동작 자리
// ---------------------------------------------------------------------------

/// 앱 정의의 화면 바인딩 자리(JSON Pointer)와 바인딩. UI 트리 순서 뒤에 저장 설정 선택지를 선언 순서로 둔다.
/// 1~3판 블록의 상태 참조(`StateRef`)는 바인딩이 아니라 담지 않는다.
pub fn ui_bindings(definition: &AppDefinition) -> Vec<(String, &Binding)> {
    let mut out = all_ui_bindings(definition)
        .into_iter()
        .filter(|(_, binding)| {
            !matches!(
                binding,
                Binding::Client(_)
                    | Binding::Item(_)
                    | Binding::ParentItem(_)
                    | Binding::Message(_)
            )
        })
        .collect::<Vec<_>>();
    if let Some(client) = &definition.client {
        out.extend(
            client.inputs.iter().map(|(name, binding)| {
                (format!("/client/inputs/{}", escape_pointer(name)), binding)
            }),
        );
    }
    for (pointer, actions) in all_ui_actions(definition) {
        let binding = match actions {
            Actions::SaveFile(save) => Some((
                &save.save_file.suggested_name,
                format!("{pointer}/save_file/suggested_name"),
            )),
            Actions::CopyText(copy) => Some((&copy.copy_text, format!("{pointer}/copy_text"))),
            Actions::OpenUrl(open) => Some((&open.open_url, format!("{pointer}/open_url"))),
            Actions::Many(list) if list.len() == 1 => match &list[0] {
                Action::SaveFile(save) => Some((
                    &save.save_file.suggested_name,
                    format!("{pointer}/0/save_file/suggested_name"),
                )),
                Action::CopyText(copy) => Some((&copy.copy_text, format!("{pointer}/0/copy_text"))),
                _ => None,
            },
            _ => None,
        };
        if let Some((binding, pointer)) = binding {
            if !matches!(
                binding,
                Binding::Client(_)
                    | Binding::Item(_)
                    | Binding::ParentItem(_)
                    | Binding::Message(_)
            ) {
                out.push((pointer, binding));
            }
        }
    }
    for (index, shortcut) in definition.shortcuts.iter().flatten().enumerate() {
        if let Actions::OpenUrl(open) = &shortcut.action {
            if !matches!(open.open_url, Binding::Client(_) | Binding::Item(_) | Binding::ParentItem(_) | Binding::Message(_)) {
                out.push((format!("/shortcuts/{index}/action/open_url"), &open.open_url));
            }
        }
    }
    out
}

/// 검사에 필요한 모든 화면 바인딩 자리.
pub fn all_ui_bindings(definition: &AppDefinition) -> Vec<(String, &Binding)> {
    let mut out = Vec::new();
    walk(&definition.ui, "/ui", &mut |pointer, slot| {
        if let Slot::Binding(binding) = slot {
            out.push((pointer, binding));
        }
    });
    if let Some(settings) = &definition.settings {
        if let Some(available) = &settings.available {
            out.push(("/settings/available".into(), available));
        }
        walk(&settings.ui, "/settings/ui", &mut |pointer, slot| {
            if let Slot::Binding(binding) = slot {
                out.push((pointer, binding));
            }
        });
    }
    if let Some(title) = &definition.window_title {
        out.push(("/window_title/title".into(), &title.title));
        if let Some(meta) = &title.meta {
            out.push(("/window_title/meta".into(), meta));
        }
    }
    if let Some(storage) = &definition.storage {
        for (index, entry) in storage.entries.iter().enumerate() {
            if let Some(choices) = &entry.choices {
                out.push((format!("/storage/entries/{index}/choices"), choices));
            }
        }
    }
    out
}

/// 앱 정의의 `ui` 안의 모든 동작 자리(JSON Pointer)와 동작. 화면은 이 자리를 `data.act`의 `pointer`로 보낸다.
pub fn ui_actions(definition: &AppDefinition) -> Vec<(String, &Actions)> {
    let mut out = all_ui_actions(definition)
        .into_iter()
        .filter(|(_, actions)| !local_actions(actions))
        .collect::<Vec<_>>();
    if let Some(client) = &definition.client {
        out.extend(
            client.commands.iter().map(|(name, action)| {
                (format!("/client/commands/{}", escape_pointer(name)), action)
            }),
        );
    }
    if let Some(shortcuts) = &definition.shortcuts {
        out.extend(
            shortcuts
                .iter()
                .enumerate()
                .filter_map(|(index, shortcut)| {
                    (!local_actions(&shortcut.action))
                        .then(|| (format!("/shortcuts/{index}/action"), &shortcut.action))
                }),
        );
    }
    out
}

pub fn local_actions(actions: &Actions) -> bool {
    match actions {
        Actions::Client(_)
        | Actions::PickFiles(_)
        | Actions::SaveFile(_)
        | Actions::OpenUrl(_)
        | Actions::CopyText(_) => true,
        Actions::Many(list) => list.iter().any(|action| {
            matches!(
                action,
                Action::Client(_)
                    | Action::PickFiles(_)
                    | Action::SaveFile(_)
                    | Action::CopyText(_)
            )
        }),
        Actions::One(_) => false,
    }
}

/// 검사에 필요한 모든 화면 동작 자리.
pub fn all_ui_actions(definition: &AppDefinition) -> Vec<(String, &Actions)> {
    let mut out = Vec::new();
    walk(&definition.ui, "/ui", &mut |pointer, slot| {
        if let Slot::Actions(actions) = slot {
            out.push((pointer, actions));
        }
    });
    if let Some(settings) = &definition.settings {
        walk(&settings.ui, "/settings/ui", &mut |pointer, slot| {
            if let Slot::Actions(actions) = slot {
                out.push((pointer, actions));
            }
        });
    }
    out
}

pub fn ui_uses_worker_action(definition: &AppDefinition) -> bool {
    ui_actions(definition)
        .iter()
        .any(|(_, actions)| match actions {
            Actions::Many(actions) => actions
                .iter()
                .any(|action| matches!(action, Action::Worker(_))),
            _ => false,
        })
}

/// 블록 하나와 그 아래 블록들을 앞에서부터 깊이 우선으로 돈다(검사와 자리 계산이 같이 쓴다).
pub fn walk_blocks<'a>(block: &'a Block, pointer: &str, visit: &mut dyn FnMut(&str, &'a Block)) {
    visit(pointer, block);
    for (child_pointer, child) in child_blocks(block, pointer) {
        walk_blocks(child, &child_pointer, visit);
    }
}

/// 앱 본문과 사용자 설정 트리의 블록을 각각 정의 포인터로 돈다.
pub fn walk_definition_blocks<'a>(
    definition: &'a AppDefinition,
    visit: &mut dyn FnMut(&str, &'a Block),
) {
    walk_blocks(&definition.ui, "/ui", visit);
    if let Some(settings) = &definition.settings {
        walk_blocks(&settings.ui, "/settings/ui", visit);
    }
}

/// 블록의 바로 아래 블록과 그 자리.
pub fn child_blocks<'a>(block: &'a Block, pointer: &str) -> Vec<(String, &'a Block)> {
    match block {
        Block::Repeat { template, .. } => vec![(format!("{pointer}/template"), template.as_ref())],
        Block::Button {
            preview: Some(preview),
            ..
        } => vec![(format!("{pointer}/preview"), preview.as_ref())],
        Block::When { child, .. } | Block::Dialog { child, .. } | Block::Anchor { child, .. } => {
            vec![(format!("{pointer}/child"), child.as_ref())]
        }
        Block::Split { children, .. } | Block::Stack { children, .. } => children
            .iter()
            .enumerate()
            .map(|(index, child)| (format!("{pointer}/children/{index}"), child))
            .collect(),
        Block::Tabs { tabs, .. } => tabs
            .iter()
            .enumerate()
            .map(|(index, tab)| (format!("{pointer}/tabs/{index}/child"), &tab.child))
            .collect(),
        Block::Toolbar { start, end } => start
            .iter()
            .enumerate()
            .map(|(index, child)| (format!("{pointer}/start/{index}"), child))
            .chain(
                end.iter()
                    .enumerate()
                    .map(|(index, child)| (format!("{pointer}/end/{index}"), child)),
            )
            .collect(),
        Block::Section { child, actions, .. } => actions
            .iter()
            .flatten()
            .enumerate()
            .map(|(index, action)| (format!("{pointer}/actions/{index}"), action))
            .chain(std::iter::once((
                format!("{pointer}/child"),
                child.as_ref(),
            )))
            .collect(),
        Block::Chat {
            footer,
            input_header,
            ..
        } => footer
            .iter()
            .map(|footer| (format!("{pointer}/footer"), footer.as_ref()))
            .chain(
                input_header
                    .iter()
                    .map(|header| (format!("{pointer}/input_header"), header.as_ref())),
            )
            .collect(),
        _ => Vec::new(),
    }
}

/// `when` 갈래 하나의 조건 자리와 갈래 앞부분. 코어는 이 짝으로 숨은 갈래를 가른다.
#[derive(Debug, Clone, PartialEq)]
pub struct WhenBranch {
    /// 조건 바인딩의 자리(`{when}/value`).
    pub condition_pointer: String,
    /// 갈래 블록들이 놓이는 자리 앞부분(`{when}/child`).
    pub child_prefix: String,
    /// 조건 바인딩. `State`, `Literal`, `Expr`만 담는다.
    pub condition: Binding,
    /// 이 갈래를 감싼 when 갈래의 수. 조건을 바깥 갈래부터 차례로 계산할 때 쓴다.
    pub depth: usize,
}

/// 포인터가 앞부분과 같거나 그 아래에 있는지.
pub fn pointer_under(pointer: &str, prefix: &str) -> bool {
    pointer == prefix
        || pointer
            .strip_prefix(prefix)
            .is_some_and(|tail| tail.starts_with('/'))
}

/// 조건 값이 갈래를 여는지. 화면 `ui/src/blocks/conditional.tsx`의 `valueMatches`(조건 값이 ready이고
/// JSON true일 때만 열림, loading과 failed와 그 밖의 값은 닫힘)와 같은 판정이다. 그 줄을 고치면 여기도 고친다.
/// 값이 없으면(코어가 아직 판정하지 못했으면) 열린 것으로 둔다.
pub fn when_open(value: Option<&BindingValue>) -> bool {
    match value {
        None => true,
        Some(BindingValue::Ready { value, .. }) => value == &JsonValue::Bool(true),
        Some(_) => false,
    }
}

/// 코어가 판정할 수 있는 `when` 갈래를 정의 순서(부모 먼저)로 돌려준다.
///
/// 조건이 없는 when(폭 조건만), `Client`, `Item`, `Message` 조건, 반복 template 안의 when은
/// 코어가 판정하지 못하므로 빼고, 그런 갈래는 열린 것으로 둔다.
pub fn when_branches(definition: &AppDefinition) -> Vec<WhenBranch> {
    let mut templates = Vec::new();
    walk_definition_blocks(definition, &mut |pointer, block| {
        if let Block::Repeat { .. } = block {
            templates.push(format!("{pointer}/template"));
        }
    });
    let mut branches = Vec::new();
    walk_definition_blocks(definition, &mut |pointer, block| {
        let Block::When {
            value: Some(condition),
            ..
        } = block
        else {
            return;
        };
        if templates
            .iter()
            .any(|template| pointer_under(pointer, template))
        {
            return;
        }
        if matches!(
            condition,
            Binding::Client(_)
                | Binding::Item(_)
                | Binding::ParentItem(_)
                | Binding::Message(_)
        ) {
            return;
        }
        branches.push(WhenBranch {
            condition_pointer: format!("{pointer}/value"),
            child_prefix: format!("{pointer}/child"),
            condition: condition.clone(),
            depth: 0,
        });
    });
    let depths: Vec<usize> = branches
        .iter()
        .map(|branch| {
            branches
                .iter()
                .filter(|outer| pointer_under(&branch.condition_pointer, &outer.child_prefix))
                .count()
        })
        .collect();
    for (branch, depth) in branches.iter_mut().zip(depths) {
        branch.depth = depth;
    }
    branches
}

enum Slot<'a> {
    Binding(&'a Binding),
    Actions(&'a Actions),
}

fn walk<'a>(block: &'a Block, pointer: &str, visit: &mut dyn FnMut(String, Slot<'a>)) {
    for (field, slot) in own_slots(block) {
        visit(format!("{pointer}/{field}"), slot);
    }
    for (child_pointer, child) in child_blocks(block, pointer) {
        walk(child, &child_pointer, visit);
    }
}

/// 블록 자신의 바인딩과 동작 자리(블록 자리 기준 상대 경로).
fn own_slots(block: &Block) -> Vec<(String, Slot<'_>)> {
    let mut slots: Vec<(String, Slot<'_>)> = Vec::new();
    macro_rules! bind {
        ($field:expr, $value:expr) => {
            slots.push(($field.to_string(), Slot::Binding($value)))
        };
    }
    macro_rules! act {
        ($field:expr, $value:expr) => {
            slots.push(($field.to_string(), Slot::Actions($value)))
        };
    }
    match block {
        Block::Repeat {
            items, follow_key, ..
        } => {
            bind!("items", items);
            if let Some(value) = follow_key {
                bind!("follow_key", value);
            }
        }
        Block::Tabs { tabs, .. } => {
            for (index, tab) in tabs.iter().enumerate() {
                bind!(format!("tabs/{index}/label"), &tab.label);
            }
        }
        Block::When { value, .. } => {
            if let Some(value) = value {
                bind!("value", value);
            }
        }
        Block::Dialog {
            open,
            title,
            close_label,
            cancel_label,
            on_confirm,
            confirm_disabled,
            on_close,
            ..
        } => {
            bind!("open", open);
            bind!("title", title);
            if let Some(label) = close_label {
                bind!("close_label", label);
            }
            if let Some(label) = cancel_label {
                bind!("cancel_label", label);
            }
            if let Some(actions) = on_confirm {
                act!("on_confirm", actions);
            }
            if let Some(disabled) = confirm_disabled {
                bind!("confirm_disabled", disabled);
            }
            act!("on_close", on_close);
        }
        Block::Tour {
            open,
            step,
            steps,
            labels,
            on_step,
            on_close,
        } => {
            bind!("open", open);
            bind!("step", step);
            for (index, item) in steps.iter().enumerate() {
                bind!(format!("steps/{index}/title"), &item.title);
                bind!(format!("steps/{index}/body"), &item.body);
            }
            if let Some(labels) = labels {
                if let Some(label) = &labels.previous {
                    bind!("labels/previous", label);
                }
                if let Some(label) = &labels.next {
                    bind!("labels/next", label);
                }
                if let Some(label) = &labels.done {
                    bind!("labels/done", label);
                }
                if let Some(label) = &labels.skip {
                    bind!("labels/skip", label);
                }
            }
            act!("on_step", on_step);
            act!("on_close", on_close);
        }
        Block::Progress {
            value,
            label,
            marker,
            ..
        } => {
            bind!("value", value);
            if let Some(label) = label {
                bind!("label", label);
            }
            if let Some(marker) = marker {
                bind!("marker", marker);
            }
        }
        Block::Anchor { .. } => {}
        Block::Canvas {
            surface,
            loading,
            aspect_ratio,
            description,
            on_pointer,
            ..
        } => {
            bind!("surface", surface);
            if let Some(value) = loading {
                bind!("loading", value);
            }
            if let Some(value) = aspect_ratio {
                bind!("aspect_ratio", value);
            }
            if let Some(value) = description {
                bind!("description", value);
            }
            if let Some(action) = on_pointer {
                act!("on_pointer", action);
            }
        }
        Block::Timeline {
            off_days,
            duration,
            position,
            tracks,
            markers,
            ticks,
            selection,
            snap,
            on_seek,
            on_select,
            on_edit,
            viewport,
            on_viewport,
            ..
        } => {
            if let Some(value) = viewport {
                bind!("viewport", value);
            }
            if let Some(action) = on_viewport {
                act!("on_viewport", action);
            }
            if let Some(value) = duration {
                bind!("duration", value);
            }
            if let Some(value) = position {
                bind!("position", value);
            }
            bind!("tracks", tracks);
            for (name, value) in [
                ("markers", markers),
                ("ticks", ticks),
                ("selection", selection),
                ("snap", snap),
                ("off_days", off_days),
            ] {
                if let Some(value) = value {
                    bind!(name, value);
                }
            }
            for (name, action) in [
                ("on_seek", on_seek),
                ("on_select", on_select),
                ("on_edit", on_edit),
            ] {
                if let Some(action) = action {
                    act!(name, action);
                }
            }
        }
        Block::Sandbox {
            value: Some(value), ..
        } => bind!("value", value),
        Block::Sandbox { value: None, .. } => {}
        Block::Slider {
            value,
            on_change,
            label,
            ..
        } => {
            bind!("value", value);
            act!("on_change", on_change);
            if let Some(label) = label {
                bind!("label", label);
            }
        }
        Block::Color {
            value,
            on_change,
            disabled,
            label,
            ..
        } => {
            bind!("value", value);
            if let Some(disabled) = disabled {
                bind!("disabled", disabled);
            }
            act!("on_change", on_change);
            if let Some(label) = label {
                bind!("label", label);
            }
        }
        Block::Metrics { items, .. } => bind!("items", items),
        Block::ButtonGrid {
            buttons, on_press, ..
        } => {
            bind!("buttons", buttons);
            act!("on_press", on_press);
        }
        Block::Chart {
            series,
            selected,
            on_select,
            ..
        } => {
            bind!("series", series);
            if let Some(selected) = selected {
                bind!("selected", selected);
            }
            if let Some(on_select) = on_select {
                act!("on_select", on_select);
            }
        }
        Block::Map {
            points, on_select, ..
        } => {
            bind!("points", points);
            if let Some(on_select) = on_select {
                act!("on_select", on_select);
            }
        }
        Block::Section {
            title,
            meta,
            menu,
            editing,
            on_edit,
            on_edit_cancel,
            on_move,
            ..
        } => {
            bind!("title", title);
            if let Some(meta) = meta {
                bind!("meta", meta);
            }
            if let Some(entries) = menu {
                for (index, entry) in entries.iter().enumerate() {
                    act!(format!("menu/{index}/on_select"), &entry.on_select);
                    if let Some(body) = entry.confirm.as_ref().and_then(|confirm| confirm.body.as_ref()) {
                        bind!(format!("menu/{index}/confirm/body"), body);
                    }
                }
            }
            if let Some(editing) = editing {
                bind!("editing", editing);
            }
            if let Some(on_edit) = on_edit {
                act!("on_edit", on_edit);
            }
            if let Some(on_edit_cancel) = on_edit_cancel {
                act!("on_edit_cancel", on_edit_cancel);
            }
            if let Some(on_move) = on_move {
                act!("on_move", on_move);
            }
        }
        Block::List {
            items,
            selected,
            current,
            disabled,
            on_select,
            on_activate,
            on_remove,
            group_actions,
            ..
        } => {
            bind!("items", items);
            if let Some(selected) = selected {
                bind!("selected", selected);
            }
            if let Some(current) = current {
                bind!("current", current);
            }
            if let Some(disabled) = disabled {
                bind!("disabled", disabled);
            }
            if let Some(on_select) = on_select {
                act!("on_select", on_select);
            }
            if let Some(on_activate) = on_activate {
                act!("on_activate", on_activate);
            }
            if let Some(on_remove) = on_remove {
                act!("on_remove", on_remove);
            }
            if let Some(actions) = group_actions {
                for (index, action) in actions.iter().enumerate() {
                    act!(format!("group_actions/{index}/on_click"), &action.on_click);
                }
            }
        }
        Block::Tree {
            items: Some(items),
            on_select,
            on_check,
            on_edit,
            on_edit_cancel,
            on_move,
            empty_text,
            ..
        } => {
            bind!("items", items);
            if let Some(empty_text) = empty_text {
                bind!("empty_text", empty_text);
            }
            if let Some(on_select) = on_select {
                act!("on_select", on_select);
            }
            if let Some(on_check) = on_check {
                act!("on_check", on_check);
            }
            if let Some(on_edit) = on_edit {
                act!("on_edit", on_edit);
            }
            if let Some(on_edit_cancel) = on_edit_cancel {
                act!("on_edit_cancel", on_edit_cancel);
            }
            if let Some(on_move) = on_move {
                act!("on_move", on_move);
            }
        }
        Block::Tree { items: None, .. } => {}
        Block::Folder {
            on_select: Some(on_select),
            ..
        } => act!("on_select", on_select),
        Block::Table {
            rows,
            columns,
            selected,
            on_select,
            ..
        } => {
            bind!("rows", rows);
            if let crate::TableColumns::Bound(binding) = columns {
                bind!("columns", binding);
            }
            if let Some(selected) = selected {
                bind!("selected", selected);
            }
            if let Some(on_select) = on_select {
                act!("on_select", on_select);
            }
        }
        Block::Properties { fields, .. } => {
            for (index, field) in fields.iter().enumerate() {
                bind!(format!("fields/{index}/label"), &field.label);
                bind!(format!("fields/{index}/value"), &field.value);
            }
        }
        Block::Feed {
            entries, on_select, ..
        } => {
            bind!("entries", entries);
            if let Some(on_select) = on_select {
                act!("on_select", on_select);
            }
        }
        Block::Text {
            value,
            on_click,
            on_double_click,
            ..
        } => {
            bind!("value", value);
            if let Some(action) = on_click {
                act!("on_click", action);
            }
            if let Some(action) = on_double_click {
                act!("on_double_click", action);
            }
        }
        Block::Input {
            value,
            options,
            read_only,
            disabled,
            on_change,
            on_submit,
            min,
            max,
            step,
            focus,
            on_cancel,
            label,
            placeholder,
            ..
        } => {
            if let Some(options) = options {
                bind!("options", options);
            }
            if let Some(read_only) = read_only {
                bind!("read_only", read_only);
            }
            if let Some(disabled) = disabled {
                bind!("disabled", disabled);
            }
            for (name, value) in [("min", min), ("max", max), ("step", step), ("focus", focus)] {
                if let Some(value) = value {
                    bind!(name, value);
                }
            }
            if let Some(action) = on_cancel {
                act!("on_cancel", action);
            }
            bind!("value", value);
            act!("on_change", on_change);
            if let Some(label) = label {
                bind!("label", label);
            }
            if let Some(placeholder) = placeholder {
                bind!("placeholder", placeholder);
            }
            if let Some(on_submit) = on_submit {
                act!("on_submit", on_submit);
            }
        }
        Block::Select {
            value,
            options,
            on_change,
            label,
            placeholder,
            disabled,
            ..
        } => {
            bind!("value", value);
            bind!("options", options);
            act!("on_change", on_change);
            if let Some(label) = label {
                bind!("label", label);
            }
            if let Some(placeholder) = placeholder {
                bind!("placeholder", placeholder);
            }
            if let Some(disabled) = disabled {
                bind!("disabled", disabled);
            }
        }
        Block::Toggle {
            value,
            on_change,
            label,
            disabled,
        } => {
            bind!("value", value);
            act!("on_change", on_change);
            bind!("label", label);
            if let Some(disabled) = disabled {
                bind!("disabled", disabled);
            }
        }
        Block::Notice {
            message,
            error_id,
            actions,
            ..
        } => {
            bind!("message", message);
            if let Some(error_id) = error_id {
                bind!("error_id", error_id);
            }
            for (index, action) in actions.iter().enumerate() {
                bind!(format!("actions/{index}/label"), &action.label);
                act!(format!("actions/{index}/on_click"), &action.on_click);
            }
        }
        Block::Button {
            label,
            description,
            icon,
            variant,
            on_click,
            confirm,
            disabled,
            pressed,
            prefix,
            ..
        } => {
            if let Some(value) = pressed {
                bind!("pressed", value);
            }
            bind!("label", label);
            if !matches!(variant, Binding::Literal(_)) {
                bind!("variant", variant);
            }
            if let Some(description) = description { bind!("description", description); }
            if let Some(icon) = icon {
                bind!("icon", icon);
            }
            if let Some(prefix) = prefix {
                bind!("prefix", prefix);
            }
            act!("on_click", on_click);
            if let Some(body) = confirm.as_ref().and_then(|confirm| confirm.body.as_ref()) {
                bind!("confirm/body", body);
            }
            if let Some(disabled) = disabled {
                bind!("disabled", disabled);
            }
        }
        Block::Code { value, .. } | Block::Markdown { value, .. } => {
            if let Some(value) = value {
                bind!("value", value);
            }
        }
        Block::Image { src, .. } | Block::Media { src, .. } => bind!("src", src),
        Block::Chat { loading, .. } => {
            if let Some(value) = loading {
                bind!("loading", value);
            }
        }
        Block::HtmlView {
            value: Some(value), ..
        } => bind!("value", value),
        Block::Stack { scroll_reset, .. } => {
            if let Some(value) = scroll_reset { bind!("scroll_reset", value); }
        }
        Block::Split { .. }
        | Block::HtmlView { value: None, .. }
        | Block::WebView { .. }
        | Block::Explorer { .. }
        | Block::Folder {
            on_select: None, ..
        }
        | Block::Toolbar { .. } => {}
    }
    let item_menu = match block {
        Block::List { item_menu, .. }
        | Block::Table { item_menu, .. }
        | Block::Tree { item_menu, .. }
        | Block::Feed { item_menu, .. } => item_menu,
        _ => return slots,
    };
    if let Some(entries) = item_menu {
        for (index, entry) in entries.iter().enumerate() {
            act!(format!("item_menu/{index}/on_select"), &entry.on_select);
            if let Some(body) = entry.confirm.as_ref().and_then(|confirm| confirm.body.as_ref()) {
                bind!(format!("item_menu/{index}/confirm/body"), body);
            }
        }
    }
    slots
}

/// 앱 정의의 모든 식(자리와 원문). `ui` 바인딩, 동작 안의 값, 원천의 값 자리를 모두 담는다. 검사가 쓴다.
pub fn all_exprs(definition: &AppDefinition) -> Vec<(String, &str)> {
    let mut out: Vec<(String, &str)> = Vec::new();
    if let Some(crate::AppBadge::Expr(expr)) = &definition.badge {
        out.push(("/badge".into(), expr.expr.as_str()));
    }
    for (name, source) in &definition.sources {
        let base = format!("/sources/{}", escape_pointer(name));
        for (field, binding) in source_bindings(source) {
            if let Binding::Expr(expr) = binding {
                out.push((format!("{base}/{field}"), expr.expr.as_str()));
            }
        }
    }
    for (pointer, binding) in ui_bindings(definition) {
        if let Binding::Expr(expr) = binding {
            out.push((pointer, expr.expr.as_str()));
        }
    }
    for (pointer, actions) in ui_actions(definition) {
        if let Actions::Many(list) = actions {
            for (index, action) in list.iter().enumerate() {
                for (field, binding) in action_bindings(action) {
                    if let Binding::Expr(expr) = binding {
                        out.push((format!("{pointer}/{index}/{field}"), expr.expr.as_str()));
                    }
                }
            }
        }
    }
    if let Some(agent) = &definition.agent {
        for (field, binding) in agent.bindings() {
            if let Binding::Expr(expr) = binding {
                out.push((format!("/agent/{field}"), expr.expr.as_str()));
            }
        }
    }
    out
}

/// 원천 하나 안의 바인딩 자리(원천 자리 기준 상대 경로).
pub fn source_bindings(source: &SourceDecl) -> Vec<(String, &Binding)> {
    match source {
        SourceDecl::Request {
            path, query, watch, ..
        } => {
            let mut out = vec![("path".to_string(), path)];
            for (key, value) in query {
                out.push((format!("query/{}", escape_pointer(key)), value));
            }
            if let Some(watch) = watch {
                for (index, rule) in watch.on.iter().enumerate() {
                    if let Some(where_) = &rule.where_ {
                        for (key, value) in where_ {
                            out.push((
                                format!(
                                    "watch/on/{index}/where/{}",
                                    escape_pointer(key)
                                ),
                                value,
                            ));
                        }
                    }
                }
            }
            out
        }
        SourceDecl::Store(StoreSource::Index { server, .. }) => vec![("server".into(), server)],
        SourceDecl::Store(StoreSource::App { server, id, .. }) => vec![("server".into(), server), ("id".into(), id)],
        SourceDecl::Store(StoreSource::Indexes { servers, .. }) => vec![("servers".into(), servers)],
        SourceDecl::File { path, .. } => vec![("path".to_string(), path)],
        SourceDecl::Folder { dir, .. } => dir.iter().map(|dir| ("dir".to_string(), dir)).collect(),
    }
}

/// 원천이 참조하는 다른 원천을 처음 등장한 순서로 모은다.
pub fn source_data_refs(source: &SourceDecl) -> Vec<String> {
    let mut refs = Vec::new();
    for (_, binding) in source_bindings(source) {
        if let Binding::Expr(expr) = binding {
            for name in data_refs(&expr.expr) {
                if !refs.contains(&name) {
                    refs.push(name);
                }
            }
        }
    }
    refs
}

/// 의존 원천이 먼저 나오도록 정렬하고 순환 경로를 돌려준다.
pub fn source_topological_order(
    sources: &BTreeMap<String, SourceDecl>,
) -> Result<Vec<String>, Vec<String>> {
    fn visit(
        name: &str,
        sources: &BTreeMap<String, SourceDecl>,
        done: &mut std::collections::BTreeSet<String>,
        stack: &mut Vec<String>,
        order: &mut Vec<String>,
    ) -> Result<(), Vec<String>> {
        if let Some(index) = stack.iter().position(|item| item == name) {
            let mut cycle = stack[index..].to_vec();
            cycle.push(name.to_owned());
            return Err(cycle);
        }
        if done.contains(name) {
            return Ok(());
        }
        stack.push(name.to_owned());
        for dep in source_data_refs(&sources[name]) {
            if sources.contains_key(&dep) {
                visit(&dep, sources, done, stack, order)?;
            }
        }
        stack.pop();
        done.insert(name.to_owned());
        order.push(name.to_owned());
        Ok(())
    }
    let mut done = std::collections::BTreeSet::new();
    let mut stack = Vec::new();
    let mut order = Vec::new();
    for name in sources.keys() {
        visit(name, sources, &mut done, &mut stack, &mut order)?;
    }
    Ok(order)
}

/// 동작 하나 안의 바인딩 자리(동작 자리 기준 상대 경로).
pub fn action_bindings(action: &Action) -> Vec<(String, &Binding)> {
    match action {
        Action::SetState(set) => set
            .value
            .iter()
            .map(|value| ("value".to_string(), value))
            .collect(),
        Action::Refresh(_) => Vec::new(),
        Action::StoreAllowServer(action) => vec![("store.allow_server/server".into(), &action.store_allow_server.server)],
        Action::StoreInstall(action) => vec![("store.install/server".into(), &action.store_install.server), ("store.install/id".into(), &action.store_install.id), ("store.install/release".into(), &action.store_install.release)],
        Action::StoreRemove(action) => vec![("store.remove/id".into(), &action.store_remove.id)],
        Action::ShellOpen(action) => vec![("shell.open/app_id".into(), &action.shell_open.app_id)],
        Action::ShellAddShortcut(action) => vec![(
            "shell.add_shortcut/app_id".into(),
            &action.shell_add_shortcut.app_id,
        )],
        Action::ShellImport(_) => Vec::new(),
        Action::Call(call) => {
            let mut out = vec![("call/path".to_string(), &call.call.path)];
            for (key, value) in &call.call.query {
                out.push((format!("call/query/{}", escape_pointer(key)), value));
            }
            if let Some(body) = &call.call.body {
                out.push(("call/body".to_string(), body));
            }
            out
        }
        Action::SetStorage(set_storage) => set_storage
            .set_storage
            .value
            .iter()
            .map(|value| ("set_storage/value".to_string(), value))
            .collect(),
        Action::Worker(worker) => worker
            .worker
            .args
            .iter()
            .map(|args| ("worker/args".to_string(), args))
            .collect(),
        Action::Client(_) | Action::PickFiles(_) | Action::CopyText(_) => Vec::new(),
        Action::SaveFile(action) => vec![(
            "save_file/suggested_name".into(),
            &action.save_file.suggested_name,
        )],
    }
}

/// JSON Pointer 한 토막의 이스케이프(`~` → `~0`, `/` → `~1`).
pub fn escape_pointer(token: &str) -> String {
    token.replace('~', "~0").replace('/', "~1")
}

/// 문자열과 주석을 제외한 식에서 앱 목록 변수를 읽는지 판정한다.
pub fn apps_ref(expr: &str) -> bool {
    let bytes = expr.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i..].starts_with(b"/*") {
            i += 2;
            while i + 1 < bytes.len() && &bytes[i..i + 2] != b"*/" { i += 1; }
            i = (i + 2).min(bytes.len());
        } else if bytes[i] == b'\'' || bytes[i] == b'"' {
            let quote = bytes[i];
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' { i += 2; }
                else if bytes[i] == quote { i += 1; break; }
                else { i += 1; }
            }
        } else if bytes[i..].starts_with(b"$apps")
            && bytes.get(i + 5).is_none_or(|b| !b.is_ascii_alphanumeric() && *b != b'_') {
            return true;
        } else { i += 1; }
    }
    false
}

/// 상태의 정적 첫 필드들을 돌려준다. 상태 자체를 참조하면 전체 변경에 의존한다.
pub fn state_refs(expr: &str) -> Option<Vec<String>> {
    let bytes = expr.as_bytes();
    let mut refs = std::collections::BTreeSet::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i..].starts_with(b"/*") {
            i += 2;
            while i + 1 < bytes.len() && &bytes[i..i + 2] != b"*/" {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
            continue;
        }
        if bytes[i] == b'\'' || bytes[i] == b'"' {
            let quote = bytes[i];
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' {
                    i += 2;
                } else if bytes[i] == quote {
                    i += 1;
                    break;
                } else {
                    i += 1;
                }
            }
            continue;
        }
        if bytes[i..].starts_with(b"$state") {
            let end = i + 6;
            if bytes
                .get(end)
                .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_')
            {
                i = end;
                continue;
            }
            if bytes.get(end) != Some(&b'.') {
                return None;
            }
            let start = end + 1;
            if !bytes
                .get(start)
                .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_')
            {
                return None;
            }
            let mut finish = start + 1;
            while bytes
                .get(finish)
                .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_')
            {
                finish += 1;
            }
            refs.insert(expr[start..finish].to_owned());
            i = finish;
        } else {
            i += 1;
        }
    }
    Some(refs.into_iter().collect())
}

/// 식이 `$data.이름` 꼴로 읽는 원천 이름들(겹치지 않게, 처음 나온 순서).
pub fn data_refs(expr: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let bytes = expr.as_bytes();
    let needle = b"$data.";
    let mut index = 0;
    while index + needle.len() <= bytes.len() {
        if &bytes[index..index + needle.len()] == needle {
            let start = index + needle.len();
            let mut end = start;
            while end < bytes.len()
                && (bytes[end].is_ascii_lowercase()
                    || bytes[end].is_ascii_digit()
                    || bytes[end] == b'_')
            {
                end += 1;
            }
            if end > start {
                let name = &expr[start..end];
                if !out.iter().any(|known| known == name) {
                    out.push(name.to_string());
                }
            }
            index = end.max(index + 1);
        } else {
            index += 1;
        }
    }
    out
}

/// 식이 `$storage.항목_id`로 읽는 저장 항목 id들(겹치지 않게, 처음 나온 순서).
pub fn storage_refs(expr: &str) -> Vec<String> {
    refs_after(expr, "$storage.")
}

/// 식이 읽는 원천 메타데이터의 이름.
pub fn data_meta_refs(expr: &str) -> Vec<String> {
    refs_after(expr, "$data_meta.")
}

/// `$storage_meta.` 뒤에서 읽는 필드들. 현재 허용되는 필드는 `bucket_id`뿐이다.
pub fn storage_meta_refs(expr: &str) -> Vec<String> {
    refs_after(expr, "$storage_meta.")
}

fn refs_after(expr: &str, prefix: &str) -> Vec<String> {
    let mut out = Vec::new();
    let bytes = expr.as_bytes();
    let needle = prefix.as_bytes();
    let mut index = 0;
    while index + needle.len() <= bytes.len() {
        if &bytes[index..index + needle.len()] == needle {
            let start = index + needle.len();
            let mut end = start;
            while end < bytes.len()
                && (bytes[end].is_ascii_lowercase()
                    || bytes[end].is_ascii_digit()
                    || bytes[end] == b'_')
            {
                end += 1;
            }
            if end > start {
                let name = &expr[start..end];
                if !out.iter().any(|known| known == name) {
                    out.push(name.to_string());
                }
            }
            index = end.max(start);
        } else {
            index += 1;
        }
    }
    out
}

#[cfg(test)]
mod storage_reference_tests {
    use super::{storage_meta_refs, storage_refs};

    #[test]
    fn storage_references_are_deduplicated_and_ignore_invalid_unicode_names() {
        assert_eq!(
            storage_refs("$storage.profile & $storage.profile & $storage_meta.bucket_id"),
            vec!["profile"]
        );
        assert_eq!(
            storage_meta_refs("$storage_meta.bucket_id"),
            vec!["bucket_id"]
        );
        assert!(storage_refs("$storage.한글").is_empty());
    }
}

#[cfg(test)]
mod state_reference_tests {
    use super::state_refs;

    #[test]
    fn 상태_참조에서_문자열을_제외하고_동적_참조를_구분한다() {
        assert_eq!(
            state_refs("$state.tab & $state.item.name & $state.tab"),
            Some(vec!["item".into(), "tab".into()])
        );
        assert_eq!(
            state_refs("'$state.hidden' & \"$state.other\""),
            Some(vec![])
        );
        assert_eq!(state_refs("$keys($state)"), None);
        assert_eq!(state_refs("$state[$foo]"), None);
        assert_eq!(
            state_refs("$stateful & $state.value"),
            Some(vec!["value".into()])
        );
        assert_eq!(
            state_refs("/* ' */ $state.value"),
            Some(vec!["value".into()])
        );
    }
}

/// 원천 이름의 규칙. 소문자로 시작하고 소문자, 숫자, `_`로 1~32자.
pub fn valid_source_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    (1..=32).contains(&bytes.len())
        && bytes[0].is_ascii_lowercase()
        && bytes
            .iter()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'_')
}

/// 가짜 코어가 쓰는 표를 만든다.
///
/// 블록 종류마다의 자리와 serde 기본값의 정본은 코어의 스키마와 [`own_slots`]·[`child_blocks`]다.
/// 이 시험은 `ui/src/contract/` 아래 TS 생성물을 다시 쓰고, CI는 생성물이 바뀌지 않았는지 본다.
#[cfg(test)]
mod ui_tables {
    use super::*;
    use serde_json::{json, Map, Value};

    #[derive(Clone, Copy)]
    enum Fill {
        /// 필수 칸만 채운다. 기본값이 붙은 칸은 비워 두어 serde가 채우게 한다.
        Required,
        /// 모든 칸을 채운다. 값에 따라 생기는 자리까지 표에 들게 하려는 것이다.
        All,
    }

    struct Filler<'a> {
        schema: &'a Value,
        /// 정의마다 (이 정의 아래에 serde 기본값이 있는가).
        defaults: BTreeMap<String, bool>,
    }

    impl<'a> Filler<'a> {
        fn new(schema: &'a Value) -> Self {
            let defs = schema["$defs"].as_object().expect("$defs는 객체다");
            let mut defaults: BTreeMap<String, bool> =
                defs.keys().map(|name| (name.clone(), false)).collect();
            loop {
                let next: BTreeMap<String, bool> = defs
                    .iter()
                    .map(|(name, node)| (name.clone(), has_default(node, &defaults)))
                    .collect();
                if next == defaults {
                    break;
                }
                defaults = next;
            }
            Self { schema, defaults }
        }

        fn definition(&self, name: &str) -> &'a Value {
            &self.schema["$defs"][name]
        }

        fn resolve(&self, mut node: &'a Value) -> &'a Value {
            while let Some(reference) = node.get("$ref").and_then(Value::as_str) {
                node = self.definition(
                    reference
                        .strip_prefix("#/$defs/")
                        .expect("$ref는 #/$defs/로 시작한다"),
                );
            }
            node
        }

        fn text_block(&self) -> Value {
            json!({ "type": "text", "value": { "expr": "1" } })
        }

        fn fill(&self, node: &'a Value, mode: Fill) -> Value {
            if let Some(reference) = node.get("$ref").and_then(Value::as_str) {
                return match reference {
                    "#/$defs/Binding" => json!({ "expr": "1" }),
                    "#/$defs/Actions" => json!({ "set_state": "sample" }),
                    "#/$defs/TableColumns" => json!({ "expr": "1" }),
                    "#/$defs/Block" => self.text_block(),
                    _ => self.fill(self.resolve(node), mode),
                };
            }
            if let Some(value) = node.get("const") {
                return value.clone();
            }
            if let Some(values) = node.get("enum").and_then(Value::as_array) {
                return values.first().cloned().unwrap_or(Value::Null);
            }
            for key in ["oneOf", "anyOf"] {
                if let Some(variants) = node.get(key).and_then(Value::as_array) {
                    let chosen = variants
                        .iter()
                        .find(|variant| !is_null(variant))
                        .unwrap_or(&variants[0]);
                    return self.fill(chosen, mode);
                }
            }
            let kinds = kinds_of(node);
            let primary = kinds.iter().map(String::as_str).find(|kind| *kind != "null");
            match primary {
                Some("object") => self.fill_object(node, mode),
                Some("array") => {
                    let items = node.get("items").expect("배열에는 items가 있다");
                    json!([self.fill(items, mode)])
                }
                Some("integer") | Some("number") => {
                    json!(node.get("minimum").and_then(Value::as_i64).unwrap_or(0).max(0))
                }
                Some("boolean") => Value::Bool(false),
                Some("string") => json!("sample"),
                _ if node.get("properties").is_some() => self.fill_object(node, mode),
                _ => Value::Null,
            }
        }

        fn fill_object(&self, node: &'a Value, mode: Fill) -> Value {
            let Some(properties) = node.get("properties").and_then(Value::as_object) else {
                return Value::Object(Map::new());
            };
            let keys: Vec<String> = match mode {
                Fill::All => properties.keys().cloned().collect(),
                Fill::Required => node
                    .get("required")
                    .and_then(Value::as_array)
                    .map(|required| {
                        required
                            .iter()
                            .filter_map(Value::as_str)
                            .map(str::to_string)
                            .collect()
                    })
                    .unwrap_or_default(),
            };
            let mut out = Map::new();
            for key in keys {
                if let Some(property) = properties.get(&key) {
                    out.insert(key, self.fill(property, mode));
                }
            }
            Value::Object(out)
        }

        /// 기본값 대조 견본과, 그 견본을 코어가 읽은 결과.
        fn parity(&self) -> (Value, Value) {
            let variants = self.definition("Block")["oneOf"]
                .as_array()
                .expect("Block은 oneOf다");
            let children: Vec<Value> = variants
                .iter()
                .map(|variant| self.with_required_sources(self.fill(variant, Fill::Required)))
                .collect();
            let mut root = self.fill(self.schema, Fill::Required);
            root["requires"] = json!({
                "blocks": crate::BLOCK_SET_VERSION,
                "modules": crate::MODULE_VERSIONS
                    .iter()
                    .map(|(name, version)| (name.to_string(), json!(version)))
                    .collect::<Map<String, Value>>(),
            });
            root["state"] = json!({ "sample": 0 });
            let folder_source = self.definition("SourceDecl")["oneOf"]
                .as_array()
                .and_then(|variants| {
                    variants.iter().find(|variant| {
                        variant["properties"]["kind"]["const"].as_str() == Some("folder")
                    })
                })
                .expect("SourceDecl에 folder 변형이 있다");
            root["sources"] = json!({ "sample": self.fill(folder_source, Fill::Required) });
            let mut entry = self.fill(
                &self.definition("StorageEntryDecl"),
                Fill::Required,
            );
            entry["kind"] = json!("md");
            entry["default"] = json!("");
            // `chat` 블록은 대화 제공자를 요구한다. 견본 루트에 제공자를 두어 블록 변형마다 하나씩 담는다.
            // 제공자의 대화 기록 자리는 workspace_id를 키에 쓰는 json 저장 항목이어야 한다.
            let thread_entry = json!({
                "id": "thread",
                "key": "thread/{workspace_id}",
                "kind": "json",
                "schema": { "type": "object" },
                "default": {},
                "label": "sample",
                "presentation": "hidden",
            });
            root["storage"] = json!({ "entries": [entry, thread_entry] });
            root["worker"] = self.fill(&self.definition("WorkerDecl"), Fill::Required);
            root["permissions"] = json!([
                { "module": "files", "id": "sample", "access": "read", "label": "sample" },
                {
                    "module": "connection",
                    "id": "sample-agent",
                    "connection": "sample",
                    "access": "readwrite",
                    "label": "sample",
                },
            ]);
            root["assets"] = json!([{ "id": "sample", "version": 1 }]);
            root["client"] = json!({
                "runtime": "javascript",
                "entry": { "id": "sample", "version": 1 },
            });
            root["agent"] = json!({
                "protocol": "conversation-v1",
                "permission": "sample-agent",
                "base_path": "/conversation",
                "namespace": "sample",
                "profile": "sample",
                "collection": "sample",
                "model_order": ["sample"],
                "selected_model": "sample",
                "title_template": "sample",
                "initial_instruction_template": "sample",
                "instructions_template": "sample",
                "thread_entry": "thread",
            });
            root["ui"] = json!({
                "type": "stack",
                "direction": "column",
                "children": children,
            });
            let text = serde_json::to_string(&root).expect("견본을 문자열로 만든다");
            let definition = crate::validate::parse_app_definition(&text).unwrap_or_else(|error| {
                panic!("견본이 코어 검사를 통과하지 못했습니다: {error:?}")
            });
            let parsed = serde_json::to_value(&definition).expect("정의를 JSON으로 만든다");
            (root, parsed)
        }

        /// 필수 칸만 채운 블록 가운데 코어 검사가 요구하는 값을 더한다.
        fn with_required_sources(&self, value: Value) -> Value {
            let Value::Object(mut object) = value else {
                panic!("블록 견본은 객체다");
            };
            match object.get("type").and_then(Value::as_str) {
                Some("when") => {
                    object.insert("value".into(), json!({ "expr": "true" }));
                }
                Some("sandbox" | "markdown" | "code" | "html_view") => {
                    object.insert("value".into(), json!({ "expr": "1" }));
                }
                Some("timeline") => {
                    object.insert("duration".into(), json!({ "expr": "10" }));
                    object.insert("position".into(), json!({ "expr": "0" }));
                }
                Some("progress") => {
                    object.insert("max".into(), json!(100.0));
                }
                Some("slider") => {
                    object.insert("value".into(), json!({ "state": "sample" }));
                    object.insert("min".into(), json!(0.0));
                    object.insert("max".into(), json!(100.0));
                }
                Some("color" | "input" | "select" | "toggle") => {
                    object.insert("value".into(), json!({ "state": "sample" }));
                }
                Some("tree") => {
                    object.insert("items".into(), json!({ "expr": "1" }));
                }
                Some("split") => {
                    object.insert(
                        "children".into(),
                        json!([self.text_block(), self.text_block()]),
                    );
                }
                Some("button_grid") => {
                    object.insert("columns".into(), json!(2));
                }
                _ => {}
            }
            Value::Object(object)
        }

        fn block_slots(&self) -> String {
            let variants = self.definition("Block")["oneOf"]
                .as_array()
                .expect("Block은 oneOf다");
            let mut entries = Vec::new();
            for variant in variants {
                let name = type_name(variant);
                let sample = self.fill(variant, Fill::All);
                let block: Block = serde_json::from_value(sample.clone()).unwrap_or_else(|error| {
                    panic!("{name} 견본을 블록으로 읽지 못했습니다: {error}\n{sample}")
                });
                let mut bindings: Vec<String> = Vec::new();
                let mut actions: Vec<String> = Vec::new();
                for (field, slot) in own_slots(&block) {
                    match slot {
                        Slot::Binding(_) => bindings.push(normalize_path(&field)),
                        Slot::Actions(_) => actions.push(normalize_path(&field)),
                    }
                }
                let mut children: Vec<String> = child_blocks(&block, "")
                    .into_iter()
                    .map(|(pointer, _)| normalize_path(pointer.trim_start_matches('/')))
                    .collect();
                for list in [&mut bindings, &mut actions, &mut children] {
                    list.sort();
                    list.dedup();
                }
                entries.push(format!(
                    "  {name}: {{ bindings: [{}], actions: [{}], children: [{}] }},",
                    js_strings(&bindings),
                    js_strings(&actions),
                    js_strings(&children)
                ));
            }
            format!(
                "// 이 파일은 crates/contract/src/data.rs의 ui_tables 시험이 만든다. 손으로 고치지 않는다.\n\
                 //\n\
                 // 블록 종류마다 화면 자리다. 코어의 own_slots와 child_blocks가 정본이다.\n\
                 \n\
                 export interface BlockSlots {{\n\
                 \x20 /** 블록 자신의 식 바인딩 자리. 블록 자리 기준 상대 경로다. */\n\
                 \x20 bindings: string[];\n\
                 \x20 /** 블록 자신의 동작 자리. 블록 자리 기준 상대 경로다. */\n\
                 \x20 actions: string[];\n\
                 \x20 /** 바로 아래 블록의 자리. 숫자로 바뀌는 마디는 `*`다. */\n\
                 \x20 children: string[];\n\
                 }}\n\
                 \n\
                 export const BLOCK_SLOTS: Record<string, BlockSlots> = {{\n{}\n}};\n",
                entries.join("\n")
            )
        }

        fn definition_defaults(&self) -> String {
            let (sample, result) = self.parity();
            let mut definitions = Map::new();
            for (name, has_default) in &self.defaults {
                if !has_default {
                    continue;
                }
                if let Some(node) = self.emit(self.definition(name)) {
                    definitions.insert(name.clone(), node);
                }
            }
            let root = self.emit(self.schema).expect("정의에 기본값이 있다");
            let sample = serde_json::to_string_pretty(&sample).expect("견본을 글로 만든다");
            let result = serde_json::to_string_pretty(&result).expect("결과를 글로 만든다");
            let root = serde_json::to_string_pretty(&root).expect("기본값 표를 글로 만든다");
            let definitions = serde_json::to_string_pretty(&Value::Object(definitions))
                .expect("기본값 표를 글로 만든다");
            format!(
                "// 이 파일은 crates/contract/src/data.rs의 ui_tables 시험이 만든다. 손으로 고치지 않는다.\n\
                 //\n\
                 // 가짜 코어가 앱 정의에 serde 기본값을 채울 때 쓰는 표와, 그 표를 대조하는 견본이다.\n\
                 \n\
                 import type {{ JsonValue }} from \"./serde_json/JsonValue\";\n\
                 \n\
                 export interface DefaultVariant {{\n\
                 \x20 /** 판별자 필드 이름. 없으면 값의 모양으로 고른다. */\n\
                 \x20 key?: string;\n\
                 \x20 /** 판별자 값. */\n\
                 \x20 const?: string;\n\
                 \x20 node: DefaultNode;\n\
                 }}\n\
                 \n\
                 export interface DefaultNode {{\n\
                 \x20 /** 이 자리의 serde 기본값. */\n\
                 \x20 default?: JsonValue;\n\
                 \x20 /** 다른 정의를 가리킨다. */\n\
                 \x20 ref?: string;\n\
                 \x20 /** 객체의 칸. */\n\
                 \x20 properties?: Record<string, DefaultNode>;\n\
                 \x20 /** 사전 값(additionalProperties). */\n\
                 \x20 values?: DefaultNode;\n\
                 \x20 /** 배열 원소. */\n\
                 \x20 items?: DefaultNode;\n\
                 \x20 /** null과 묶인 anyOf. */\n\
                 \x20 option?: DefaultNode;\n\
                 \x20 /** const로 가르는 oneOf/anyOf. */\n\
                 \x20 variants?: DefaultVariant[];\n\
                 }}\n\
                 \n\
                 export const DEFINITION_DEFAULTS: DefaultNode = {root};\n\
                 \n\
                 export const DEFINITION_DEFAULT_DEFS: Record<string, DefaultNode> = {definitions};\n\
                 \n\
                 /** serde 기본값을 채우기 전의 정의. */\n\
                 export const DEFINITION_DEFAULTS_SAMPLE: unknown = {sample};\n\
                 \n\
                 /** 코어가 그 견본을 읽어 내놓은 정의. */\n\
                 export const DEFINITION_DEFAULTS_RESULT: unknown = {result};\n"
            )
        }

        /// 기본값을 채울 곳만 남긴다. 없으면 None.
        fn emit(&self, node: &Value) -> Option<Value> {
            let mut out = Map::new();
            if let Some(default) = node.get("default") {
                out.insert("default".into(), default.clone());
            }
            if let Some(reference) = node.get("$ref").and_then(Value::as_str) {
                let name = reference
                    .strip_prefix("#/$defs/")
                    .expect("$ref는 #/$defs/로 시작한다");
                if self.defaults.get(name).copied().unwrap_or(false) {
                    out.insert("ref".into(), json!(name));
                }
                return (!out.is_empty()).then_some(Value::Object(out));
            }
            let branches: Option<&Vec<Value>> = node
                .get("anyOf")
                .or_else(|| node.get("oneOf"))
                .and_then(Value::as_array);
            if let Some(branches) = branches {
                let branches: Vec<&Value> = branches.iter().filter(|branch| !is_null(branch)).collect();
                if branches.len() == 1 {
                    if let Some(inner) = self.emit(branches[0]) {
                        out.insert("option".into(), inner);
                    }
                } else {
                    let variants: Vec<Value> = branches
                        .into_iter()
                        .filter_map(|branch| self.emit_variant(branch))
                        .collect();
                    if !variants.is_empty() {
                        out.insert("variants".into(), Value::Array(variants));
                    }
                }
            }
            if let Some(properties) = node.get("properties").and_then(Value::as_object) {
                let mut kept = Map::new();
                for (key, property) in properties {
                    if let Some(inner) = self.emit(property) {
                        kept.insert(key.clone(), inner);
                    }
                }
                if !kept.is_empty() {
                    out.insert("properties".into(), Value::Object(kept));
                }
            }
            if let Some(items) = node.get("items") {
                if let Some(inner) = self.emit(items) {
                    out.insert("items".into(), inner);
                }
            }
            if let Some(values) = node.get("additionalProperties") {
                if values.is_object() {
                    if let Some(inner) = self.emit(values) {
                        out.insert("values".into(), inner);
                    }
                }
            }
            (!out.is_empty()).then_some(Value::Object(out))
        }

        fn emit_variant(&self, branch: &Value) -> Option<Value> {
            let node = self.emit(branch)?;
            let mut entry = Map::new();
            if let Some(properties) = branch.get("properties").and_then(Value::as_object) {
                for (key, property) in properties {
                    if let Some(value) = property.get("const").and_then(Value::as_str) {
                        entry.insert("key".into(), json!(key));
                        entry.insert("const".into(), json!(value));
                        break;
                    }
                }
            }
            entry.insert("node".into(), node);
            Some(Value::Object(entry))
        }
    }

    fn kinds_of(node: &Value) -> Vec<String> {
        match node.get("type") {
            Some(Value::String(kind)) => vec![kind.clone()],
            Some(Value::Array(kinds)) => kinds
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect(),
            _ => Vec::new(),
        }
    }

    fn is_null(node: &Value) -> bool {
        node.get("type").and_then(Value::as_str) == Some("null")
    }

    fn type_name(variant: &Value) -> &str {
        variant["properties"]["type"]["const"]
            .as_str()
            .expect("블록 변형에는 type const가 있다")
    }

    fn has_default(node: &Value, defaults: &BTreeMap<String, bool>) -> bool {
        if node.get("default").is_some() {
            return true;
        }
        if let Some(reference) = node.get("$ref").and_then(Value::as_str) {
            let name = reference
                .strip_prefix("#/$defs/")
                .expect("$ref는 #/$defs/로 시작한다");
            return defaults.get(name).copied().unwrap_or(false);
        }
        for key in ["anyOf", "oneOf"] {
            if node
                .get(key)
                .and_then(Value::as_array)
                .is_some_and(|branches| branches.iter().any(|branch| has_default(branch, defaults)))
            {
                return true;
            }
        }
        if node
            .get("properties")
            .and_then(Value::as_object)
            .is_some_and(|properties| properties.values().any(|property| has_default(property, defaults)))
        {
            return true;
        }
        if node.get("items").is_some_and(|items| has_default(items, defaults)) {
            return true;
        }
        node.get("additionalProperties")
            .is_some_and(|values| values.is_object() && has_default(values, defaults))
    }

    fn normalize_path(path: &str) -> String {
        path.split('/')
            .map(|segment| {
                if !segment.is_empty() && segment.chars().all(|letter| letter.is_ascii_digit()) {
                    "*".to_string()
                } else {
                    segment.to_string()
                }
            })
            .collect::<Vec<_>>()
            .join("/")
    }

    fn js_strings(values: &[String]) -> String {
        values
            .iter()
            .map(|value| format!("\"{value}\""))
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn export(file: &str, body: &str) {
        let dir = std::env::var("TS_RS_EXPORT_DIR")
            .expect("TS_RS_EXPORT_DIR는 .cargo/config.toml에 있다");
        let path = std::path::Path::new(&dir).join(file);
        if std::fs::read_to_string(&path).ok().as_deref() != Some(body) {
            std::fs::write(&path, body).unwrap();
        }
    }

    #[test]
    fn export_ui_tables() {
        let schema = crate::app_definition_schema();
        let filler = Filler::new(&schema);
        export("block-slots.ts", &filler.block_slots());
        export("definition-defaults.ts", &filler.definition_defaults());
    }
}
