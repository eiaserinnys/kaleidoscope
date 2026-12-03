import type { AppDefinition, Block } from "../src/contract/contract";
import type { JsonValue } from "../src/contract/serde_json/JsonValue";

const entries = Array.from({ length: 35 }, (_, index) => ({ key: String(index), name: "기록", body: `내용 ${index + 1}` }));
const items = Array.from({ length: 1000 }, (_, index) => ({ key: String(index), title: `항목 ${index + 1}`, url: `https://example.com/${index + 1}` }));
const longTitle = "창 폭을 넘도록 아주 긴 제목 ".repeat(30);
const grid = Array.from({ length: 24 }, (_, index) => ({ key: String(index), title: `그림 ${index + 1}`, image: { permission: "media", path: index % 2 ? "shapes.png" : "landscape.png" } }));
const evidence: JsonValue[] = [
  ...grid.slice(0, 3),
  { key: "video", title: "영상", image: { permission: "media", path: "poster.jpg" }, preview: { permission: "media", path: "clip.mp4" }, image_icon: "play", image_badge: "0:12" },
  { key: "link", title: "아주 긴 외부 링크 제목을 말줄임으로 보여 주는 견본입니다", link: "https://example.com/" },
  { key: "file", title: "파일", icon: "file" },
  { key: "missing", title: "포스터 없는 영상", image: { permission: "media", path: "missing-poster.jpg" }, preview: { permission: "media", path: "clip.mp4" }, image_icon: "play" },
];
const iconNames = ["계산기 플러스", "날씨 보드", "해커뉴스 읽기", "시세와 환율", "2026 마일스톤", "EB 치트 커맨더", "JIZURA", "주사위 쟁반", "바둑판", "끝말잇기", "뽀모도로", "로그 보기"];
const icons = iconNames.map((title, index) => ({ key: String(index), title, image: { permission: "media", path: `tile-${index % 4}.svg` }, url: `https://example.com/${index}` }));
const rows = Array.from({ length: 70 }, (_, index) => ({ key: String(index), name: `행 ${index + 1}`, status: "길게 표시되는 진행 상태 배지", a: index, b: index + 1, c: index + 2, d: index + 3, e: index + 4 }));
const surfaceCards = Array.from({ length: 240 }, (_, index) => ({ key: String(index), surface: `sample-${index}`, title: `견본 ${index + 1}`, aspect: index === 0 ? 9 / 16 : 1.6 }));
const scheduleColumns = [{ field: "label", label: "담당" }, ...Array.from({ length: 12 }, (_, index) => ({ field: `period_${index}`, label: `${index + 1}일`, width: "wide" as const, format: "content" as const }))];
const scheduleRows = Array.from({ length: 60 }, (_, index) => ({ key: `team-${index}`, label: index === 1 ? "작업 묶음 2 이름이 아주 긴 담당 부서" : `작업 묶음 ${index + 1}`, ...Object.fromEntries(Array.from({ length: 12 }, (_, column) => [`period_${column}`, (index + column) % 4 ? { title: `긴 한글 제목과 검토 일정 ${index + 1}-${column + 1}`, ...(index === 0 && column === 3 ? {} : { subtitle: "긴 본문과 자료를 살펴보고 다음 작업을 준비합니다. 화면 폭이 좁아도 내용이 칸 밖으로 나가지 않아야 합니다." }), color: (index + Math.floor(column / 3)) % 2 ? "#394667" : "#d6eaff", badges: ["확인", ...(index % 2 ? ["진행 중"] : [])] } : null])) }));
const largeColumns = [{ field: "label", label: "담당" }, ...Array.from({ length: 200 }, (_, index) => ({ field: `period_${index}`, label: `${index + 1}일`, width: "narrow" as const }))];
const largeRows = Array.from({ length: 200 }, (_, index) => ({ key: `group-${index}`, label: `그룹 ${index + 1}` }));

export const dataViewsApp: AppDefinition = {
  id: "data-views-test",
  name: "보기 시험",
  requires: { blocks: 73, modules: { files: 1, connection: 1 } },
  permissions: [{ id: "media", module: "files", access: "read", label: "그림" }, { id: "sample", module: "connection", access: "read", connection: "sample", label: "예제" }],
  sources: { sample: { kind: "request", permission: "sample", path: "/sample" } },
  state: { tab: new URLSearchParams(window.location.search).has("grid-error") ? 13 : new URLSearchParams(window.location.search).has("grid-loading") ? 12 : 0, choice: null, feed: entries, cards_open: false, strip_open: true, delete_rows: items.slice(0, 8), schedule_columns: scheduleColumns, schedule_rows: scheduleRows, schedule_choice: null, large_columns: largeColumns, large_rows: largeRows },
  ui: { type: "tabs", selected: { state: "tab" }, on_change: { set_state: "tab" }, tabs: [
    { label: "긴 목록", child: { type: "list", items, selected: { state: "choice" }, on_select: { set_state: "choice" }, item_menu: [{ label: "주소 복사", on_select: { copy_text: { item: "url" } } }, { label: "지우기", danger: true, confirm: { title: "지울까요?", body: { item: "title" }, ok: "지우기" }, on_select: { copy_text: { item: "url" } } }] } },
    { label: "격자 시험", child: { type: "list", layout: "grid", items: grid, selected: { state: "choice" }, on_select: { set_state: "choice" } } },
    { label: "표 시험", child: { type: "table", rows, columns: [
      { field: "name", label: "이름", width: "wide" },
      { field: "status", label: "상태", width: "narrow", format: "badge" },
      ...["a", "b", "c", "d", "e"].map((field) => ({ field, label: field.toUpperCase(), width: "medium" as const, format: "number" as const })),
    ] } },
    { label: "일정표", child: { type: "stack", direction: "column", fill: 0, children: [
      { type: "table", rows: { state: "schedule_rows" }, columns: { state: "schedule_columns" }, selection: "cell", row_header: "label", selected: { state: "schedule_choice" }, on_select: { set_state: "schedule_choice" } },
      { type: "text", value: { state: "schedule_choice" } },
    ] } },
    { label: "큰 일정표", child: { type: "table", rows: { state: "large_rows" }, columns: { state: "large_columns" }, selection: "cell", row_header: "label", selected: { state: "schedule_choice" }, on_select: { set_state: "schedule_choice" } } },
    { label: "흐름 시험", child: { type: "stack", direction: "column", children: [
      { type: "toolbar", start: [{ type: "button", label: "추가", on_click: [{ set_state: "feed", value: { expr: "$append($state.feed, [{\"key\": $string($count($state.feed)), \"name\": \"기록\", \"body\": \"새 내용\"}])" } }] }] },
      { type: "feed", follow: true, entries: { state: "feed" } },
    ] } },
    { label: "선택 흐름 시험", child: { type: "feed", grouped: true, entries: [
      { title: "첫 묶음", items: [{ key: "one", name: "기록", body: "첫 번째 내용" }] },
      { title: "다음 묶음", items: [{ key: "two", name: "기록", body: "두 번째 내용" }] },
    ], selected: { state: "choice" }, on_select: { set_state: "choice" } } },
    { label: "병기 시험", child: { type: "feed", grouped: true, columns: true, copy: true, entries: [
      { title: "첫 묶음", items: [
        { key: "dialogue-1", name: "화자 하나", color: "#6d4c9a", meta: "id-001", body: ["문을 열어라.\n지금 바로.", "Open the door.\nRight now."] },
        { key: "dialogue-2", name: "화자 둘", color: "#327b72", meta: "id-002", body: ["기다리고 있었어요.", "I have been waiting."] },
      ] },
      { title: "다음 묶음", items: [
        { key: "dialogue-3", name: "화자 하나", color: "#6d4c9a", meta: "id-003", body: ["그 열쇠를 찾았어.", "I found the key."] },
        { key: "dialogue-4", name: "화자 셋", color: "#a05245", meta: "id-004", body: ["짧은 글", "한쪽 칸에서만 여러 줄로 이어지는 긴 시험 문장입니다. 좁은 화면에서는 이 문단이 길어져도 반대쪽 문단의 내용이 깨지거나 옆으로 밀리지 않고 위아래로 쌓여야 합니다."] },
      ] },
    ] } },
    { label: "중첩 표면 시험", child: { type: "stack", direction: "column", children: [
      { type: "button", label: "견본 열기", on_click: [{ set_state: "cards_open", value: { expr: "$not($state.cards_open)" } }] },
      { type: "repeat", key: "key", items: [{ key: "group", items: surfaceCards }], virtual: false, template: {
        type: "stack", direction: "column", children: [
          { type: "text", value: "견본 모음" },
          { type: "when", value: { state: "cards_open" }, child: {
            type: "repeat", key: "key", items: { item: "items" }, layout: "grid", grid: { columns: 3 }, virtual: true,
            template: { type: "stack", direction: "column", children: [
              { type: "canvas", surface: { item: "surface" }, aspect_ratio: { item: "aspect" } },
              { type: "text", value: { item: "title" } },
            ] },
          } },
        ],
      } },
    ] } },
    { label: "채움 표면 시험", child: { type: "stack", direction: "column", fill: 0, children: [
      { type: "anchor", id: "stage", child: { type: "canvas", surface: "stage", aspect_ratio: 9 / 16 } }, { type: "text", value: "도구" },
    ] } },
    { label: "지우기 시험", child: { type: "list", items: { state: "delete_rows" }, item_menu: [{ label: "지우기", danger: true, confirm: { title: "지울까요?", ok: "지우기" }, on_select: [{ set_state: "delete_rows", value: { expr: "[$state.delete_rows[key != $event]]" } }] }] } },
    { label: "탐색기 확인", child: { type: "explorer", root: { permission: "media" } } },
    { label: "열 불러오기", child: { type: "table", rows: [{ key: "a", label: "첫 항목" }], columns: { expr: '$data.sample.message ? [{"field":"label","label":"이름"}] : []' } } },
    { label: "칸 오류", child: { type: "table", rows: [{ key: "a", label: "제작", day: ["잘못된 내용"], next: { title: "정상 일정" } }], columns: [{ field: "label", label: "항목" }, { field: "day", label: "첫째 날", format: "content" }, { field: "next", label: "둘째 날", format: "content" }], selection: "cell", row_header: "label", selected: { state: "schedule_choice" }, on_select: { set_state: "schedule_choice" } } },
    { label: "아이콘 시험", child: { type: "list", layout: "icons", items: icons, selected: { state: "choice" }, on_select: { set_state: "choice" }, item_menu: [{ label: "주소 복사", on_select: { copy_text: { item: "url" } } }] } },
    { label: "점 시험", child: { type: "list", image_shape: "circle", selected: { state: "choice" }, on_select: { set_state: "choice" }, items: [
      { key: "1", title: `원형 그림과 초록 점이 있는 항목 ${longTitle}`, image: { permission: "media", path: "shapes.png" }, dot: "positive" },
      { key: "2", title: "원형 그림과 점 없음", image: { permission: "media", path: "shapes.png" } },
      { key: "3", title: "원형 그림과 주의 점", image: { permission: "media", path: "shapes.png" }, dot: true },
      { key: "4", title: `그림 없이 경고 점이 있는 항목 ${longTitle}`, dot: "warning" },
      { key: "5", title: "그림 없이 점 없음" },
    ] } },
    { label: "점 모양 시험", child: { type: "list", selected: { state: "choice" }, on_select: { set_state: "choice" }, items: [
      { key: "1", title: "네모 그림과 초록 점이 있는 항목", image: { permission: "media", path: "shapes.png" }, dot: "positive" },
      { key: "2", title: "아이콘과 빨간 점이 있는 항목", icon: "crop", dot: "negative" },
    ] } },
    { label: "세 줄과 묶음", child: { type: "list", grouped: true, image_shape: "circle", selected: { state: "choice" }, on_select: { set_state: "choice" }, items: [
      { title: "펼친 묶음", collapsible: true, items: [{ key: "rail-1", title: `긴 제목 ${longTitle}`, subtitle: `긴 부제 ${longTitle}`, image: { permission: "media", path: "shapes.png" }, dot: "positive", lead_badges: [{ text: "번호" }, { text: "진행" }], chips: [{ text: "첫 번째 칩" }, { text: "두 번째 칩" }, { text: "세 번째 칩" }, { text: "네 번째 칩" }, { text: "다섯 번째 칩" }, { text: "여섯 번째 칩" }] }] },
      { title: "접힌 묶음", collapsible: true, collapsed: true, items: [{ key: "rail-2", title: "숨긴 항목" }] },
    ] } },
    { label: "그림 띠", child: { type: "stack", direction: "column", children: [
      { type: "stack", direction: "row", align: "center", fill: 5, children: [
        { type: "text", value: "증거 6건" },
        { type: "when", value: { expr: "$not($state.strip_open)" }, child: { type: "list", layout: "pile", items: evidence } },
        { type: "text", icon: "image", style: "meta", value: "3" },
        { type: "text", icon: "video", style: "meta", value: "2" },
        { type: "text", icon: "link", style: "meta", value: "2" },
        { type: "text", value: "" },
        { type: "when", value: { state: "strip_open" }, child: { type: "button", label: "접기", variant: "chip", on_click: [{ set_state: "strip_open", value: false }] } },
        { type: "when", value: { expr: "$not($state.strip_open)" }, child: { type: "button", label: "펼치기", variant: "chip", on_click: [{ set_state: "strip_open", value: true }] } },
      ] },
      { type: "when", value: { state: "strip_open" }, child: { type: "list", layout: "strip", size: "small", items: evidence } },
      { type: "list", layout: "strip", items: grid },
    ] } },
    { label: "빈 아이콘", child: { type: "list", layout: "icons", items: [] } },
    { label: "잘못된 행 시험", child: { type: "table", rows: [{ key: "good", label: "정상 행" }, { label: "빠진 행" }], columns: [{ field: "label", label: "이름" }] } },
  ] },
};

// 표 경고의 자연 높이와 채움 높이를 같은 자료로 비교한다.
const warningLayout = new URLSearchParams(window.location.search).get("warning-layout");
if (warningLayout && dataViewsApp.ui.type === "tabs") {
  const table: Block = { type: "table", rows: [...rows.slice(0, 40), { name: "빠진 행" }], columns: [{ field: "name", label: "이름" }] };
  const text: Block = { type: "text", value: "본문" };
  const child: Block = warningLayout === "section" ? { type: "section", title: "자료", child: table }
    : warningLayout === "middle" ? { type: "stack", direction: "column", children: [text, table, text] }
    : warningLayout === "other-fill" ? { type: "stack", direction: "column", fill: 1, children: [table, text] }
    : warningLayout === "fill" ? { type: "stack", direction: "column", fill: 1, children: [{ type: "toolbar", start: [{ type: "button", label: "위 단추", on_click: [{ set_state: "choice", value: null }] }] }, table, { type: "toolbar", start: [{ type: "button", label: "아래 단추", on_click: [{ set_state: "choice", value: null }] }] }] }
    : table;
  dataViewsApp.ui = child;
}
