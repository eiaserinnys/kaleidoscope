import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { AppDefinition, Block, Column } from "../contract/contract";
import type { JsonValue } from "../contract/serde_json/JsonValue";
import { TableView } from "../blocks/data-table";
import { ICON_SIZE } from "../components/icons";
import { createFakeTransport } from "../core/fake-transport";
import { createShellStore } from "../core/shell-store";
import { AppWindowContent } from "../render/app-window-content";
import { mockVirtualLayout } from "./virtual-layout";
import { makeTestSeed, mdViewerDefinition } from "./fixtures";
import { DataIcon } from "../components/data-icons";
import { ICON_NAMES } from "../contract/limits";
import storeDefinitionText from "../../../apps/store.json?raw";
import jsonata from "jsonata";
import { createElement } from "react";

const mediaRenders = vi.hoisted(() => new Map<string, number>());
vi.mock("../components/media-thumbnail", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../components/media-thumbnail")>();
  function Observed(props: Parameters<typeof actual.MediaThumbnail>[0]) {
    const media = props.media as { asset?: string } | null;
    if (media?.asset) mediaRenders.set(media.asset, (mediaRenders.get(media.asset) ?? 0) + 1);
    return createElement(actual.MediaThumbnail, props);
  }
  return { ...actual, MediaThumbnail: Observed };
});

beforeEach(mockVirtualLayout);
afterEach(() => {
  cleanup();
  mediaRenders.clear();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});
it("문자열 key가 없는 표 행만 제외하고 개수를 알린다", async () => {
  setup({ type: "table", rows: [{ key: "good", name: "보이는 행" }, { name: "빠진 행" }, { key: 3, name: "잘못된 행" }], columns: [{ field: "name", label: "이름" }] } as unknown as Block);
  expect((await screen.findByRole("alert")).textContent).toContain("표 행 2개에 문자열 key가 없어 보이지 않습니다.");
  expect(screen.getByRole("alert").textContent).toContain("SHELL_TABLE_ROW_KEY_MISSING");
  expect(screen.getByRole("table")).toBeTruthy();
  expect(screen.getByText("보이는 행")).toBeTruthy();
});
it("모든 표 행에 key가 없으면 빈 표 대신 오류를 보인다", async () => {
  setup({ type: "table", rows: [{ name: "빠진 행" }], columns: [{ field: "name", label: "이름" }] } as unknown as Block);
  expect(await screen.findByText(/표 행 1개에 문자열 key가 없어/)).toBeTruthy();
  expect(screen.getByText("SHELL_TABLE_ROW_KEY_MISSING")).toBeTruthy();
  expect(screen.queryByText("없음")).toBeNull();
});
function setup(ui: Block, state: AppDefinition["state"] = {}, blocks = 4, media?: Record<string, string>) {
  const definition: AppDefinition = { ...mdViewerDefinition, requires: { blocks, modules: {} }, permissions: [], state, ui };
  const seed = makeTestSeed({ definitions: [definition] });
  seed.snapshot.shared.windows[0].state = { ...state };
  const transport = createFakeTransport({ ...seed, media });
  const originalCall = transport.call.bind(transport);
  const calls = vi.spyOn(transport, "call");
  const store = createShellStore(transport);
  render(<AppWindowContent store={store} windowId="viewer-window" />);
  return { calls, transport, originalCall, store };
}
it("목록 줄은 앞 배지, 제목, 부제, 줄바꿈 칩 순서와 오른쪽 배지를 표시한다", async () => {
  setup({ type: "list", items: [{ key: "a", title: "제목", subtitle: "부제", lead_badges: [{ text: "앞" }], chips: [{ text: "칩" }], badges: [{ text: "오른쪽" }], meta: "시각" }] } as unknown as Block, {}, 72);
  const row = await screen.findByRole("option", { name: "제목" });
  const content = row.querySelector(".ks-list-content")!;
  expect(content.textContent).toBe("앞제목부제칩");
  expect(content.querySelector(".ks-list-title-line")?.textContent).toBe("앞제목");
  expect(content.lastElementChild?.textContent).toBe("칩");
  expect((row.querySelector(":scope > .ks-view-badges") as HTMLElement).style.display).not.toBe("none");
  expect((row.querySelector(":scope > .ks-view-meta") as HTMLElement).style.display).not.toBe("none");
});
it("목록 묶음을 접고 펼치며 선택된 묶음은 처음부터 펼친다", async () => {
  setup({ type: "list", grouped: true, selected: { state: "choice" }, items: [
    { title: "접힌 묶음", collapsible: true, collapsed: true, items: [{ key: "a", title: "숨긴 항목" }] },
    { title: "선택 묶음", collapsible: true, collapsed: true, items: [{ key: "b", title: "선택 항목" }] },
  ] } as unknown as Block, { choice: "b" }, 72);
  const heading = await screen.findByRole("button", { name: "접힌 묶음" });
  expect(heading.getAttribute("aria-expanded")).toBe("false");
  expect(screen.queryByText("숨긴 항목")).toBeNull();
  expect(screen.getByRole("button", { name: "선택 묶음" }).getAttribute("aria-expanded")).toBe("true");
  expect(screen.getByText("선택 항목")).toBeTruthy();
  fireEvent.click(heading);
  expect(heading.getAttribute("aria-expanded")).toBe("true");
  expect(screen.getByText("숨긴 항목")).toBeTruthy();
});
it("띠에 항목을 한 줄로 두고 그림을 눌러 미리 본다", async () => {
  setup({ type: "list", layout: "strip", items: [{ key: "a", title: "그림", image: { asset: "photo" } }, { key: "b", title: "다음" }] } as unknown as Block, {}, 72, { photo: "data:image/png;base64,iVBORw0KGgo=" });
  const image = await screen.findByRole("option", { name: "그림" });
  const strip = image.closest(".ks-list-strip");
  expect(strip).not.toBeNull();
  expect(within(strip as HTMLElement).getByRole("option", { name: "다음" })).toBeTruthy();
  fireEvent.click(image);
  expect((await screen.findByRole("dialog")).getAttribute("aria-label")).toBe("그림");
});
it("작은 띠의 영상은 포스터 위에 표시를 그리고 영상 원본을 연다", async () => {
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockReturnValue(new DOMRect(0, 0, 72, 72));
  vi.stubGlobal("URL", Object.assign(class extends URL {}, { createObjectURL: vi.fn(() => "blob:video"), revokeObjectURL: vi.fn() }));
  const { calls } = setup({ type: "list", layout: "strip", size: "small", items: [{ key: "a", title: "영상", image: { asset: "poster" }, preview: { asset: "clip" }, image_icon: "play", image_badge: "0:12" }] } as unknown as Block, {}, 73, { poster: "data:image/png;base64,iVBORw0KGgo=", clip: "data:video/mp4;base64,AAAA" });
  const item = await screen.findByRole("option", { name: "영상" });
  await waitFor(() => expect(item.querySelector("img")).toBeTruthy());
  expect(item.querySelector(".ks-list-image-icon svg")).toBeTruthy();
  expect(within(item).getByText("0:12")).toBeTruthy();
  fireEvent.click(item);
  await screen.findByRole("dialog", { name: "영상" });
  await waitFor(() => expect(calls.mock.calls.some(([request]) => request.op === "data.media" && "asset" in request.media && request.media.asset === "clip" && request.max_px == null)).toBe(true));
  await waitFor(() => expect(screen.getByRole("dialog").querySelector("video[controls]")).toBeTruthy());
});
it("그림 없는 링크는 칩으로 열고 다른 스킴은 무시한다", async () => {
  vi.spyOn(window, "open").mockImplementation(() => null);
  const { calls } = setup({ type: "list", layout: "strip", items: [{ key: "a", title: "출처", link: "https://example.com/" }, { key: "b", title: "금지", link: "file:///tmp/a" }] } as unknown as Block, {}, 73);
  const item = await screen.findByRole("option", { name: "출처" });
  expect(item.querySelector(".ks-list-strip-chip svg")).toBeTruthy();
  expect(item.querySelector(".ks-list-external-icon")).toBeTruthy();
  expect(item.textContent).toContain("출처");
  fireEvent.click(item);
  await waitFor(() => expect(calls).toHaveBeenCalledWith({ op: "external.open", window_id: "viewer-window", url: "https://example.com/" }));
  fireEvent.click(screen.getByRole("option", { name: "금지" }));
  expect(calls.mock.calls.filter(([request]) => request.op === "external.open")).toHaveLength(1);
});
it("띠 그림이 실패하면 항목을 칩으로 바꾼다", async () => {
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockReturnValue(new DOMRect(0, 0, 72, 72));
  setup({ type: "list", layout: "strip", items: [{ key: "a", title: "실패 그림", image: { asset: "photo" } }] } as unknown as Block, {}, 73, { photo: "data:image/png;base64,iVBORw0KGgo=" });
  const item = await screen.findByRole("option", { name: "실패 그림" });
  await waitFor(() => expect(item.querySelector("img")).toBeTruthy());
  fireEvent.error(item.querySelector("img")!);
  expect(item.querySelector(".ks-list-strip-chip")).toBeTruthy();
});
it("겹침은 그림 있는 앞 세 항목만 그리며 조작할 수 없다", async () => {
  setup({ type: "list", layout: "pile", items: [{ key: "0", title: "칩" }, ...[1, 2, 3, 4].map(n => ({ key: String(n), title: `그림 ${n}`, image: { asset: `p${n}` } }))] } as unknown as Block, {}, 73, Object.fromEntries([1, 2, 3, 4].map(n => [`p${n}`, "data:image/png;base64,iVBORw0KGgo="])));
  const pile = await screen.findByRole("img", { name: "목록" });
  expect(pile.querySelectorAll(".ks-media-thumbnail")).toHaveLength(3);
  expect(pile.querySelector("button, a, [tabindex]")).toBeNull();
});
it("글 앞 아이콘과 작은 띠 제목의 접근성 이름을 표시한다", async () => {
  setup({ type: "stack", children: [{ type: "text", value: "2", icon: "image" }, { type: "list", layout: "strip", size: "small", items: [{ key: "a", title: "사진 제목", image: { asset: "photo" } }] }] } as unknown as Block, {}, 73, { photo: "data:image/png;base64,iVBORw0KGgo=" });
  const text = await screen.findByText("2");
  expect(text.querySelector("svg")).toBeTruthy();
  expect(text.getAttribute("tabindex")).toBeNull();
  const item = await screen.findByRole("option", { name: "사진 제목" });
  expect(item.textContent).not.toContain("사진 제목");
  expect(item.getAttribute("title")).toBe("사진 제목");
});
it("다중 선택의 현재 칸은 바인딩에서 복원하고 바뀐 값이 지역 선택보다 우선한다", async () => {
  const { transport } = setup({ type: "list", layout: "grid", selection: "multiple", selected: { state: "choice" }, current: { state: "current" },
    items: ["a", "b", "c"].map(key => ({ key, title: key })), on_select: { set_state: "choice" } } as unknown as Block,
    { choice: ["a", "b"], current: "a" }, 50);
  const a = await screen.findByRole("option", { name: "a" });
  const b = screen.getByRole("option", { name: "b" });
  expect(a.classList.contains("is-current")).toBe(true);
  expect(a.tabIndex).toBe(0);
  fireEvent.click(b, { ctrlKey: true });
  await waitFor(() => expect(b.classList.contains("is-current")).toBe(false));
  await act(async () => { await transport.call({ op: "window.patch_state", window_id: "viewer-window", patch: { choice: ["a", "b"], current: "b" } }); });
  await waitFor(() => expect(b.classList.contains("is-current")).toBe(true));
  await act(async () => { await transport.call({ op: "window.patch_state", window_id: "viewer-window", patch: { current: "c" } }); });
  await waitFor(() => expect(b.classList.contains("is-current")).toBe(true));
});
it("느린 선택 응답이 뒤에서 고른 현재 칸을 덮지 않고 전송 뒤 외부 변경은 반영한다", async () => {
  const items = ["a", "b"].map(key => ({ key, title: key }));
  const { calls, transport, originalCall } = setup({ type: "list", layout: "grid", selection: "multiple",
    selected: { state: "choice" }, current: { state: "current" }, items,
    on_select: [{ set_state: "choice", value: { expr: "$event" } }, { set_state: "current", value: { expr: "$item.key" } }] } as unknown as Block,
    { choice: [], current: null }, 50);
  const a = await screen.findByRole("option", { name: "a" });
  const b = screen.getByRole("option", { name: "b" });
  let releaseA!: () => void, releaseB!: () => void;
  const pendingA = new Promise<void>(resolve => { releaseA = resolve; });
  const pendingB = new Promise<void>(resolve => { releaseB = resolve; });
  calls.mockImplementation(async request => {
    if (request.op === "data.act" && request.pointer.endsWith("on_select")) {
      if ((request.item as { key?: string } | undefined)?.key === "a") await pendingA;
      else await pendingB;
    }
    return originalCall(request);
  });
  fireEvent.click(a, { ctrlKey: true });
  fireEvent.click(b, { ctrlKey: true });
  expect(b.classList.contains("is-current")).toBe(true);
  await act(async () => { releaseA(); });
  await waitFor(async () => {
    const state = await originalCall({ op: "state.get" });
    expect(state.op === "state.get" && state.snapshot.shared.windows[0].state.current).toBe("a");
    expect(calls).toHaveBeenCalledWith(expect.objectContaining({ op: "data.act", item: items[1] }));
  });
  expect(b.classList.contains("is-current")).toBe(true);
  await act(async () => { releaseB(); });
  await waitFor(async () => {
    const state = await originalCall({ op: "state.get" });
    expect(state.op === "state.get" && state.snapshot.shared.windows[0].state.current).toBe("b");
  });
  await waitFor(() => expect(b.classList.contains("is-current")).toBe(true));
  await act(async () => { await transport.call({ op: "window.patch_state", window_id: "viewer-window", patch: { current: "a" } }); });
  await waitFor(() => expect(a.classList.contains("is-current")).toBe(true));
});
it("다중 선택 목록을 다시 열면 현재 칸을 바인딩에서 복원한다", async () => {
  const ui = { type: "list", layout: "grid", selection: "multiple", selected: { state: "choice" }, current: { state: "current" },
    items: ["a", "b"].map(key => ({ key, title: key })), on_select: { set_state: "choice" } } as unknown as Block;
  const state = { choice: ["a", "b"], current: "a" };
  setup(ui, state, 50);
  expect((await screen.findByRole("option", { name: "a" })).classList.contains("is-current")).toBe(true);
  cleanup();
  setup(ui, state, 50);
  const restored = await screen.findByRole("option", { name: "a" });
  expect(restored.classList.contains("is-current")).toBe(true);
  expect(restored.tabIndex).toBe(0);
});
it("식으로 받은 현재 칸도 초기 키보드 진입점이 된다", async () => {
  setup({ type: "list", layout: "grid", selection: "multiple", selected: { state: "choice" }, current: { expr: "$state.current" },
    items: ["a", "b"].map(key => ({ key, title: key })), on_select: { set_state: "choice" } } as unknown as Block,
    { choice: ["a", "b"], current: "a" }, 50);
  const a = await screen.findByRole("option", { name: "a" });
  await waitFor(() => expect(a.classList.contains("is-current")).toBe(true));
  await waitFor(() => expect(a.tabIndex).toBe(0));
});
it("선택 밖의 현재 키는 무시하고 선택 배열의 마지막 키를 쓴다", async () => {
  setup({ type: "list", layout: "grid", selection: "multiple", selected: { state: "choice" }, current: { state: "current" },
    items: ["a", "b", "c"].map(key => ({ key, title: key })), on_select: { set_state: "choice" } } as unknown as Block,
    { choice: ["b", "a"], current: "c" }, 50);
  const a = await screen.findByRole("option", { name: "a" });
  expect(a.classList.contains("is-current")).toBe(true);
  expect(a.tabIndex).toBe(0);
});
it("앱이 현재 칸을 바꾸면 그 칸으로 키보드 기준을 옮긴다", async () => {
  const keys = Array.from({ length: 60 }, (_, index) => `k${String(index).padStart(2, "0")}`);
  const items = keys.map(key => ({ key, title: key }));
  const { transport } = setup({ type: "list", layout: "grid", selection: "multiple", selected: { state: "choice" }, current: { state: "current" },
    items, on_select: { set_state: "choice" } } as unknown as Block, { choice: [keys[0]], current: keys[0] }, 50);
  const first = await screen.findByRole("option", { name: keys[0] });
  expect(first.tabIndex).toBe(0);
  await act(async () => { await transport.call({ op: "window.patch_state", window_id: "viewer-window", patch: { choice: [keys[55]], current: keys[55] } }); });
  const target = await screen.findByRole("option", { name: keys[55] });
  await waitFor(() => expect(target.classList.contains("is-current")).toBe(true));
  await waitFor(() => expect(target.tabIndex).toBe(0));
  expect(first.tabIndex).toBe(-1);
});
it.each(["rows", "grid"] as const)("%s 목록은 실제 목록 틀에 로딩 뼈대를 그린다", async (layout) => {
  const { transport } = setup({ type: "list", layout, grouped: true, item_width: "small", items: { expr: "[]" } } as Block);
  await screen.findByText("없음", { exact: true });
  act(() => transport.emit({ event: "data.update", window_id: "viewer-window", view: { sources: {}, values: { "/ui/items": { status: "loading" } } } }));
  const loading = await screen.findByRole("status", { name: "불러오는 중" });
  expect(loading.classList.contains("ks-list")).toBe(true);
  expect(loading.querySelector(".ks-view-group")).not.toBeNull();
  expect(loading.querySelectorAll(layout === "grid" ? ".ks-list-grid-row > .ks-list-card .ks-media-thumbnail.is-loading" : ".ks-row.ks-list-row")).toHaveLength(layout === "grid" ? 12 : 8);
  if (layout === "grid") expect(loading.style.getPropertyValue("--ks-list-grid-width")).toContain("small");
});
it.each(["tree", "table-rows", "table-columns"] as const)("%s 로딩은 여덟 행의 뼈대를 그린다", async (kind) => {
  const table = kind.startsWith("table");
  const block = table
    ? { type: "table", rows: { expr: "[]" }, columns: { expr: "[]" } }
    : { type: "tree", items: { expr: "[]" } };
  const { transport } = setup(block as Block);
  await screen.findByText("없음", { exact: true });
  const key = kind === "tree" ? "items" : kind === "table-rows" ? "rows" : "columns";
  act(() => transport.emit({ event: "data.update", window_id: "viewer-window", view: { sources: {}, values: { [`/ui/${key}`]: { status: "loading" } } } }));
  const loading = await screen.findByRole("status", { name: "불러오는 중" });
  expect(loading.querySelectorAll(".ks-row")).toHaveLength(8);
  if (table) {
    expect(loading.classList.contains("ks-table-scroll")).toBe(true);
    expect(loading.querySelector(".ks-table-header .ks-data-skeleton i")).not.toBeNull();
    expect(loading.querySelectorAll(".ks-table-row")).toHaveLength(8);
  } else {
    expect(loading.classList.contains("ks-data-tree")).toBe(true);
    expect(loading.querySelectorAll(".ks-file-tree-row")).toHaveLength(8);
  }
});
it("누른 칸과 다른 빈 곳에 놓으면 선택을 지우지 않고 빈 곳을 누르면 초점을 유지한다", async () => {
  const { calls } = setup({ type: "list", layout: "grid", selection: "multiple", selected: { state: "choice" },
    items: [{ key: "a", title: "a" }, { key: "b", title: "b" }], on_select: { set_state: "choice" } } as unknown as Block, { choice: ["a"] }, 49);
  const a = await screen.findByRole("option", { name: "a" });
  const list = screen.getByRole("listbox");
  fireEvent.mouseDown(a); fireEvent.click(list);
  expect(calls.mock.calls.filter(([c]) => c.op === "data.act")).toHaveLength(0);
  fireEvent.mouseDown(list); fireEvent.click(list);
  await waitFor(() => expect(calls).toHaveBeenCalledWith(expect.objectContaining({ op: "data.act", event: [] })));
  expect(document.activeElement).toBe(a);
  fireEvent.keyDown(a, { key: "a", ctrlKey: true });
  await waitFor(() => expect(calls).toHaveBeenCalledWith(expect.objectContaining({ op: "data.act", event: ["a", "b"] })));
});
it.each(["single", "multiple"] as const)("%s에서 고를 수 없는 칸의 두 번째 누름은 열지 않는다", async (selection) => {
  const { calls } = setup({ type: "list", selection, selected: { state: "choice" }, items: [{ key: "folder", title: "폴더", selectable: false }],
    on_select: { set_state: "choice" }, on_activate: { set_state: "opened" } } as unknown as Block, { choice: selection === "multiple" ? [] : null, opened: null }, 49);
  const folder = await screen.findByRole("option", { name: "폴더" });
  fireEvent.click(folder, { detail: 1 }); fireEvent.click(folder, { detail: 2 });
  await waitFor(() => expect(calls.mock.calls.filter(([c]) => c.op === "data.act" && c.pointer.endsWith("on_activate"))).toHaveLength(1));
});
it("앱이 선택을 바꾸면 이전 현재 칸 대신 남은 마지막 칸을 표시한다", async () => {
  const { transport } = setup({ type: "list", layout: "grid", selection: "multiple", selected: { state: "choice" },
    items: [{ key: "a", title: "a" }, { key: "b", title: "b" }], on_select: { set_state: "choice" } } as unknown as Block, { choice: [] }, 49);
  const a = await screen.findByRole("option", { name: "a" });
  const b = screen.getByRole("option", { name: "b" });
  fireEvent.click(a);
  await waitFor(() => expect(a.classList.contains("is-current")).toBe(true));
  await act(async () => { await transport.call({ op: "window.patch_state", window_id: "viewer-window", patch: { choice: ["b"] } }); });
  await waitFor(() => expect(b.classList.contains("is-current")).toBe(true));
  expect(a.classList.contains("is-current")).toBe(false);
});
it.each(["single", "multiple"] as const)("%s에서 고르기 뒤 활성화하며 수정 키와 이동은 활성화하지 않는다", async (selection) => {
  const { calls, originalCall } = setup({ type: "list", selection, selected: { state: "choice" }, items: [{ key: "a", title: "a" }, { key: "b", title: "b" }],
    on_select: { set_state: "choice" }, on_activate: { set_state: "opened" } } as unknown as Block, { choice: selection === "multiple" ? [] : null, opened: null }, 49);
  const a = await screen.findByRole("option", { name: "a" });
  let release!: () => void;
  const pending = new Promise<void>((resolve) => { release = resolve; });
  calls.mockImplementationOnce(async (request) => { await pending; return originalCall(request); });
  fireEvent.click(a, { detail: 1 });
  await waitFor(() => expect(calls.mock.calls.flatMap(([c]) => c.op === "data.act" ? [c.pointer] : [])).toEqual(["/ui/on_select"]));
  await act(async () => { release(); await pending; });
  await waitFor(() => expect(calls.mock.calls.flatMap(([c]) => c.op === "data.act" ? [c.pointer] : [])).toEqual(["/ui/on_select", "/ui/on_activate"]));
  fireEvent.click(a, { detail: 2 }); fireEvent.click(a, { ctrlKey: true, detail: 1 });
  fireEvent.keyDown(a, { key: "ArrowDown" });
  await new Promise((resolve) => setTimeout(resolve, 50));
  expect(calls.mock.calls.filter(([c]) => c.op === "data.act" && c.pointer.endsWith("on_activate"))).toHaveLength(1);
  fireEvent.keyDown(a, { key: "Enter" });
  await waitFor(() => expect(calls.mock.calls.filter(([c]) => c.op === "data.act" && c.pointer.endsWith("on_activate"))).toHaveLength(2));
  act(() => a.focus());
  await userEvent.keyboard(" ");
  await waitFor(() => expect(calls.mock.calls.filter(([c]) => c.op === "data.act" && c.pointer.endsWith("on_activate"))).toHaveLength(3));
});
it.each(["single", "multiple"] as const)("%s의 느린 열기는 다음 선택보다 먼저 끝나고 일반 단추도 기다린다", async (selection) => {
  const items = ["a", "b", "c"].map(key => ({ key, title: key }));
  const { calls, originalCall } = setup({ type: "stack", children: [
    { type: "list", selection, selected: { state: "choice" }, items, on_select: { set_state: "choice" }, on_activate: { set_state: "opened" } },
    { type: "button", label: "확인", on_click: { set_state: "confirmed" } },
  ] } as unknown as Block, { choice: selection === "multiple" ? [] : null, opened: null, confirmed: null }, 49);
  const a = await screen.findByRole("option", { name: "a" });
  let release!: () => void;
  const pending = new Promise<void>(resolve => { release = resolve; });
  calls.mockImplementation(async request => {
    if (request.op === "data.act" && request.pointer.endsWith("on_activate") && request.event === "a") await pending;
    return originalCall(request);
  });
  fireEvent.click(a);
  await waitFor(() => expect(calls.mock.calls.some(([c]) => c.op === "data.act" && c.pointer.endsWith("on_activate"))).toBe(true));
  fireEvent.click(screen.getByRole("option", { name: "b" }));
  fireEvent.click(screen.getByRole("button", { name: "확인" }));
  await act(async () => { await new Promise(resolve => setTimeout(resolve, 30)); });
  expect(calls.mock.calls.filter(([c]) => c.op === "data.act")).toHaveLength(2);
  await act(async () => { release(); });
  await waitFor(() => expect(calls.mock.calls.filter(([c]) => c.op === "data.act")).toHaveLength(5));
  expect(calls.mock.calls.flatMap(([c]) => c.op === "data.act" ? [c.pointer.split("/").at(-1)] : [])).toEqual(["on_select", "on_activate", "on_select", "on_activate", "on_click"]);
});
it("합친 키 이동 사이의 열기는 남겨 둔다", async () => {
  const items = ["a", "b", "c", "d"].map(key => ({ key, title: key }));
  const { calls, originalCall } = setup({ type: "list", selection: "multiple", selected: { state: "choice" }, items,
    on_select: { set_state: "choice" }, on_activate: { set_state: "opened" } } as unknown as Block, { choice: [], opened: null }, 49);
  const a = await screen.findByRole("option", { name: "a" });
  let release!: () => void;
  const pending = new Promise<void>(resolve => { release = resolve; });
  calls.mockImplementationOnce(async request => { await pending; return originalCall(request); });
  fireEvent.click(a);
  fireEvent.keyDown(a, { key: "ArrowDown" });
  fireEvent.click(screen.getByRole("option", { name: "c" }));
  fireEvent.keyDown(screen.getByRole("option", { name: "c" }), { key: "ArrowDown" });
  await act(async () => { release(); });
  await waitFor(() => expect(calls.mock.calls.filter(([c]) => c.op === "data.act")).toHaveLength(6));
  expect(calls.mock.calls.flatMap(([c]) => c.op === "data.act" && c.pointer.endsWith("on_activate") ? [c.event] : [])).toEqual(["a", "c"]);
});
it("열기 없는 single은 앞 응답을 기다리지 않고 원래대로 선택을 보낸다", async () => {
  const { calls, originalCall } = setup({ type: "list", items: [{ key: "a", title: "a" }, { key: "b", title: "b" }], on_select: { set_state: "choice" } } as Block, { choice: null });
  const a = await screen.findByRole("option", { name: "a" });
  let release!: () => void;
  const pending = new Promise<void>(resolve => { release = resolve; });
  calls.mockImplementationOnce(async request => { await pending; return originalCall(request); });
  fireEvent.click(a); fireEvent.click(screen.getByRole("option", { name: "b" }));
  await waitFor(() => expect(calls.mock.calls.filter(([c]) => c.op === "data.act")).toHaveLength(2));
  await act(async () => { release(); });
});
it("화면 밖에 유지된 초점 칸으로 배경 누름 뒤 돌아간다", async () => {
  setup({ type: "list", selection: "multiple", items: Array.from({ length: 80 }, (_, i) => ({ key: String(i), title: `항목 ${i}` })), selected: { state: "choice" }, on_select: { set_state: "choice" } } as unknown as Block, { choice: ["0"] }, 49);
  const first = await screen.findByRole("option", { name: "항목 0" });
  const list = screen.getByRole("listbox");
  act(() => { list.scrollTop = 2000; fireEvent.scroll(list); });
  fireEvent.mouseDown(list); fireEvent.mouseUp(list);
  expect(document.activeElement).toBe(first);
  expect(list.scrollTop).toBe(2000);
});
function otherStoreItems(icon: unknown) {
  const app = JSON.parse(storeDefinitionText);
  // 분류 도구 막대가 늘어도 찾을 수 있게 자리 번호 대신 목록 식의 표지로 고른다.
  const storeList = app.ui.children[1].children
    .map((child: { child?: { items?: { expr?: string } } }) => child.child)
    .find((child: { items?: { expr?: string } } | undefined) => child?.items?.expr?.includes('"other-stores"')) as { items: { expr: string } } | undefined;
  if (storeList === undefined) throw new Error("앱스토어 정의에서 스토어 목록을 찾지 못했습니다");
  return jsonata(storeList.items.expr).evaluate({}, {
    state: { category: "__installed", query: "" }, data: { catalog: { stores: [] } },
    apps: [{ id: "notes", name: "남은 앱", icon, origin: { store_url: "http://removed" } }],
  });
}
it("그 밖의 스토어 타일은 앱 자신의 아이콘을 그린다", async () => {
  vi.stubGlobal("ResizeObserver", class { observe() {} unobserve() {} disconnect() {} });
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockReturnValue(new DOMRect(0, 0, 32, 32));
  const svg = '<svg xmlns="http://www.w3.org/2000/svg" fill="none" stroke="currentColor"><path d="M0 0h24"/></svg>';
  const icon = { app_icon: "notes", app_version: 1 };
  const items = await otherStoreItems(icon);
  expect(items[0].items[0].image).toEqual(icon);
  setup({ type: "list", layout: "icons", grouped: true, items }, {}, 43, { notes: `data:image/svg+xml;base64,${btoa(svg)}` });
  const tile = await screen.findByRole("option", { name: "남은 앱" });
  await waitFor(() => expect((tile.querySelector("span.ks-app-icon") as HTMLElement)?.style.mask).toContain("data:image/svg+xml"));
  vi.unstubAllGlobals();
});
it("그 밖의 스토어 타일은 앱 아이콘을 그릴 수 없으면 기본 격자를 그린다", async () => {
  vi.stubGlobal("ResizeObserver", class { observe() {} unobserve() {} disconnect() {} });
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockReturnValue(new DOMRect(0, 0, 32, 32));
  const items = await otherStoreItems({ app_icon: "notes", app_version: 1 });
  const iconless = { key: "plain", title: "아이콘 없는 앱" };
  setup({ type: "list", layout: "icons", grouped: true,
          items: [{ ...items[0], items: [...items[0].items, iconless] }] }, {}, 43);
  const failed = await screen.findByRole("option", { name: "남은 앱" });
  const plain = await screen.findByRole("option", { name: "아이콘 없는 앱" });
  await waitFor(() => expect(failed.querySelector(".lucide-layout-grid")).not.toBeNull());
  expect(failed.querySelector(".lucide-image-off")).toBeNull();
  // 실패한 앱 아이콘 칸은 아이콘 없는 칸과 같은 그림 요소를 그대로 쓴다.
  const drawn = (tile: HTMLElement) => tile.querySelector(".ks-icon-tile-icon")!.firstElementChild!;
  expect(drawn(failed).tagName).toBe(drawn(plain).tagName);
  expect(drawn(failed).getAttribute("class")).toBe(drawn(plain).getAttribute("class"));
  expect(failed.querySelector(".ks-media-thumbnail")).toBeNull();
  expect(failed.querySelector("[title]")).toBeNull();
  vi.unstubAllGlobals();
});
it("여러 항목 선택은 묶음을 넘어 순서대로 선택하고 고를 수 없는 항목을 연다", async () => {
  const items = ["a", "b", "c", "d"].map((key) => ({ key, title: key }));
  const folder = { key: "folder", title: "폴더", selectable: false };
  const { calls } = setup({ type: "list", selection: "multiple", selected: { state: "choice" },
    grouped: true, items: [{ title: "첫째", items: items.slice(0, 2) }, { title: "둘째", items: [folder, ...items.slice(2)] }],
    on_select: { set_state: "choice" }, on_activate: { set_state: "opened" } } as unknown as Block, { choice: [], opened: null }, 49);
  const b = await screen.findByRole("option", { name: "b" });
  fireEvent.click(b);
  await waitFor(() => expect(calls).toHaveBeenCalledWith(expect.objectContaining({ op: "data.act", event: ["b"], item: items[1] })));
  fireEvent.click(screen.getByRole("option", { name: "d" }), { ctrlKey: true });
  await waitFor(() => expect(calls).toHaveBeenCalledWith(expect.objectContaining({ op: "data.act", event: ["b", "d"], item: items[3] })));
  fireEvent.click(screen.getByRole("option", { name: "a" }), { shiftKey: true });
  await waitFor(() => expect(calls).toHaveBeenCalledWith(expect.objectContaining({ op: "data.act", event: ["a", "b", "c", "d"], item: items[0] })));
  fireEvent.click(b, { shiftKey: true });
  await waitFor(() => expect(calls).toHaveBeenCalledWith(expect.objectContaining({ op: "data.act", event: ["b", "c", "d"], item: items[1] })));
  fireEvent.click(screen.getByRole("option", { name: "d" }), { ctrlKey: true });
  await waitFor(() => expect(calls).toHaveBeenCalledWith(expect.objectContaining({ op: "data.act", event: ["b", "c"], item: items[2] })));
  fireEvent.keyDown(b, { key: "a", ctrlKey: true });
  await waitFor(() => expect(calls).toHaveBeenCalledWith(expect.objectContaining({ op: "data.act", event: ["a", "b", "c", "d"] })));
  fireEvent.keyDown(b, { key: "Escape" });
  await waitFor(() => expect(calls).toHaveBeenCalledWith(expect.objectContaining({ op: "data.act", event: [], item: null })));
  const escape = new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true });
  b.dispatchEvent(escape);
  expect(escape.defaultPrevented).toBe(false);
  fireEvent.click(screen.getByRole("option", { name: "폴더" }));
  await waitFor(() => expect(calls).toHaveBeenCalledWith(expect.objectContaining({ op: "data.act", pointer: "/ui/on_activate", event: "folder", item: folder })));
  expect(screen.getByRole("option", { name: "폴더" }).hasAttribute("aria-selected")).toBe(false);
});
it("여러 선택의 키 이동과 빈 배경은 선택을 바꾼다", async () => {
  const items = ["a", "b", "c"].map((key) => ({ key, title: key }));
  const { calls } = setup({ type: "list", selection: "multiple", selected: { state: "choice" }, items,
    on_select: { set_state: "choice" } } as unknown as Block, { choice: [] }, 49);
  const a = await screen.findByRole("option", { name: "a" });
  fireEvent.click(a);
  fireEvent.keyDown(a, { key: "ArrowDown", shiftKey: true });
  await waitFor(() => expect(calls).toHaveBeenCalledWith(expect.objectContaining({ op: "data.act", event: ["a", "b"], item: items[1] })));
  fireEvent.mouseDown(screen.getByRole("listbox"));
  fireEvent.click(screen.getByRole("listbox"));
  await waitFor(() => expect(calls).toHaveBeenCalledWith(expect.objectContaining({ op: "data.act", event: [], item: null })));
});
it("응답이 느릴 때 연속 Ctrl 선택을 순서대로 보낸다", async () => {
  const items = ["b", "d"].map((key) => ({ key, title: key }));
  const { calls, originalCall } = setup({ type: "list", selection: "multiple", selected: { state: "choice" }, items,
    on_select: { set_state: "choice" } } as unknown as Block, { choice: [] }, 49);
  const b = await screen.findByRole("option", { name: "b" });
  let release!: () => void;
  const delayed = new Promise<void>((resolve) => { release = resolve; });
  calls.mockImplementationOnce(async (request) => { await delayed; return originalCall(request); });
  fireEvent.click(b);
  fireEvent.click(screen.getByRole("option", { name: "d" }), { ctrlKey: true });
  expect(screen.getByRole("option", { name: "d" }).getAttribute("aria-selected")).toBe("true");
  await act(async () => { release(); await delayed; });
  await waitFor(() => expect(calls).toHaveBeenCalledWith(expect.objectContaining({ op: "data.act", event: ["b", "d"], item: items[1] })));
});
it("한 칸을 고르면 관계없는 칸은 다시 그리지 않는다", async () => {
  const items = ["a", "b", "c"].map((key) => ({ key, title: key, image: { asset: key } }));
  setup({ type: "list", layout: "grid", selection: "multiple", selected: { state: "choice" }, items,
    on_select: { set_state: "choice" } } as unknown as Block, { choice: [] }, 49);
  const b = await screen.findByRole("option", { name: "b" });
  const before = mediaRenders.get("c");
  fireEvent.click(b);
  await waitFor(() => expect(b.getAttribute("aria-selected")).toBe("true"));
  expect(mediaRenders.get("c")).toBe(before);
});
it("앵커가 없을 때 Shift 누름은 누르기 전 초점에서 범위를 잡는다", async () => {
  const items = ["a", "b", "c", "d"].map((key) => ({ key, title: key }));
  const { calls } = setup({ type: "list", selection: "multiple", selected: { state: "choice" }, items,
    on_select: { set_state: "choice" } } as unknown as Block, { choice: ["b"] }, 49);
  const b = await screen.findByRole("option", { name: "b" });
  const d = screen.getByRole("option", { name: "d" });
  act(() => b.focus());
  fireEvent.mouseDown(d, { shiftKey: true });
  act(() => d.focus());
  fireEvent.click(d, { shiftKey: true });
  await waitFor(() => expect(calls).toHaveBeenCalledWith(expect.objectContaining({ op: "data.act", event: ["b", "c", "d"], item: items[3] })));
});
it("선택 불가 칸으로 범위를 옮기면 초점만 옮기고 활성화는 Enter로 한다", async () => {
  const a = { key: "a", title: "a" };
  const folder = { key: "folder", title: "폴더", selectable: false };
  const { calls } = setup({ type: "list", selection: "multiple", selected: { state: "choice" }, items: [a, folder, { key: "b", title: "b" }],
    on_select: { set_state: "choice" }, on_activate: { set_state: "opened" } } as unknown as Block, { choice: [], opened: null }, 49);
  const first = await screen.findByRole("option", { name: "a" });
  fireEvent.click(first);
  fireEvent.keyDown(first, { key: "ArrowDown", shiftKey: true });
  await waitFor(() => expect(calls.mock.calls.filter(([call]) => call.op === "data.act" && call.pointer === "/ui/on_select")).toHaveLength(2));
  expect(calls.mock.calls.filter(([call]) => call.op === "data.act" && call.pointer === "/ui/on_select").at(-1)?.[0]).toEqual(expect.objectContaining({ event: ["a"], item: a }));
  const target = screen.getByRole("option", { name: "폴더" });
  expect(document.activeElement).toBe(target);
  fireEvent.click(target, { ctrlKey: true });
  const activations = calls.mock.calls.filter(([call]) => call.op === "data.act" && call.pointer === "/ui/on_activate").length;
  expect(activations).toBe(1);
  fireEvent.keyDown(target, { key: "Enter" });
  await waitFor(() => expect(calls).toHaveBeenCalledWith(expect.objectContaining({ op: "data.act", pointer: "/ui/on_activate", event: "folder", item: folder })));
});
it("허용된 모든 아이콘 이름은 접근성 트리에서 숨긴 SVG를 그린다", () => {
  const { container } = render(<>{ICON_NAMES.map(name => <DataIcon key={name} name={name} />)}</>);
  expect(container.querySelectorAll('svg[aria-hidden="true"]')).toHaveLength(ICON_NAMES.length);
  for (const name of ["scaling", "rotate-cw-square", "crop", "grid-2x2", "shrink", "package", "image-down", "file-output", "arrow-right-left", "pipette", "paint-bucket", "blend", "stamp", "scan-text", "qr-code"]) {
    expect(ICON_NAMES).toContain(name);
  }
});
it.each(["rows", "grid", "icons"] as const)("%s 목록은 아이콘을 해당 배치에 그린다", async (layout) => {
  setup({ type: "list", layout, items: [{ key: "a", title: "자르기", icon: "crop" }] } as unknown as Block);
  const row = await screen.findByRole("option", { name: "자르기" });
  const svg = row.querySelector(".lucide-crop");
  expect(svg?.getAttribute("aria-hidden")).toBe("true");
  if (layout === "grid") expect(svg?.closest(".ks-media-thumbnail")).not.toBeNull();
  if (layout === "rows") expect(svg?.closest(".ks-media-thumbnail")).toBeNull();
});
it.each(["rows", "grid", "icons"] as const)("%s의 그림과 아이콘 우선순위를 지킨다", async (layout) => {
  setup({ type: "list", layout, items: [{ key: "a", title: "그림과 아이콘", icon: "crop", image: { asset: "photo" }, color: "#abcdef" }] } as unknown as Block);
  const row = await screen.findByRole("option", { name: "그림과 아이콘" });
  expect(Boolean(row.querySelector(".lucide-crop"))).toBe(layout === "rows");
  expect(Boolean(row.querySelector(".ks-media-thumbnail"))).toBe(layout !== "rows");
  expect(row.querySelector(".ks-list-color")).toBeNull();
});
it.each(["list", "grid"] as const)("%s 목록은 image_shape circle이면 그림을 원으로 그린다", async (layout) => {
  setup({ type: "list", ...(layout === "grid" ? { layout } : {}), image_shape: "circle", items: [{ key: "a", title: "원 그림", image: { asset: "photo" } }] });
  const row = await screen.findByRole("option", { name: "원 그림" });
  expect(row.querySelector(".ks-media-thumbnail.is-circle")).not.toBeNull();
  cleanup();
  setup({ type: "list", ...(layout === "grid" ? { layout } : {}), items: [{ key: "a", title: "네모 그림", image: { asset: "photo" } }] });
  const plain = await screen.findByRole("option", { name: "네모 그림" });
  expect(plain.querySelector(".ks-media-thumbnail")).not.toBeNull();
  expect(plain.querySelector(".ks-media-thumbnail.is-circle")).toBeNull();
});
it.each(["rows", "grid", "icons"] as const)("%s의 SVG는 아이콘 배치에서만 테마색으로 칠한다", async (layout) => {
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockReturnValue(new DOMRect(0, 0, 32, 32));
  const svg = '<svg xmlns="http://www.w3.org/2000/svg" fill="none" stroke="currentColor"><path d="M0 0h24"/></svg>';
  setup({ type: "list", layout, items: [{ key: "a", title: "단색 앱", image: { asset: "logo" } }] }, {}, 30,
    { logo: `data:image/svg+xml;base64,${btoa(svg)}` });
  const row = await screen.findByRole("option", { name: "단색 앱" });
  await waitFor(() => expect(row.querySelector(layout === "icons" ? "span.ks-app-icon" : "img")).not.toBeNull());
  if (layout === "icons") expect((row.querySelector(".ks-app-icon") as HTMLElement).style.mask).toContain("data:image/svg+xml");
});
it.each(["list", "grid"] as const)("%s 목록은 배지와 날짜의 순서를 유지한다", async (layout) => {
  vi.stubGlobal("ResizeObserver", class { observe() {} unobserve() {} disconnect() {} });
  setup({ type: "list", ...(layout === "grid" ? { layout } : {}), items: [{ key: "a", title: "항목", meta: "날짜", badges: [{ text: "표식" }] }] });
  const row = await screen.findByRole("option", { name: "항목" });
  const text = row.textContent ?? "";
  expect(text.indexOf("표식") < text.indexOf("날짜")).toBe(layout === "list");
  vi.unstubAllGlobals();
});
it("아이콘 목록은 이름만 보이고 선택할 때 원래 항목을 보낸다", async () => {
  vi.stubGlobal("ResizeObserver", class { observe() {} unobserve() {} disconnect() {} });
  const item = { key: "a", title: "계산기 플러스", subtitle: "설명", meta: "날짜", color: "#abcdef", badges: [{ text: "표식" }] };
  const { calls } = setup({ type: "list", layout: "icons", items: [item], on_select: { set_state: "choice" } } as unknown as Block, { choice: null });
  const tile = await screen.findByRole("option", { name: item.title });
  expect(tile.classList.contains("ks-icon-tile")).toBe(true);
  expect(tile.querySelector(".lucide-layout-grid")).not.toBeNull();
  expect(tile.textContent).toBe(item.title);
  fireEvent.click(tile);
  await waitFor(() => expect(calls).toHaveBeenCalledWith(expect.objectContaining({ op: "data.act", event: "a", item })));
  vi.unstubAllGlobals();
});
it("아이콘 목록은 항목의 점 표시를 아이콘 타일에 전한다", async () => {
  vi.stubGlobal("ResizeObserver", class { observe() {} unobserve() {} disconnect() {} });
  const items = [{ key: "a", title: "새 판", dot: true }, { key: "b", title: "그대로" }];
  setup({ type: "list", layout: "icons", items } as unknown as Block, {});
  const marked = await screen.findByRole("option", { name: "새 판" });
  const plain = await screen.findByRole("option", { name: "그대로" });
  expect(marked.querySelector(".ks-icon-tile-icon.ks-badge-anchor .ks-badge.is-count.is-dot")).not.toBeNull();
  expect(plain.querySelector(".is-dot")).toBeNull();
  vi.unstubAllGlobals();
});
it.each([[360, 6], [1000, 18]])("%i 폭의 초기 아이콘 뼈대는 두 줄과 한 줄 이름을 쓴다", async (width, count) => {
  vi.stubGlobal("ResizeObserver", class { observe() {} unobserve() {} disconnect() {} });
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(width);
  const { transport } = setup({ type: "list", layout: "icons", items: { expr: "[]" } });
  await screen.findByText("없음", { exact: true });
  await act(async () => transport.emit({ event: "data.update", window_id: "viewer-window", view: { sources: {}, values: { "/ui/items": { status: "loading" } } } }));
  const loading = await screen.findByRole("status", { name: "불러오는 중" });
  expect(loading.querySelectorAll(".ks-icon-tile-skeleton")).toHaveLength(count);
  for (const name of loading.querySelectorAll(".ks-icon-skeleton-name")) expect(name.children).toHaveLength(1);
  vi.unstubAllGlobals();
});
it("묶인 아이콘 목록은 격자 뼈대 앞에 묶음 머리 자리를 둔다", async () => {
  vi.stubGlobal("ResizeObserver", class { observe() {} unobserve() {} disconnect() {} });
  const { transport } = setup({ type: "list", grouped: true, layout: "icons", items: { expr: "[]" } });
  await screen.findByText("없음", { exact: true });
  await act(async () => transport.emit({ event: "data.update", window_id: "viewer-window", view: { sources: {}, values: { "/ui/items": { status: "loading" } } } }));
  const loading = await screen.findByRole("status", { name: "불러오는 중" });
  expect(loading.closest(".ks-list")?.querySelector(".ks-view-group .ks-data-skeleton i")).not.toBeNull();
  vi.unstubAllGlobals();
});
it("moves through grouped list entries and selects the focused item", async () => {
  const { calls } = setup({ type: "list", grouped: true, items: [{ title: "묶음", items: [{ key: "a", title: "하나" }, { key: "b", title: "둘" }] }], on_select: { set_state: "choice" } }, { choice: null });
  const first = await screen.findByRole("option", { name: "하나" });
  first.focus();
  fireEvent.keyDown(first, { key: "ArrowDown" });
  expect(document.activeElement?.textContent).toContain("둘");
  expect(calls.mock.calls.filter(([call]) => call.op === "data.act")).toHaveLength(0);
  fireEvent.keyDown(document.activeElement!, { key: "Enter" });
  await waitFor(() => expect(calls).toHaveBeenCalledWith(expect.objectContaining({ op: "data.act", pointer: "/ui/on_select", event: "b", item: { key: "b", title: "둘" } })));
});
it.each(["rows", "icons"] as const)("%s 묶음은 상태와 선언된 동작을 항목 사이에 보인다", async (layout) => {
  const failed = { key: "second", title: "둘째", items: [], status: { state: "error", message: "자료에 닿을 수 없습니다", code: "SOURCE_FAILED" }, action: "retry", address: "local" };
  const { calls } = setup({ type: "list", layout, grouped: true, items: [
    { key: "first", title: "첫째", items: [{ key: "one", title: "항목" }] }, failed,
    { key: "third", title: "셋째", items: [], status: { state: "empty", message: "비어 있습니다" } },
  ], group_actions: [{ key: "retry", label: "다시 받기", on_click: [{ set_state: "choice", value: { expr: "$item.address" } }] }] } as unknown as Block, { choice: null }, 43);
  expect(await screen.findByText("자료에 닿을 수 없습니다")).toBeTruthy();
  const status = screen.getByText("자료에 닿을 수 없습니다").closest(".ks-list-group-status")!;
  expect(status.closest(".ks-load-more")).not.toBeNull();
  expect(status.getAttribute("data-layout")).toBe("row");
  expect(status.querySelector("svg")?.getAttribute("width")).toBe(String(ICON_SIZE.inline));
  expect(screen.getByText("SOURCE_FAILED")).toBeTruthy();
  expect(screen.getByText("비어 있습니다")).toBeTruthy();
  const button = screen.getByRole("button", { name: "다시 받기" });
  expect(button.tabIndex).toBe(0);
  fireEvent.click(button);
  await waitFor(() => expect(calls).toHaveBeenCalledWith(expect.objectContaining({ op: "data.act", pointer: "/ui/group_actions/0/on_click", event: "retry", item: failed })));
});
it("항목이 없는 상태 묶음은 남고 알 수 없는 동작은 실행되지 않는다", async () => {
  setup({ type: "list", grouped: true, items: [{ title: "이전 빈 묶음", items: [] }, { title: "빈 묶음", items: [], status: { state: "empty", message: "자료 없음" }, action: "unknown" }], group_actions: [] } as unknown as Block, {}, 43);
  expect(await screen.findByText("빈 묶음")).toBeTruthy();
  expect(screen.queryByText("이전 빈 묶음")).toBeNull();
  expect(screen.getByText("자료 없음")).toBeTruthy();
  expect(screen.queryByRole("button")).toBeNull();
});
it("초점 이동 선택은 묶음 경계를 넘어 다음 항목을 한 번 고른다", async () => {
  const item = { key: "b", title: "둘", subtitle: "다음 묶음" };
  const { calls } = setup({ type: "list", grouped: true, select_on_focus: true, items: [
    { title: "첫 묶음", items: [{ key: "a", title: "하나" }] },
    { title: "빈 묶음", items: [], status: { state: "empty", message: "자료 없음" } },
    { title: "둘째 묶음", items: [item] },
  ], group_actions: [], on_select: { set_state: "choice" } } as unknown as Block, { choice: null }, 44);
  const first = await screen.findByRole("option", { name: "하나" });
  expect(screen.getByText("자료 없음")).toBeTruthy();
  first.focus();
  fireEvent.keyDown(first, { key: "ArrowUp" });
  expect(calls.mock.calls.filter(([call]) => call.op === "data.act")).toHaveLength(0);
  fireEvent.keyDown(first, { key: "ArrowDown" });
  await waitFor(() => expect(calls.mock.calls.filter(([call]) => call.op === "data.act")).toHaveLength(1));
  expect(calls).toHaveBeenCalledWith(expect.objectContaining({ op: "data.act", pointer: "/ui/on_select", event: "b", item }));
});
it("잠긴 목록의 초점 이동은 고르지 않는다", async () => {
  const { calls } = setup({ type: "list", select_on_focus: true, disabled: true, items: [{ key: "a", title: "하나" }, { key: "b", title: "둘" }], on_select: { set_state: "choice" } } as unknown as Block, { choice: null }, 44);
  const first = await screen.findByRole("option", { name: "하나" });
  first.focus();
  fireEvent.keyDown(first, { key: "ArrowDown" });
  expect(calls.mock.calls.filter(([call]) => call.op === "data.act")).toHaveLength(0);
});
it("초점 이동 선택은 Home과 End에서 가상 목록의 해당 항목을 고른다", async () => {
  const items = Array.from({ length: 100 }, (_, index) => ({ key: String(index), title: `항목 ${index}` }));
  const { calls } = setup({ type: "list", select_on_focus: true, items, on_select: { set_state: "choice" } } as unknown as Block, { choice: null }, 44);
  const first = await screen.findByRole("option", { name: "항목 0" });
  first.focus();
  fireEvent.keyDown(first, { key: "End" });
  await waitFor(() => expect(calls).toHaveBeenCalledWith(expect.objectContaining({ op: "data.act", event: "99", item: items[99] })));
  const last = await screen.findByRole("option", { name: "항목 99" });
  fireEvent.keyDown(last, { key: "Home" });
  await waitFor(() => expect(calls).toHaveBeenCalledWith(expect.objectContaining({ op: "data.act", event: "0", item: items[0] })));
});
it("격자의 좌우 화살표도 이동한 항목을 고른다", async () => {
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(600);
  const { calls } = setup({ type: "list", layout: "grid", select_on_focus: true,
    items: [{ key: "a", title: "하나" }, { key: "b", title: "둘" }], on_select: { set_state: "choice" } } as unknown as Block, { choice: null }, 44);
  const first = await screen.findByRole("option", { name: "하나" });
  first.focus();
  fireEvent.keyDown(first, { key: "ArrowRight" });
  await waitFor(() => expect(calls).toHaveBeenCalledWith(expect.objectContaining({ op: "data.act", event: "b" })));
  const second = screen.getByRole("option", { name: "둘" });
  fireEvent.keyDown(second, { key: "ArrowLeft" });
  await waitFor(() => expect(calls).toHaveBeenCalledWith(expect.objectContaining({ op: "data.act", event: "a" })));
});
it("cycles table sort and exposes its direction", async () => {
  setup({ type: "table", rows: [{ key: "a", n: 2 }, { key: "b", n: 1 }], columns: [{ field: "n", label: "숫자", format: "number" }] });
  const header = await screen.findByRole("columnheader");
  const button = within(header).getByRole("button");
  fireEvent.click(button);
  expect(header.getAttribute("aria-sort")).toBe("ascending");
  fireEvent.click(button);
  expect(header.getAttribute("aria-sort")).toBe("descending");
  fireEvent.click(button);
  expect(header.getAttribute("aria-sort")).toBe("none");
});
it("sizes narrow numeric and fill columns to their content", async () => {
  setup({
    type: "table",
    rows: [{ key: "short", comments: 3, title: "짧은 이야기" }, { key: "long", comments: 12345678, title: "긴 이야기" }],
    columns: [
      { field: "comments", label: "댓글", width: "narrow", format: "number" },
      { field: "title", label: "이야기" },
    ],
  });
  const table = await screen.findByRole("table");
  const columns = table.style.getPropertyValue("--ks-table-columns");
  const longestValue = Array.from(new Intl.NumberFormat().format(12345678)).length;
  expect(columns).toContain(`calc(${longestValue} * var(--ks-type-body) * 0.6 + 2 * var(--ks-space-2) + var(--ks-space-1) + 15px + var(--ks-space-1))`);
  expect(columns).toContain("calc(2 * var(--ks-type-meta) + 2 * var(--ks-space-2) + var(--ks-space-1) + 15px + var(--ks-space-1))");
  expect(columns).toContain("minmax(calc(var(--ks-space-6) * 2), 1fr)");
});
it("does not measure column widths again when the same rows are rendered", () => {
  let reads = 0;
  const rows = Array.from({ length: 1000 }, (_, i) => ({
    key: String(i),
    get count() { if (i === 999) reads += 1; return i; },
  }));
  const columns: Column[] = [{ field: "count", label: "개수", format: "number", width: "narrow" }];
  const choose = () => {};
  const { rerender } = render(<TableView columns={columns} rows={rows} selected={null} onChoose={choose} />);
  expect(reads).toBeGreaterThan(0);
  const initialReads = reads;
  rerender(<TableView columns={columns} rows={rows} selected="0" onChoose={choose} />);
  expect(reads).toBe(initialReads);
});
it("omits empty properties and renders formatted values", async () => {
  setup({ type: "properties", fields: [{ label: "빈 값", value: null }, { label: "코드", value: "hello", format: "code" }, { label: "배지", value: "진행", format: "badge" }] });
  expect(await screen.findByText("hello")).toBeTruthy();
  expect(screen.getByText("진행")).toBeTruthy();
  expect(screen.queryByText("빈 값")).toBeNull();
});
it("resolves property label bindings and shows valid color swatches in rows", async () => {
  setup({ type: "properties", layout: "rows", fields: [
    { label: { state: "palette_label" }, value: { state: "colors" }, format: "swatches" },
  ] }, { palette_label: "팔레트", colors: ["#abc", "#123456", "red", 3] }, 19);
  const label = await screen.findByText("팔레트");
  const properties = label.closest("dl")!;
  expect(properties.classList.contains("is-rows")).toBe(true);
  expect(within(properties).getAllByRole("img")).toHaveLength(2);
  expect(within(properties).getByRole("img", { name: "#abc" }).getAttribute("title")).toBe("#abc");
  expect(within(properties).getByRole("img", { name: "#123456" }).getAttribute("title")).toBe("#123456");
  expect(within(properties).queryByText("red")).toBeNull();
});
it("builds a path tree, opens its selected ancestors and supports keys", async () => {
  const { calls } = setup({ type: "tree", by: "path", items: [{ key: "a", path: "폴더/하나" }, { key: "b", path: "폴더/둘" }], selected: { state: "choice" }, on_select: { set_state: "choice" } }, { choice: "a" });
  const folder = await screen.findByRole("treeitem", { name: /폴더/ });
  expect(folder.getAttribute("aria-expanded")).toBe("true");
  const first = screen.getByRole("treeitem", { name: "둘" });
  first.focus();
  fireEvent.keyDown(first, { key: "ArrowDown" });
  expect(document.activeElement?.textContent).toContain("하나");
  fireEvent.keyDown(document.activeElement!, { key: "Enter" });
  await waitFor(() => expect(calls).toHaveBeenCalledWith(expect.objectContaining({ op: "data.act", event: "a" })));
});
it("selects data parents while toggling their children", async () => {
  const parent = { key: "parent", title: "상위", children: [{ key: "child", title: "하위" }] };
  const { calls } = setup({ type: "tree", by: "children", items: [parent], selected: { state: "choice" }, on_select: { set_state: "choice" } }, { choice: "parent" });
  const row = await screen.findByRole("treeitem", { name: "상위" });
  expect(row.getAttribute("aria-selected")).toBe("true");
  expect(row.classList.contains("is-selected")).toBe(true);

  fireEvent.click(row);
  expect(row.getAttribute("aria-expanded")).toBe("true");
  expect(await screen.findByRole("treeitem", { name: "하위" })).toBeTruthy();
  await waitFor(() => expect(calls).toHaveBeenCalledWith(expect.objectContaining({ op: "data.act", pointer: "/ui/on_select", event: "parent", item: parent })));

  fireEvent.click(row);
  expect(row.getAttribute("aria-expanded")).toBe("false");
  expect(screen.queryByRole("treeitem", { name: "하위" })).toBeNull();
  expect(row.getAttribute("aria-selected")).toBe("true");
});
it("opens ancestors when the selected data tree item changes", async () => {
  const { transport } = setup({ type: "tree", by: "children", items: [{ key: "parent", title: "상위", children: [{ key: "child", title: "하위" }] }], selected: { state: "choice" } }, { choice: null });
  expect(await screen.findByRole("treeitem", { name: "상위" })).toBeTruthy();
  await act(async () => { await transport.call({ op: "window.set_state", window_id: "viewer-window", state: { choice: "child" } }); });
  const child = await screen.findByRole("treeitem", { name: "하위" });
  expect(child).toBeTruthy();
});
it("only toggles virtual path folders without selecting them", async () => {
  const { calls } = setup({ type: "tree", by: "path", items: [{ key: "item", path: "폴더/항목" }], selected: { state: "choice" }, on_select: { set_state: "choice" } }, { choice: null });
  const folder = await screen.findByRole("treeitem", { name: "폴더" });
  fireEvent.click(folder);
  expect(folder.getAttribute("aria-expanded")).toBe("true");
  expect(folder.classList.contains("is-selected")).toBe(false);
  expect(await screen.findByRole("treeitem", { name: "항목" })).toBeTruthy();
  expect(calls.mock.calls.some(([request]) => request.op === "data.act")).toBe(false);
  fireEvent.click(folder);
  expect(folder.getAttribute("aria-expanded")).toBe("false");
  expect(screen.queryByRole("treeitem", { name: "항목" })).toBeNull();
});
it("그림이 있는 트리 잎은 빈 화살표 열 다음 그림 열에 그림을 그리고 circle이면 원으로 그린다", async () => {
  setup({ type: "tree", by: "children", items: [{ key: "leaf", title: "잎", image: { asset: "photo" } }] }, {});
  const leaf = await screen.findByRole("treeitem", { name: "잎" });
  const icons = leaf.querySelectorAll(":scope > .ks-file-tree-icon");
  expect(icons).toHaveLength(2);
  expect(icons[0].querySelector(".ks-chevron")).toBeNull();
  expect(icons[0].childElementCount).toBe(0);
  expect(icons[1].classList.contains("is-image")).toBe(true);
  expect(icons[1].querySelector(".ks-media-thumbnail.ks-tree-image")).not.toBeNull();
  cleanup();
  setup({ type: "tree", by: "children", image_shape: "circle", items: [{ key: "leaf", title: "잎", image: { asset: "photo" } }] }, {});
  const circled = await screen.findByRole("treeitem", { name: "잎" });
  expect(circled.querySelector(".ks-media-thumbnail.ks-tree-image.is-circle")).not.toBeNull();
});
it("그림이 있는 트리 부모 줄은 펼침 화살표 뒤에 그림 열을 두고 그림이 없으면 지금 구조를 지킨다", async () => {
  setup({ type: "tree", by: "children", items: [{ key: "folder", title: "폴더", image: { asset: "folder" }, children: [{ key: "child", title: "하위" }] }] }, {});
  const row = await screen.findByRole("treeitem", { name: "폴더" });
  const icons = [...row.querySelectorAll(":scope > .ks-file-tree-icon")];
  expect(icons).toHaveLength(2);
  expect(icons[0].querySelector(".ks-chevron")).not.toBeNull();
  expect(icons[1].querySelector(".ks-media-thumbnail.ks-tree-image")).not.toBeNull();
  cleanup();
  setup({ type: "tree", by: "children", items: [{ key: "folder", title: "폴더", children: [{ key: "child", title: "하위" }] }] }, {});
  const plain = await screen.findByRole("treeitem", { name: "폴더" });
  expect(plain.querySelectorAll(":scope > .ks-file-tree-icon")).toHaveLength(1);
  expect(plain.querySelector(".ks-media-thumbnail")).toBeNull();
});
it("그림 트리는 자식 없는 줄, 자식 있는 줄, 그림 없는 줄 모두 화살표 열과 그림 열 두 칸을 같은 차례로 둔다", async () => {
  setup({ type: "tree", by: "children", items: [
    { key: "leaf", title: "잎", image: { asset: "photo" } },
    { key: "folder", title: "폴더", image: { asset: "folder" }, children: [{ key: "child", title: "하위" }] },
    { key: "bare", title: "그림 없음" },
  ] }, {});
  const leaf = [...(await screen.findByRole("treeitem", { name: "잎" })).querySelectorAll(":scope > .ks-file-tree-icon")];
  expect(leaf).toHaveLength(2);
  expect(leaf[0].childElementCount).toBe(0);
  expect(leaf[1].classList.contains("is-image")).toBe(true);
  expect(leaf[1].querySelector(".ks-media-thumbnail.ks-tree-image")).not.toBeNull();
  const folder = [...screen.getByRole("treeitem", { name: "폴더" }).querySelectorAll(":scope > .ks-file-tree-icon")];
  expect(folder).toHaveLength(2);
  expect(folder[0].querySelector(".ks-chevron")).not.toBeNull();
  expect(folder[1].classList.contains("is-image")).toBe(true);
  expect(folder[1].querySelector(".ks-media-thumbnail.ks-tree-image")).not.toBeNull();
  const bare = [...screen.getByRole("treeitem", { name: "그림 없음" }).querySelectorAll(":scope > .ks-file-tree-icon")];
  expect(bare).toHaveLength(2);
  expect(bare[0].childElementCount).toBe(0);
  expect(bare[1].classList.contains("is-image")).toBe(true);
  expect(bare[1].childElementCount).toBe(0);
});
it("접힌 자식에만 그림이 있어도 그림 트리로 보아 보이는 줄이 두 칸을 갖는다", async () => {
  setup({ type: "tree", by: "children", items: [
    { key: "folder", title: "폴더", children: [{ key: "child", title: "하위", image: { asset: "photo" } }] },
    { key: "leaf", title: "잎" },
  ] }, {});
  const folder = await screen.findByRole("treeitem", { name: "폴더" });
  expect(folder.getAttribute("aria-expanded")).toBe("false");
  expect(screen.queryByRole("treeitem", { name: "하위" })).toBeNull();
  expect(folder.querySelectorAll(":scope > .ks-file-tree-icon")).toHaveLength(2);
  expect(folder.querySelector(":scope > .ks-file-tree-icon.is-image")!.childElementCount).toBe(0);
  expect(screen.getByRole("treeitem", { name: "잎" }).querySelectorAll(":scope > .ks-file-tree-icon")).toHaveLength(2);
});
it("subtitle이 있는 그림 트리의 그림 열은 큰 크기 표시를 갖고 subtitle이 없는 그림 트리는 갖지 않는다", async () => {
  setup({ type: "tree", by: "children", items: [
    { key: "a", title: "하나", subtitle: "둘째 줄", image: { asset: "photo" } },
    { key: "b", title: "둘", image: { asset: "other" } },
    { key: "c", title: "셋" },
  ] }, {});
  await screen.findByRole("treeitem", { name: /하나/ });
  for (const row of screen.getAllByRole("treeitem")) {
    const column = row.querySelector(":scope > .ks-file-tree-icon.is-image");
    expect(column).not.toBeNull();
    expect(column!.classList.contains("is-large")).toBe(true);
  }
  cleanup();
  setup({ type: "tree", by: "children", items: [{ key: "a", title: "하나", image: { asset: "photo" } }, { key: "b", title: "둘" }] }, {});
  await screen.findByRole("treeitem", { name: "하나" });
  for (const row of screen.getAllByRole("treeitem")) {
    expect(row.querySelector(":scope > .ks-file-tree-icon.is-image")).not.toBeNull();
    expect(row.querySelector(":scope > .ks-file-tree-icon.is-large")).toBeNull();
  }
});
it("확인 상자 모드의 그림 트리는 모든 줄에 화살표, 확인 상자, 그림 차례로 세 칸을 둔다", async () => {
  setup({ type: "tree", by: "children", on_check: [], items: [
    { key: "folder", title: "폴더", checked: false, image: { asset: "folder" }, children: [{ key: "child", title: "하위" }] },
    { key: "leaf", title: "잎", image: { asset: "photo" } },
    { key: "plain", title: "확인만", checked: true },
  ] } as unknown as Block, {});
  const folder = [...(await screen.findByRole("treeitem", { name: "폴더" })).querySelectorAll(":scope > .ks-file-tree-icon")];
  expect(folder).toHaveLength(3);
  expect(folder[0].querySelector(".ks-chevron")).not.toBeNull();
  expect(folder[1].querySelector(".ks-tree-check")).not.toBeNull();
  expect(folder[2].classList.contains("is-image")).toBe(true);
  expect(folder[2].querySelector(".ks-media-thumbnail.ks-tree-image")).not.toBeNull();
  const leaf = [...screen.getByRole("treeitem", { name: "잎" }).querySelectorAll(":scope > .ks-file-tree-icon")];
  expect(leaf).toHaveLength(3);
  expect(leaf[0].childElementCount).toBe(0);
  expect(leaf[1].childElementCount).toBe(0);
  expect(leaf[2].querySelector(".ks-media-thumbnail.ks-tree-image")).not.toBeNull();
  const plain = [...screen.getByRole("treeitem", { name: "확인만" }).querySelectorAll(":scope > .ks-file-tree-icon")];
  expect(plain).toHaveLength(3);
  expect(plain[0].childElementCount).toBe(0);
  expect(plain[1].querySelector(".ks-tree-check")).not.toBeNull();
  expect(plain[2].classList.contains("is-image")).toBe(true);
  expect(plain[2].childElementCount).toBe(0);
});
it("그림 없는 확인 상자 트리는 지금 열 구조를 지킨다", async () => {
  setup({ type: "tree", by: "children", on_check: [], items: [
    { key: "folder", title: "폴더", children: [{ key: "child", title: "하위" }] },
    { key: "leaf", title: "잎", checked: false },
  ] } as unknown as Block, {});
  const folder = await screen.findByRole("treeitem", { name: "폴더" });
  expect(folder.querySelectorAll(":scope > .ks-file-tree-icon")).toHaveLength(1);
  const leaf = [...screen.getByRole("treeitem", { name: "잎" }).querySelectorAll(":scope > .ks-file-tree-icon")];
  expect(leaf).toHaveLength(2);
  expect(leaf[1].querySelector(".ks-tree-check")).not.toBeNull();
  expect(screen.getByRole("tree").querySelector(".is-image")).toBeNull();
});
it("dialog의 confirm_disabled가 참이면 확정 단추가 잠기고 Enter로도 on_confirm이 불리지 않으며 거짓이나 생략이면 지금과 같다", async () => {
  const dialog = (confirmDisabled?: JsonValue): Block => ({ type: "stack", direction: "column", children: [{
    type: "dialog", open: true, title: "새 폴더", close_label: "만들기", child: { type: "text", value: "본문" },
    on_confirm: [{ set_state: "done", value: true }], on_close: [{ set_state: "open", value: false }],
    ...(confirmDisabled === undefined ? {} : { confirm_disabled: confirmDisabled }),
  }] } as unknown as Block);
  const confirmed = (calls: ReturnType<typeof setup>["calls"]) => calls.mock.calls.some(([request]) => request.op === "data.act" && request.pointer.endsWith("/on_confirm"));
  const locked = setup(dialog({ state: "locked" }), { locked: true, done: false });
  const button = await screen.findByRole("button", { name: "만들기" }) as HTMLButtonElement;
  expect(button.disabled).toBe(true);
  expect((screen.getByRole("button", { name: "취소" }) as HTMLButtonElement).disabled).toBe(false);
  fireEvent.click(button);
  // 잠긴 단추는 초점을 받지 못하므로 Enter가 단추 누름이 되지 않는다. 아래 열린 경우가 같은 Enter로 확정되는 것을 보여 이 단언이 비어 있지 않음을 증명한다.
  button.focus();
  await userEvent.keyboard("{Enter}");
  await act(async () => { await Promise.resolve(); });
  expect(confirmed(locked.calls)).toBe(false);
  cleanup();
  for (const [binding, press] of [[{ state: "locked" }, "enter"], [undefined, "click"]] as const) {
    const open = setup(dialog(binding), { locked: false, done: false });
    const confirm = await screen.findByRole("button", { name: "만들기" }) as HTMLButtonElement;
    expect(confirm.disabled).toBe(false);
    if (press === "enter") { confirm.focus(); await userEvent.keyboard("{Enter}"); }
    else fireEvent.click(confirm);
    await waitFor(() => expect(confirmed(open.calls)).toBe(true));
    cleanup();
  }
});
it("트리 항목 subtitle은 제목 아래 둘째 줄로 그리고 subtitle이 없는 행은 지금 구조를 지킨다", async () => {
  setup({ type: "tree", by: "children", items: [{ key: "one", title: "카드", subtitle: "프로필 · 서버 · 모델" }] }, {});
  const row = await screen.findByRole("treeitem", { name: /카드/ });
  const block = row.querySelector(":scope > .ks-tree-title-block");
  expect(block).not.toBeNull();
  const lines = block!.querySelectorAll(":scope > *");
  expect(lines).toHaveLength(2);
  expect(lines[0].textContent).toBe("카드");
  expect(lines[1].classList.contains("ks-view-meta")).toBe(true);
  expect(lines[1].textContent).toBe("프로필 · 서버 · 모델");
  cleanup();
  setup({ type: "tree", by: "children", items: [{ key: "one", title: "카드" }] }, {});
  const plain = await screen.findByRole("treeitem", { name: "카드" });
  expect(plain.querySelector(":scope > .ks-tree-title-block")).toBeNull();
  expect(plain.querySelector(":scope > .ks-tree-name")).not.toBeNull();
  expect(plain.querySelectorAll(":scope > .ks-view-meta")).toHaveLength(0);
});
it("preserves feed text selection without selecting an entry", async () => {
  const { calls } = setup({ type: "feed", entries: [{ key: "a", name: "이름", body: ["첫 줄", "둘째 줄"] }], on_select: { set_state: "choice" } }, { choice: null });
  const text = await screen.findByText("첫 줄");
  vi.spyOn(window, "getSelection").mockReturnValue({ toString: () => "첫" } as Selection);
  fireEvent.click(text);
  expect(calls.mock.calls.some(([request]) => request.op === "data.act")).toBe(false);
  vi.mocked(window.getSelection).mockReturnValue(null);
  fireEvent.click(text);
  await waitFor(() => expect(calls).toHaveBeenCalledWith(expect.objectContaining({ op: "data.act", event: "a" })));
});

it("enables feed columns only when requested", async () => {
  setup({ type: "feed", columns: true, entries: [{ key: "a", body: ["첫째", "둘째"] }] } as unknown as Block);
  const body = (await screen.findByText("첫째")).closest(".ks-feed-body")!;
  expect(body.classList.contains("is-columns")).toBe(true);

  cleanup();
  setup({ type: "feed", entries: [{ key: "a", body: ["셋째", "넷째"] }] });
  const plainBody = (await screen.findByText("셋째")).closest(".ks-feed-body")!;
  expect(plainBody.classList.contains("is-columns")).toBe(false);
});

it("renders nested feed replies with depth, badges, and collapsible descendants", async () => {
  setup({
    type: "feed", collapsible: true, copy: true, entries: [{
      key: "root", name: "작성자", meta: "시각", badges: [{ text: "인기", color: "#4c8bf5" }], body: "부모 본문",
      children: [{ key: "reply", name: "답글 작성자", body: "자식 본문", children: [{ key: "deep", body: "깊은 답글" }] }],
    }],
  } as unknown as Block);
  const reply = await screen.findByText("자식 본문");
  const root = screen.getByText("부모 본문").closest("article")!;
  expect(root.getAttribute("data-depth")).toBe("0");
  expect(reply.closest("article")?.getAttribute("data-depth")).toBe("1");
  expect(screen.getByText("인기")).not.toBeNull();
  expect(within(root).getByText("답글 2")).not.toBeNull();
  expect(within(root).getAllByRole("button", { name: "복사" })).toHaveLength(2);
  fireEvent.click(within(root).getByRole("button", { name: "답글 2개 접기" }));
  expect(root.classList.contains("is-collapsed")).toBe(true);
  expect(within(root).getByText("답글 2개 접힘")).not.toBeNull();
  expect(within(root).queryByRole("button", { name: "복사" })).toBeNull();
  expect(screen.queryByText("자식 본문")).toBeNull();
  expect(screen.queryByText("깊은 답글")).toBeNull();
  fireEvent.click(within(root).getByRole("button", { name: "답글 2개 펴기" }));
  expect(await screen.findByText("깊은 답글")).not.toBeNull();
});

it("renders feed table rows with a header check box that selects without the row body selecting", async () => {
  const { calls } = setup({
    type: "feed", collapsible: true,
    entries: [{ key: "todo", name: "할 일", body: "할 일 본문", table: true, checked: false }],
    on_select: { set_state: "choice" },
  } as unknown as Block, { choice: null });
  const body = await screen.findByText("할 일 본문");
  const article = body.closest("article")!;
  expect(article.classList.contains("is-table-row")).toBe(true);
  const check = within(article).getByRole("checkbox", { name: "완료" });
  expect(check.getAttribute("aria-checked")).toBe("false");
  fireEvent.click(check);
  await waitFor(() => expect(calls).toHaveBeenCalledWith(expect.objectContaining({ op: "data.act", event: "todo" })));
  const acts = () => calls.mock.calls.filter(([request]) => request.op === "data.act");
  expect(acts()).toHaveLength(1);
  fireEvent.click(body);
  expect(acts()).toHaveLength(1);
});

it("toggles collapse from a checked feed entry header without selecting it", async () => {
  const { calls } = setup({
    type: "feed", collapsible: true,
    entries: [{ key: "todo", name: "할 일", body: "할 일 본문", table: true, checked: true }],
    on_select: { set_state: "choice" },
  } as unknown as Block, { choice: null });
  const article = (await screen.findByText("할 일 본문")).closest("article")!;
  expect(within(article).getByRole("checkbox", { name: "완료 취소" }).getAttribute("aria-checked")).toBe("true");
  fireEvent.click(within(article).getByText("할 일"));
  expect(article.classList.contains("is-collapsed")).toBe(true);
  expect(screen.queryByText("할 일 본문")).toBeNull();
  expect(calls.mock.calls.some(([request]) => request.op === "data.act")).toBe(false);
});

it("본문과 미디어가 빈 행에는 접기 단추와 빈 본문 띠를 그리지 않는다", async () => {
  setup({
    type: "feed", collapsible: true,
    entries: [
      { key: "empty", name: "빈 행", body: "", table: true, collapsed: true },
      { key: "blank-parts", name: "공백 조각", body: ["", "  "], table: true },
      { key: "filled", name: "본문 행", body: "본문", table: true },
    ],
  } as unknown as Block);
  const empty = (await screen.findByText("빈 행")).closest("article")!;
  expect(within(empty).queryByRole("button", { name: "본문 펴기" })).toBeNull();
  expect(within(empty).queryByRole("button", { name: "접기" })).toBeNull();
  expect(empty.querySelector(".ks-feed-body")).toBeNull();

  const blank = screen.getByText("공백 조각").closest("article")!;
  expect(within(blank).queryByRole("button", { name: "접기" })).toBeNull();
  expect(blank.querySelector(".ks-feed-body")).toBeNull();

  const filled = screen.getByText("본문 행").closest("article")!;
  expect(within(filled).getByRole("button", { name: "접기" })).toBeTruthy();
  expect(filled.querySelector(".ks-feed-body")).not.toBeNull();
});

it("체크 피드의 제외 행은 확인 상자 자리를 비우고 행 선택을 받지 않으며 헤더로 접힌다", async () => {
  const { calls } = setup({
    type: "feed", collapsible: true,
    entries: [
      { key: "done", name: "체크 행", body: "체크 본문", table: true, checked: true },
      { key: "skip", name: "제외 행", body: "제외 본문", table: true },
    ],
    on_select: { set_state: "choice" },
  } as unknown as Block, { choice: null });
  const acts = () => calls.mock.calls.filter(([request]) => request.op === "data.act");
  const skip = (await screen.findByText("제외 행")).closest("article")!;
  expect(within(skip).queryByRole("checkbox")).toBeNull();
  const placeholder = skip.querySelector(".ks-feed-name-line > .ks-tree-check.is-placeholder");
  expect(placeholder).not.toBeNull();
  expect(placeholder!.getAttribute("aria-hidden")).toBe("true");
  expect(skip.classList.contains("is-selectable")).toBe(false);
  expect(screen.getByText("체크 행").closest("article")!.classList.contains("is-selectable")).toBe(false);

  fireEvent.click(screen.getByText("제외 본문"));
  expect(acts()).toHaveLength(0);

  fireEvent.click(screen.getByText("제외 행"));
  expect(skip.classList.contains("is-collapsed")).toBe(true);
  expect(screen.queryByText("제외 본문")).toBeNull();
  expect(acts()).toHaveLength(0);
});

it("starts feed entries collapsed from data and applies changed data without undoing manual toggles", async () => {
  const entries = [{ key: "a", name: "이름", body: "숨은 본문", collapsed: true }];
  const { transport } = setup({ type: "feed", collapsible: true, entries: { expr: "$state.entries" } } as unknown as Block, { entries });
  expect(await screen.findByText("이름")).toBeTruthy();
  expect(screen.queryByText("숨은 본문")).toBeNull();
  const article = () => screen.getByText("이름").closest("article")!;
  expect(article().classList.contains("is-collapsed")).toBe(true);
  fireEvent.click(within(article()).getByRole("button", { name: "본문 펴기" }));
  expect(await screen.findByText("숨은 본문")).not.toBeNull();
  const update = (value: JsonValue[]) => act(() => transport.emit({ event: "data.update", window_id: "viewer-window", view: { sources: {}, values: { "/ui/entries": { status: "ready", value } } } }));
  update([{ key: "a", name: "이름", body: "숨은 본문", collapsed: true }]);
  expect(article().classList.contains("is-collapsed")).toBe(false);
  update([{ key: "a", name: "이름", body: "숨은 본문", collapsed: false }]);
  expect(article().classList.contains("is-collapsed")).toBe(false);
  update([{ key: "a", name: "이름", body: "숨은 본문", collapsed: true }]);
  await waitFor(() => expect(article().classList.contains("is-collapsed")).toBe(true));
});

it("접을 내용이 없는 접힌 피드 행에는 접힘 표시와 단추가 없다", async () => {
  setup({ type: "feed", collapsible: true, entries: [{ key: "empty", name: "빈 피드 행", body: "", collapsed: true }] } as unknown as Block);
  const article = (await screen.findByText("빈 피드 행")).closest("article")!;
  expect(within(article).queryByText("접힘")).toBeNull();
  expect(article.querySelector(".ks-feed-collapse-btn")).toBeNull();
});

it("접기가 꺼진 피드에서 답글 없는 접힌 행의 본문을 보인다", async () => {
  setup({ type: "feed", entries: [{ key: "body", name: "읽을 행", body: "읽을 수 있는 본문", collapsed: true }] } as unknown as Block);
  const article = (await screen.findByText("읽을 행")).closest("article")!;
  expect(within(article).queryByText("읽을 수 있는 본문")).not.toBeNull();
  expect(within(article).queryByText("접힘")).toBeNull();
});

it("접힌 피드 행은 손주를 포함한 하위 행 수를 표시하고 숨긴다", async () => {
  setup({ type: "feed", entries: [{ key: "root", name: "부모", body: "부모 본문", collapsed: true, children: [
    { key: "child", body: "첫 답글", children: [{ key: "grandchild", body: "손주 답글" }] },
    { key: "child2", body: "둘째 답글" },
  ] }] } as unknown as Block);
  const article = (await screen.findByText("부모")).closest("article")!;
  expect(within(article).getByText("답글 3개 접힘")).toBeTruthy();
  expect(screen.queryByText("첫 답글")).toBeNull();
  expect(screen.queryByText("손주 답글")).toBeNull();
  expect(screen.queryByText("둘째 답글")).toBeNull();
});

it("does not show the collapsed badge on collapsed table rows without replies", async () => {
  setup({ type: "feed", collapsible: true, entries: [{ key: "a", name: "이름", body: "표 본문", table: true, collapsed: true }] } as unknown as Block);
  const article = (await screen.findByText("이름")).closest("article")!;
  expect(within(article).queryByText("접힘")).toBeNull();
  expect(within(article).getByRole("button", { name: "본문 펴기" })).toBeTruthy();
  cleanup();
  setup({ type: "feed", collapsible: true, entries: [{ key: "b", name: "이름", body: "흐름 본문", collapsed: true }] } as unknown as Block);
  expect(await screen.findByText("접힘")).toBeTruthy();
});

it("counts descendants across flat feed entries that carry depth", async () => {
  setup({
    type: "feed", entries: [
      { key: "flat-root", depth: 0, body: "평탄한 부모" },
      { key: "flat-reply", depth: 1, body: "평탄한 답글" },
      { key: "flat-deep", depth: 2, body: "평탄한 깊은 답글" },
    ],
  } as unknown as Block);
  const root = await screen.findByText("평탄한 부모");
  const article = root.closest("article")!;
  expect(within(article).getByRole("button", { name: "답글 2개 접기" })).not.toBeNull();
  fireEvent.click(within(article).getByRole("button", { name: "답글 2개 접기" }));
  expect(screen.queryByText("평탄한 답글")).toBeNull();
  expect(screen.queryByText("평탄한 깊은 답글")).toBeNull();
});

it("collapses and expands a grouped feed from its heading", async () => {
  setup({
    type: "feed", grouped: true, collapsible: true, entries: [{ title: "오늘", items: [{ key: "story", body: "오늘의 댓글" }] }],
  } as unknown as Block);
  const title = await screen.findByText("오늘");
  const heading = () => screen.getByRole("button", { name: "오늘" });
  expect(heading().getAttribute("aria-expanded")).toBe("true");
  fireEvent.click(title);
  expect(screen.queryByText("오늘의 댓글")).toBeNull();
  expect(heading().getAttribute("aria-expanded")).toBe("false");
  fireEvent.keyDown(heading(), { key: "Enter" });
  expect(await screen.findByText("오늘의 댓글")).not.toBeNull();
});

it("copies feed metadata and each original body paragraph without selecting the entry", async () => {
  const writeText = vi.fn().mockResolvedValue(undefined);
  Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText } });
  const { calls } = setup({
    type: "feed",
    copy: true,
    entries: [{ key: "a", meta: "id-1", body: ["첫 줄\n둘째 줄", "다른 문단"] }],
    on_select: { set_state: "choice" },
  } as unknown as Block, { choice: null });
  try {
    const buttons = await screen.findAllByRole("button", { name: "복사" });
    expect(buttons).toHaveLength(3);
    fireEvent.click(buttons[0]);
    fireEvent.click(buttons[1]);
    fireEvent.click(buttons[2]);
    await waitFor(() => expect(writeText.mock.calls).toEqual([["id-1"], ["첫 줄\n둘째 줄"], ["다른 문단"]]));
    expect(calls.mock.calls.some(([request]) => request.op === "data.act")).toBe(false);
  } finally {
    Reflect.deleteProperty(navigator, "clipboard");
  }
});

it("keeps feed copy feedback with its entry when entries reorder", async () => {
  const writeText = vi.fn().mockResolvedValue(undefined);
  Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText } });
  try {
    const entries = [
      { key: "first", meta: "id-1", body: "첫 내용" },
      { key: "second", meta: "id-2", body: "둘째 내용" },
    ];
    const { transport } = setup({ type: "feed", copy: true, entries: { expr: "$state.entries" } } as unknown as Block, { entries });
    const second = (await screen.findByText("둘째 내용")).closest("article")!;
    fireEvent.click(second.querySelector(".ks-feed-meta-copy button")!);
    await waitFor(() => expect(second.querySelector(".ks-feed-meta-copy .ks-feed-copy-control")?.classList.contains("is-feedback")).toBe(true));

    act(() => transport.emit({ event: "data.update", window_id: "viewer-window", view: { sources: {}, values: { "/ui/entries": { status: "ready", value: [entries[1], entries[0]] } } } }));

    const movedSecond = screen.getByText("둘째 내용").closest("article")!;
    const movedFirst = screen.getByText("첫 내용").closest("article")!;
    expect(movedSecond.querySelector(".ks-feed-meta-copy .ks-feed-copy-control")?.classList.contains("is-feedback")).toBe(true);
    expect(movedFirst.querySelector(".ks-feed-meta-copy .ks-feed-copy-control")?.classList.contains("is-feedback")).toBe(false);
  } finally {
    Reflect.deleteProperty(navigator, "clipboard");
  }
});

it("does not add feed copy controls when copy is off", async () => {
  setup({ type: "feed", entries: [{ key: "a", meta: "id-1", body: "본문" }] });
  await screen.findByText("본문");
  expect(screen.queryByRole("button", { name: "복사" })).toBeNull();
  expect(document.querySelector(".ks-feed-copy-cell")).toBeNull();
});

it("사진이 있는 feed는 사진 없는 줄에도 글 시작선을 맞출 빈 초상 자리를 둔다", async () => {
  setup({ type: "feed", entries: [
    { key: "with-image", name: "사진 있음", image: { permission: "media", path: "landscape.png" }, body: "사진 본문" },
    { key: "no-image", name: "사진 없음", body: "사진 없는 본문" },
  ] } as unknown as Block);
  const withImage = (await screen.findByText("사진 본문")).closest("article")!;
  const noImage = screen.getByText("사진 없는 본문").closest("article")!;
  expect(withImage.querySelector(".ks-media-thumbnail.ks-feed-avatar")).not.toBeNull();
  expect(withImage.querySelector(".ks-feed-avatar.is-placeholder")).toBeNull();
  const placeholder = noImage.querySelector(".ks-feed-avatar.is-placeholder");
  expect(placeholder).not.toBeNull();
  expect(placeholder!.getAttribute("aria-hidden")).toBe("true");
});

it("사진이 하나도 없는 feed에는 초상 자리를 만들지 않는다", async () => {
  setup({ type: "feed", entries: [{ key: "a", name: "이름", body: "사진 없는 본문" }] } as unknown as Block);
  const entry = (await screen.findByText("사진 없는 본문")).closest("article")!;
  expect(entry.querySelector(".ks-feed-avatar")).toBeNull();
});

it("사진 든 묶음을 접어도 다른 묶음 줄의 초상 자리는 남는다", async () => {
  setup({ type: "feed", grouped: true, collapsible: true, entries: [
    { title: "사진", items: [{ key: "with-image", name: "사진 있음", image: { permission: "media", path: "landscape.png" }, body: "사진 본문" }] },
    { title: "글", items: [{ key: "no-image", name: "사진 없음", body: "사진 없는 본문" }] },
  ] } as unknown as Block);
  const noImage = () => screen.getByText("사진 없는 본문").closest("article")!;
  expect(await screen.findByText("사진 없는 본문")).toBeTruthy();
  expect(noImage().querySelector(".ks-feed-avatar.is-placeholder")).not.toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "사진" }));
  expect(screen.queryByText("사진 본문")).toBeNull();
  expect(noImage().querySelector(".ks-feed-avatar.is-placeholder")).not.toBeNull();
});

it("feed 메타 복사는 메타 글 앞에 서고 머리 동작 칸은 접을 수 있는 줄에만 있다", async () => {
  setup({ type: "feed", copy: true, collapsible: true, entries: [
    { key: "reply-parent", name: "부모", meta: "id-1", body: "부모 본문", children: [{ key: "reply-child", name: "자식", body: "자식 본문" }] },
  ] } as unknown as Block);
  const parent = (await screen.findByText("부모 본문")).closest("article")!;
  const metaCopy = parent.querySelector(".ks-feed-meta-copy")!;
  const first = metaCopy.firstElementChild!;
  expect(first.classList.contains("ks-feed-copy-control")).toBe(true);
  expect(first.querySelector("button")?.getAttribute("aria-label")).toBe("복사");
  expect(metaCopy.textContent).toBe("id-1");
  expect(parent.querySelector(".ks-feed-head-actions button")?.getAttribute("aria-label")).toBe("답글 1개 접기");

  cleanup();
  setup({ type: "feed", copy: true, entries: [{ key: "flat", name: "단일", meta: "id-2", body: "단일 본문" }] } as unknown as Block);
  const flat = (await screen.findByText("단일 본문")).closest("article")!;
  expect(flat.querySelector(".ks-feed-head-actions")).toBeNull();
  expect(flat.querySelector(".ks-feed-meta-copy")?.textContent).toBe("id-2");
});

it("feed 메타 링크가 있어도 복사 단추가 링크보다 먼저 탭 순서에 온다", async () => {
  setup({ type: "feed", copy: true, entries: [
    { key: "a", name: "이름", meta: "id-1", link: "https://example.com", body: "본문" },
  ] } as unknown as Block);
  const entry = (await screen.findByText("본문")).closest("article")!;
  const copy = entry.querySelector(".ks-feed-meta-copy button")!;
  const link = entry.querySelector(".ks-feed-meta-copy a")!;
  expect(link.getAttribute("href")).toBe("https://example.com");
  expect(copy.compareDocumentPosition(link) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
});

it("feed 이름 색은 인라인 color 대신 밝기 한계를 거는 토큰으로 넘긴다", async () => {
  setup({ type: "feed", entries: [
    { key: "colored", name: "색 이름", color: "#5b6fd6", body: "색 본문" },
    { key: "invalid", name: "잘못된 색", color: "red", body: "잘못된 본문" },
    { key: "plain", name: "민무늬 이름", body: "민무늬 본문" },
  ] } as unknown as Block);
  const colored = (await screen.findByText("색 이름")).closest("strong")!;
  expect(colored.classList.contains("has-color")).toBe(true);
  expect(colored.style.getPropertyValue("--ks-feed-name-color")).toBe("#5b6fd6");
  expect(colored.style.color).toBe("");
  const invalid = screen.getByText("잘못된 색").closest("strong")!;
  expect(invalid.classList.contains("has-color")).toBe(false);
  expect(invalid.style.getPropertyValue("--ks-feed-name-color")).toBe("");
  const plain = screen.getByText("민무늬 이름").closest("strong")!;
  expect(plain.classList.contains("has-color")).toBe(false);
  expect(plain.getAttribute("style")).toBeNull();
});

it("does not select a feed entry with Enter while its text is selected", async () => {
  const { calls } = setup({ type: "feed", entries: [{ key: "a", name: "이름", body: "첫 줄" }], on_select: { set_state: "choice" } }, { choice: null });
  const text = await screen.findByText("첫 줄");
  const entry = text.closest("article")!;
  entry.focus();
  vi.spyOn(window, "getSelection").mockReturnValue({ toString: () => "첫" } as Selection);
  fireEvent.keyDown(entry, { key: "Enter" });
  expect(calls.mock.calls.some(([request]) => request.op === "data.act")).toBe(false);
  vi.mocked(window.getSelection).mockReturnValue(null);
  fireEvent.keyDown(entry, { key: "Enter" });
  await waitFor(() => expect(calls).toHaveBeenCalledWith(expect.objectContaining({ op: "data.act", event: "a" })));
});
it("moves through grouped selectable feed entries with Tab and selects with Enter", async () => {
  const user = userEvent.setup();
  const { calls } = setup({ type: "feed", grouped: true, entries: [
    { title: "첫 묶음", items: [{ key: "a", body: "첫 내용" }] },
    { title: "다음 묶음", items: [{ key: "b", body: "둘째 내용" }] },
  ], selected: { state: "choice" }, on_select: { set_state: "choice" } }, { choice: "a" });
  const first = (await screen.findByText("첫 내용")).closest("article")!;
  const second = screen.getByText("둘째 내용").closest("article")!;
  const feed = first.closest(".ks-feed")!;
  expect(feed.getAttribute("role")).toBe("feed");
  expect(first.getAttribute("aria-current")).toBe("true");
  expect(feed.querySelectorAll('[tabindex="0"]')).toHaveLength(1);
  await user.tab();
  expect(document.activeElement).toBe(first);
  await user.keyboard("{ArrowDown}");
  expect(document.activeElement).toBe(second);
  await user.keyboard("{ArrowUp}");
  expect(document.activeElement).toBe(first);
  await user.keyboard("{ArrowDown}{Enter}");
  await waitFor(() => expect(calls).toHaveBeenCalledWith(expect.objectContaining({ op: "data.act", pointer: "/ui/on_select", event: "b", item: { key: "b", body: "둘째 내용" } })));
  const count = calls.mock.calls.filter(([request]) => request.op === "data.act").length;
  expect(fireEvent.keyDown(second, { key: " " })).toBe(true);
  expect(calls.mock.calls.filter(([request]) => request.op === "data.act")).toHaveLength(count);
});

it("keeps one feed keyboard entry point after a focused entry disappears", async () => {
  const entries = [{ key: "a", body: "첫 내용" }, { key: "b", body: "둘째 내용" }, { key: "c", body: "셋째 내용" }];
  const { transport } = setup({ type: "feed", entries: { expr: "$state.entries" }, selected: { state: "choice" }, on_select: { set_state: "choice" } }, { entries, choice: "c" });
  const second = (await screen.findByText("둘째 내용")).closest("article")!;
  const feed = second.closest(".ks-feed")!;
  second.focus();
  act(() => transport.emit({ event: "data.update", window_id: "viewer-window", view: { sources: {}, values: { "/ui/entries": { status: "ready", value: [entries[2], entries[0], entries[1]] } } } }));
  expect(feed.querySelectorAll('[tabindex="0"]')).toHaveLength(1);
  expect(feed.querySelector('[tabindex="0"]')?.textContent).toContain("둘째 내용");
  act(() => transport.emit({ event: "data.update", window_id: "viewer-window", view: { sources: {}, values: { "/ui/entries": { status: "ready", value: [entries[0], entries[2]] } } } }));
  expect(feed.querySelectorAll('[tabindex="0"]')).toHaveLength(1);
  expect(feed.querySelector('[tabindex="0"]')?.textContent).toContain("셋째 내용");
  act(() => transport.emit({ event: "data.update", window_id: "viewer-window", view: { sources: {}, values: { "/ui/entries": { status: "ready", value: [entries[0]] } } } }));
  expect(feed.querySelectorAll('[tabindex="0"]')).toHaveLength(1);
  expect(feed.querySelector('[tabindex="0"]')?.textContent).toContain("첫 내용");
});

it("allows the keyboard to reach a feed without selection for its item menu", async () => {
  setup({ type: "feed", entries: [{ key: "a", body: "읽기 전용" }] });
  const entry = (await screen.findByText("읽기 전용")).closest("article")!;
  expect(entry.getAttribute("tabindex")).toBe("0");
});

it("shows each property binding status and its recovery action", async () => {
  const { transport, calls } = setup({ type: "properties", fields: [
    { label: "값", value: { expr: "$state.field" } },
  ] }, { field: "준비됨" });
  await screen.findByText("준비됨");
  act(() => transport.emit({ event: "data.update", window_id: "viewer-window", view: {
    sources: {}, values: { "/ui/fields/0/value": { status: "loading" } },
  } }));
  expect(screen.getByRole("status", { name: "불러오는 중" })).toBeTruthy();
  act(() => transport.emit({ event: "data.update", window_id: "viewer-window", view: {
    sources: {}, values: { "/ui/fields/0/value": { status: "failed", message: "불러오기 실패", retry: ["sample"] } },
  } }));
  fireEvent.click(screen.getByRole("button", { name: "다시 받기" }));
  await waitFor(() => expect(calls).toHaveBeenCalledWith(expect.objectContaining({ op: "data.refresh", sources: ["sample"] })));
  act(() => transport.emit({ event: "data.update", window_id: "viewer-window", view: {
    sources: {}, values: { "/ui/fields/0/value": { status: "login_required", permission: "sample" } },
  } }));
  expect(screen.getByText("로그인이 필요합니다")).toBeTruthy();
  expect(screen.getByRole("button", { name: "로그인" })).toBeTruthy();
});

it("shows singleton objects in lists and select options", async () => {
  setup({ type: "stack", direction: "column", children: [
    { type: "list", items: { key: "one", title: "한 항목" } },
    { type: "select", options: { value: "one", label: "한 선택지" }, value: { state: "choice" }, on_change: { set_state: "choice" } },
  ] }, { choice: "one" });
  expect(await screen.findByRole("option", { name: "한 항목" })).toBeTruthy();
  expect(screen.getByRole("button", { name: "한 선택지" })).toBeTruthy();
});

it("accepts singleton groups, rows, children, feed entries and badges", async () => {
  setup({ type: "stack", direction: "column", children: [
    { type: "list", grouped: true, items: { title: "작은 묶음", items: { key: "l", title: "목록 항목", badges: { text: "표식" } } } },
    { type: "table", columns: [{ field: "name", label: "표 제목" }], rows: { key: "r", name: "표 항목" } },
    { type: "tree", items: { key: "p", title: "상위", children: { key: "c", title: "하위" } } },
    { type: "feed", entries: { key: "f", body: "흐름 본문" } },
  ] });
  expect(await screen.findByText("목록 항목")).toBeTruthy();
  expect(screen.getByText("표식")).toBeTruthy();
  expect(screen.getByText("표 항목")).toBeTruthy();
  expect(screen.getByText("흐름 본문")).toBeTruthy();
  fireEvent.click(screen.getByRole("treeitem", { name: "상위" }));
  expect(screen.getByRole("treeitem", { name: "하위" })).toBeTruthy();
});

it.each(["list", "table", "tree"] as const)("keeps one keyboard entry point after a focused %s item disappears", async (type) => {
  const items = [{ key: "a", title: "첫째" }, { key: "b", title: "둘째" }, { key: "c", title: "셋째" }];
  const block: Block = type === "table"
    ? { type, rows: { expr: "$state.items" }, columns: [{ field: "title", label: "이름" }], selected: { state: "choice" } }
    : { type, items: { expr: "$state.items" }, selected: { state: "choice" } };
  const { transport } = setup(block, { items, choice: "c" });
  const role = type === "list" ? "option" : type === "table" ? "row" : "treeitem";
  const second = await screen.findByRole(role, { name: "둘째" });
  second.focus();
  const pointer = type === "table" ? "/ui/rows" : "/ui/items";
  const container = type === "tree" ? screen.getByRole("tree") : type === "table" ? screen.getByRole("table") : screen.getByRole("listbox");
  act(() => transport.emit({ event: "data.update", window_id: "viewer-window", view: { sources: {}, values: { [pointer]: { status: "ready", value: [items[2], items[0], items[1]] } } } }));
  expect(container.querySelectorAll('[tabindex="0"]')).toHaveLength(1);
  expect(container.querySelector('[tabindex="0"]')?.textContent).toContain("둘째");
  act(() => transport.emit({ event: "data.update", window_id: "viewer-window", view: { sources: {}, values: { [pointer]: { status: "ready", value: [items[0], items[2]] } } } }));
  const tabbable = container.querySelectorAll('[tabindex="0"]');
  expect(tabbable).toHaveLength(1);
  expect(tabbable[0].textContent).toContain("셋째");
  act(() => transport.emit({ event: "data.update", window_id: "viewer-window", view: { sources: {}, values: { [pointer]: { status: "ready", value: [items[0]] } } } }));
  const fallback = container.querySelectorAll('[tabindex="0"]');
  expect(fallback).toHaveLength(1);
  expect(fallback[0].textContent).toContain("첫째");
});

it.each(["path", "children"] as const)("skips malformed tree items in %s mode", async (by) => {
  const entries: JsonValue[] = [
    { key: "good", title: "정상", path: "정상" },
    { key: "bad-path", path: 123 },
    { key: "bad-title", path: "가짜", title: {} },
    { key: "bad-meta", path: "숨김", title: "잘못된 메타", meta: {} },
    { key: "bad-children", path: "숨김2", title: "잘못된 자식", children: 42 },
    { key: "bad-badge", path: "숨김3", title: "잘못된 배지", badges: { text: "표식", color: 12 } },
  ];
  setup({ type: "tree", by, items: entries });
  expect(await screen.findByRole("treeitem", { name: "정상" })).toBeTruthy();
  expect(screen.getAllByRole("treeitem")).toHaveLength(1);
});

it("uses a selected child as the tree entry point when items arrive later", async () => {
  const { transport } = setup({ type: "tree", items: { expr: "$state.items" }, selected: { state: "choice" } }, { items: [], choice: "child" });
  await screen.findByText("없음");
  act(() => transport.emit({ event: "data.update", window_id: "viewer-window", view: { sources: {}, values: {
    "/ui/items": { status: "ready", value: [{ key: "parent", title: "상위", children: [{ key: "child", title: "선택한 하위" }] }] },
  } } }));
  const selected = await screen.findByRole("treeitem", { name: "선택한 하위" });
  expect(selected.tabIndex).toBe(0);
});

it("속성 배지는 잘린 동안만 초점을 받고 묶음의 폭 변화로 다시 판단한다", async () => {
  let width = 100;
  let resize = () => {};
  let groups = 0;
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockImplementation(function (this: HTMLElement) {
    return this.classList.contains("ks-badge") ? width : 600;
  });
  vi.spyOn(HTMLElement.prototype, "scrollWidth", "get").mockImplementation(function (this: HTMLElement) {
    return this.textContent === "짧은 권한" ? 60 : 160;
  });
  vi.stubGlobal("ResizeObserver", class {
    constructor(private callback: () => void) {}
    observe(element: HTMLElement) { if (element.classList.contains("ks-view-badges")) { groups++; resize = this.callback; } }
    unobserve() {}
    disconnect() {}
  });
  try {
    setup({ type: "properties", fields: [{ label: "권한", format: "badge", value: ["짧은 권한", "긴 권한 전체 이름"] }] });
    const short = await screen.findByText("짧은 권한");
    const long = screen.getByText("긴 권한 전체 이름");
    expect(short.hasAttribute("tabindex")).toBe(false);
    expect(long.getAttribute("tabindex")).toBe("0");
    expect(groups).toBe(1);
    width = 200;
    act(() => resize());
    expect(screen.getByText("긴 권한 전체 이름").hasAttribute("tabindex")).toBe(false);
    width = 100;
    act(() => resize());
    expect(screen.getByText("긴 권한 전체 이름").getAttribute("tabindex")).toBe("0");
    expect(groups).toBe(1);
  } finally { vi.unstubAllGlobals(); }
});

async function followFeed(initial: Array<{ key: string; body: string }>) {
  const { store } = setup({ type: "feed", follow: true, entries: { state: "entries" } } as unknown as Block, { entries: initial });
  const feed = await screen.findByRole("feed");
  let height = 900;
  Object.defineProperty(feed, "scrollHeight", { configurable: true, get: () => height });
  return { feed, grow: () => { height = 1200; }, initial, store };
}

it("피드가 바닥에 있으면 행 높이가 커지며 스크롤이 생겨도 새 항목을 따라간다", async () => {
  const { feed, grow, initial, store } = await followFeed([{ key: "k0", body: "첫째" }, { key: "k1", body: "둘째" }, { key: "k2", body: "셋째" }]);
  await act(async () => { feed.scrollTop = 420; fireEvent.scroll(feed); });
  grow();
  await act(async () => { fireEvent.scroll(feed); });
  await act(async () => { await store.call({ op: "window.set_state", window_id: "viewer-window", state: { entries: [...initial, { key: "k3", body: "새 댓글" }] } }); });
  expect(feed.scrollTop).toBe(1200);
});

it("사용자가 위로 스크롤한 피드는 새 항목이 와도 따라가지 않는다", async () => {
  const { feed, initial, store } = await followFeed([{ key: "k0", body: "첫째" }, { key: "k1", body: "둘째" }, { key: "k2", body: "셋째" }]);
  await act(async () => { feed.scrollTop = 420; fireEvent.scroll(feed); });
  await act(async () => { feed.scrollTop = 100; fireEvent.scroll(feed); });
  await act(async () => { await store.call({ op: "window.set_state", window_id: "viewer-window", state: { entries: [...initial, { key: "k3", body: "새 댓글" }] } }); });
  expect(feed.scrollTop).toBe(100);
});

function observeFeedResize() {
  const callbacks: Array<() => void> = [];
  vi.stubGlobal("ResizeObserver", class {
    constructor(private callback: ResizeObserverCallback) {}
    observe(target: HTMLElement) {
      if (target.classList.contains("ks-feed")) {
        callbacks.push(() => this.callback([{ target } as unknown as ResizeObserverEntry], this as unknown as ResizeObserver));
      }
    }
    unobserve() {}
    disconnect() {}
  });
  return () => callbacks.forEach((callback) => callback());
}

it("바닥에 있는 피드는 칸 높이가 줄어도 바닥을 따라간다", async () => {
  const resize = observeFeedResize();
  try {
    const { feed } = await followFeed([{ key: "k0", body: "첫째" }, { key: "k1", body: "둘째" }, { key: "k2", body: "셋째" }]);
    let height = 480;
    Object.defineProperty(feed, "clientHeight", { configurable: true, get: () => height });
    await act(async () => { feed.scrollTop = 420; fireEvent.scroll(feed); });
    height = 240;
    act(() => resize());
    expect(feed.scrollTop).toBe(900);
  } finally { cleanup(); vi.unstubAllGlobals(); }
});

it("위로 올려 둔 피드는 칸 높이가 줄어도 자리를 지킨다", async () => {
  const resize = observeFeedResize();
  try {
    const { feed } = await followFeed([{ key: "k0", body: "첫째" }, { key: "k1", body: "둘째" }, { key: "k2", body: "셋째" }]);
    let height = 480;
    Object.defineProperty(feed, "clientHeight", { configurable: true, get: () => height });
    await act(async () => { feed.scrollTop = 420; fireEvent.scroll(feed); });
    await act(async () => { feed.scrollTop = 100; fireEvent.scroll(feed); });
    height = 240;
    act(() => resize());
    expect(feed.scrollTop).toBe(100);
  } finally { cleanup(); vi.unstubAllGlobals(); }
});

it("이미지가 아닌 피드 첨부는 파일 칩으로 보이고 누르면 범용 뷰어를 연다", async () => {
  setup({ type: "feed", entries: [{ key: "a", body: "본문", media: [{ image: { asset: "doc" }, alt: "회의록.pdf" }] }] } as unknown as Block,
    {}, 4, { doc: "data:application/pdf;base64,JVBERi0=" });
  /* 처음에는 불러오는 자리 표시가 서고, 미디어가 닿으면 파일 칩으로 바뀐다. */
  const chip = await waitFor(() => {
    const element = screen.getByRole("button", { name: "회의록.pdf" });
    expect(element.classList.contains("ks-agent-attachment-file")).toBe(true);
    return element;
  });
  expect(chip.querySelector(".ks-agent-attachment-name")?.textContent).toBe("회의록.pdf");
  expect(chip.querySelector("img")).toBeNull();
  fireEvent.click(chip);
  await waitFor(() => expect(screen.getByRole("dialog").getAttribute("aria-label")).toBe("회의록.pdf"));
  expect(screen.getByText("application/pdf")).toBeTruthy();
});
it("subtitle이 있는 큰 그림 트리는 들여쓰기 한 단을 그림 열 폭과 열 사이 간격의 합으로 두고, 작은 그림 트리와 그림 없는 트리는 그대로다", async () => {
  const nested = (image: boolean, subtitle: boolean) => [{
    key: "root", title: "뿌리", ...(image ? { image: { asset: "photo" } } : {}), ...(subtitle ? { subtitle: "둘째 줄" } : {}),
    children: [{ key: "child", title: "자식", ...(image ? { image: { asset: "other" } } : {}), children: [{ key: "grandchild", title: "손자" }] }],
  }];
  const wrapperOf = (name: RegExp) => screen.getByRole("treeitem", { name }).closest<HTMLElement>("[data-tree-row]")!;
  const step = "var(--ks-tree-indent, var(--ks-space-4))";
  setup({ type: "tree", by: "children", default_expanded: true, items: nested(true, true) } as unknown as Block, {});
  await screen.findByRole("treeitem", { name: /손자/ });
  expect(screen.getByRole("tree").style.getPropertyValue("--ks-tree-indent")).toBe("calc(var(--ks-control-height) + var(--ks-space-2))");
  expect(wrapperOf(/뿌리/).style.paddingInlineStart).toBe("");
  expect(wrapperOf(/자식/).style.paddingInlineStart).toBe(`calc(1 * ${step})`);
  expect(wrapperOf(/손자/).style.paddingInlineStart).toBe(`calc(2 * ${step})`);
  cleanup();
  for (const [image, subtitle] of [[true, false], [false, false]] as const) {
    setup({ type: "tree", by: "children", default_expanded: true, items: nested(image, subtitle) } as unknown as Block, {});
    await screen.findByRole("treeitem", { name: /손자/ });
    expect(screen.getByRole("tree").style.getPropertyValue("--ks-tree-indent")).toBe("");
    expect(wrapperOf(/뿌리/).style.paddingInlineStart).toBe("");
    expect(wrapperOf(/자식/).style.paddingInlineStart).toBe(`calc(1 * ${step})`);
    expect(wrapperOf(/손자/).style.paddingInlineStart).toBe(`calc(2 * ${step})`);
    cleanup();
  }
});
it("그림 트리의 이름 바꾸기 줄은 보통 줄과 같은 열 차례(화살표 자리, 그림 열)를 갖고 그 항목 그림을 보이며 큰 그림 트리면 큰 크기 표시를 갖는다", async () => {
  const editTree = (items: unknown[], extra: Record<string, unknown> = {}) => ({
    type: "tree", by: "children", default_expanded: true, items, on_edit: [{ set_state: "last", value: { expr: "$event" } }], on_edit_cancel: [], ...extra,
  } as unknown as Block);
  const columnsOf = (element: Element) => [...element.querySelectorAll(":scope > .ks-file-tree-icon")];
  const editRowOf = async () => (await screen.findByRole("textbox", { name: "항목 이름" })).closest<HTMLElement>(".ks-file-tree-create-row")!;
  // 큰 그림 트리(subtitle 있음): 깊이 2 줄의 편집. 화살표 자리와 큰 그림 열 두 칸이고 그 항목의 그림이 그대로 보인다.
  setup(editTree([{ key: "root", title: "뿌리", subtitle: "둘째 줄", image: { asset: "root" }, children: [
    { key: "child", title: "자식", subtitle: "둘째 줄", image: { asset: "child" }, editing: true },
    { key: "other", title: "다른 자식", subtitle: "둘째 줄", image: { asset: "other" } },
  ] }]), {});
  let editRow = await editRowOf();
  let columns = columnsOf(editRow);
  expect(columns).toHaveLength(2);
  expect(columns[0].childElementCount).toBe(0);
  expect(columns[1].classList.contains("is-image")).toBe(true);
  expect(columns[1].classList.contains("is-large")).toBe(true);
  expect(columns[1].querySelector(".ks-media-thumbnail.ks-tree-image")).not.toBeNull();
  expect(editRow.classList.contains("is-large-image")).toBe(true);
  const sibling = columnsOf(screen.getByRole("treeitem", { name: /다른 자식/ }));
  expect(sibling.map((column) => column.className)).toEqual(columns.map((column) => column.className));
  expect(editRow.closest<HTMLElement>("[data-tree-row]")!.style.paddingInlineStart).toBe("calc(1 * var(--ks-tree-indent, var(--ks-space-4)))");
  cleanup();
  // 확인 모드의 큰 그림 트리: 화살표 자리, 확인 상자 자리, 그림 열 세 칸이다.
  setup(editTree([
    { key: "a", title: "하나", subtitle: "둘째 줄", image: { asset: "a" }, checked: true, editing: true },
    { key: "b", title: "둘", subtitle: "둘째 줄", image: { asset: "b" }, checked: false },
  ], { on_check: [] }), {});
  editRow = await editRowOf();
  columns = columnsOf(editRow);
  expect(columns).toHaveLength(3);
  expect(columns[1].querySelector(".ks-tree-check.is-checked")).not.toBeNull();
  expect(columns[2].classList.contains("is-large")).toBe(true);
  expect(columns[2].querySelector(".ks-media-thumbnail.ks-tree-image")).not.toBeNull();
  cleanup();
  // 작은 그림 트리(subtitle 없음): 그림 열은 작은 크기이고 큰 크기 표시가 없다.
  setup(editTree([{ key: "a", title: "하나", image: { asset: "a" }, editing: true }, { key: "b", title: "둘" }]), {});
  editRow = await editRowOf();
  columns = columnsOf(editRow);
  expect(columns).toHaveLength(2);
  expect(columns[1].classList.contains("is-image")).toBe(true);
  expect(columns[1].classList.contains("is-large")).toBe(false);
  expect(columns[1].querySelector(".ks-media-thumbnail.ks-tree-image")).not.toBeNull();
  expect(editRow.classList.contains("is-large-image")).toBe(false);
  cleanup();
  // 그림 없는 트리: 표식 한 칸(잎 아이콘)이고 그림 열이 없다. 이전 구조 그대로다.
  setup(editTree([{ key: "a", title: "하나", editing: true }, { key: "b", title: "둘", children: [{ key: "c", title: "셋" }] }]), {});
  editRow = await editRowOf();
  columns = columnsOf(editRow);
  expect(columns).toHaveLength(1);
  expect(columns[0].classList.contains("is-image")).toBe(false);
  expect(columns[0].querySelector("svg")).not.toBeNull();
  expect(editRow.querySelector(".ks-media-thumbnail")).toBeNull();
  expect(editRow.classList.contains("is-large-image")).toBe(false);
});
it("줄 목록은 그림이 있는 행의 점을 그림을 감싸는 요소 안에 의미 색 클래스로 그린다", async () => {
  vi.stubGlobal("ResizeObserver", class { observe() {} unobserve() {} disconnect() {} });
  setup({ type: "list", image_shape: "circle", items: [{ key: "a", title: "그림 행", image: { asset: "photo" }, dot: "positive" }, { key: "b", title: "아이콘 행", icon: "crop", dot: true }] } as unknown as Block);
  const row = await screen.findByRole("option", { name: "그림 행" });
  const dot = row.querySelector(".ks-list-lead > .ks-list-dot.tone-positive");
  expect(dot).not.toBeNull();
  expect(dot?.getAttribute("aria-hidden")).toBe("true");
  expect(dot?.closest(".ks-media-thumbnail")).toBeNull();
  expect(dot?.parentElement?.querySelector(":scope > .ks-media-thumbnail.is-circle")).not.toBeNull();
  expect(dot?.parentElement?.classList.contains("is-circle")).toBe(true);
  const iconRow = await screen.findByRole("option", { name: "아이콘 행" });
  expect(iconRow.querySelector(".ks-list-lead > .lucide-crop")).not.toBeNull();
  expect(iconRow.querySelector(".ks-list-lead > .ks-list-dot.tone-negative")).not.toBeNull();
  vi.unstubAllGlobals();
});
it("줄 목록은 그림이 없는 행의 점을 제목 바로 뒤에 그린다", async () => {
  vi.stubGlobal("ResizeObserver", class { observe() {} unobserve() {} disconnect() {} });
  setup({ type: "list", items: [{ key: "a", title: "점 행", color: "#abcdef", dot: "warning" }] } as unknown as Block);
  const row = await screen.findByRole("option", { name: "점 행" });
  const line = row.querySelector(".ks-list-content > .ks-list-title-line");
  expect(line?.firstElementChild?.classList.contains("ks-list-title")).toBe(true);
  expect(line?.lastElementChild?.classList.contains("tone-warning")).toBe(true);
  expect(row.querySelector(".ks-list-lead")).toBeNull();
  vi.unstubAllGlobals();
});
it.each([false, undefined] as const)("줄 목록은 dot이 %s이면 점도 감싸는 요소도 만들지 않는다", async (dot) => {
  vi.stubGlobal("ResizeObserver", class { observe() {} unobserve() {} disconnect() {} });
  setup({ type: "list", items: [{ key: "a", title: "그림 행", image: { asset: "photo" }, dot }, { key: "b", title: "글 행", dot }] } as unknown as Block);
  const withImage = await screen.findByRole("option", { name: "그림 행" });
  const plain = await screen.findByRole("option", { name: "글 행" });
  for (const row of [withImage, plain]) {
    expect(row.querySelector(".ks-list-dot")).toBeNull();
    expect(row.querySelector(".ks-list-lead, .ks-list-title-line")).toBeNull();
  }
  vi.unstubAllGlobals();
});
it("아이콘 목록은 점의 의미 색을 점 클래스로 전한다", async () => {
  vi.stubGlobal("ResizeObserver", class { observe() {} unobserve() {} disconnect() {} });
  setup({ type: "list", layout: "icons", items: [{ key: "a", title: "초록", dot: "positive" }] } as unknown as Block, {});
  const tile = await screen.findByRole("option", { name: "초록" });
  expect(tile.querySelector(".ks-badge.is-count.is-dot.tone-positive")).not.toBeNull();
  vi.unstubAllGlobals();
});

it("피드 한 줄에 이름과 배지, 메타, 본문을 나란히 표시하고 선택 배지와 흐림을 구분한다", async () => {
  setup({ type: "feed", entries: [{ key: "a", layout: "line", name: "이름", badges: ["필수", { text: "선택", optional: true }], meta: "시각", body: "첫 줄\n둘째 줄", tone: "muted" }] } as unknown as Block, {}, 74);
  const row = (await screen.findByText("이름")).closest("article")!;
  const line = row.querySelector(".ks-feed-line")!;
  expect(line.textContent).toContain("이름필수선택시각첫 줄");
  expect(line.textContent).not.toContain("둘째 줄");
  expect(within(line as HTMLElement).getByText("선택").closest(".is-optional")).toBeTruthy();
  expect(row.classList.contains("is-muted")).toBe(true);
});

it("고를 수 없는 피드 줄은 동작과 꺽쇠가 없고 다른 줄은 고를 수 있다", async () => {
  const { calls } = setup({ type: "feed", on_select: { set_state: "choice" }, entries: [
    { key: "a", layout: "line", body: "고르지 않음", selectable: false }, { key: "b", layout: "line", body: "고르기" },
  ] } as unknown as Block, { choice: "" }, 74);
  const disabled = (await screen.findByText("고르지 않음")).closest("article")!;
  const enabled = screen.getByText("고르기").closest("article")!;
  expect(disabled.querySelector(".ks-feed-line-chevron")).toBeNull();
  expect(enabled.querySelector(".ks-feed-line-chevron")).toBeTruthy();
  fireEvent.click(disabled);
  fireEvent.keyDown(disabled, { key: "Enter" });
  expect(calls.mock.calls.filter(([request]) => request.op === "data.act")).toHaveLength(0);
  fireEvent.click(enabled);
  await waitFor(() => expect(calls.mock.calls.filter(([request]) => request.op === "data.act")).toHaveLength(1));
});

it("자식이 있는 한 줄은 답글 배지 없이 줄을 눌러 접고 편다", async () => {
  setup({ type: "feed", on_select: { set_state: "choice" }, entries: [{ key: "p", layout: "line", selectable: false, body: "부모", collapsed: true, children: [{ key: "c", layout: "line", body: "자식" }] }] } as unknown as Block, { choice: "" }, 74);
  const row = (await screen.findByText("부모")).closest("article")!;
  expect(row.textContent).not.toContain("답글");
  expect(row.getAttribute("aria-expanded")).toBe("false");
  expect(row.querySelector(".ks-feed-line-toggle .lucide-chevron-down")).toBeTruthy();
  expect(row.querySelector(".ks-feed-line-chevron")).toBeNull();
  expect(screen.queryByText("자식")).toBeNull();
  fireEvent.click(row);
  expect(row.getAttribute("aria-expanded")).toBe("true");
  expect(row.querySelector(".ks-feed-line-toggle .lucide-chevron-up")).toBeTruthy();
  expect(screen.getByText("자식")).toBeTruthy();
  fireEvent.keyDown(row, { key: " " });
  expect(row.getAttribute("aria-expanded")).toBe("false");
  expect(row.querySelector(".ks-feed-line-toggle .lucide-chevron-down")).toBeTruthy();
  expect(screen.queryByText("자식")).toBeNull();
});

it("펼칠 수 있는 한 줄은 전문과 미리보기를 바꿔 보여 준다", async () => {
  setup({ type: "feed", format: "markdown", entries: [{ key: "a", layout: "line", expandable: true, body: "첫 줄\n\n**전문**" }] } as unknown as Block, {}, 74);
  const row = (await screen.findByText("첫 줄")).closest("article")!;
  expect(row.getAttribute("aria-expanded")).toBe("false");
  expect(row.querySelector(".ks-feed-line-toggle")).toBeNull();
  fireEvent.click(row);
  expect(row.getAttribute("aria-expanded")).toBe("true");
  expect(row.querySelector(".ks-feed-line-toggle")).toBeNull();
  expect(row.querySelector(".ks-feed-line-body")).toBeNull();
  expect(within(row).getByText("전문").tagName).toBe("STRONG");
  fireEvent.keyDown(row, { key: "Enter" });
  expect(row.querySelector(".ks-feed-line-body")?.textContent).toBe("첫 줄");
});

it("시간선 피드는 그림 없는 루트 줄에 점을 표시한다", async () => {
  setup({ type: "feed", timeline: true, entries: [{ key: "a", layout: "line", body: "항목" }] } as unknown as Block, {}, 74);
  const row = (await screen.findByText("항목")).closest("article")!;
  expect(row.closest(".ks-feed")?.classList.contains("has-timeline")).toBe(true);
  expect(row.querySelector(".ks-feed-dot")).toBeTruthy();
});

it("미리보기 본문이 넘치지 않으면 서식을 보이고 펼침 동작이 없다", async () => {
  vi.spyOn(HTMLElement.prototype, "scrollHeight", "get").mockReturnValue(30);
  setup({ type: "feed", format: "markdown", entries: [{ key: "a", layout: "line", preview_lines: 3, body: "**짧은 글**" }] } as unknown as Block, {}, 74);
  const text = await screen.findByText("짧은 글");
  const row = text.closest("article")!;
  expect(text.tagName).toBe("STRONG");
  expect(row.getAttribute("aria-expanded")).toBeNull();
  expect(row.querySelector(".ks-feed-line-toggle")).toBeNull();
  fireEvent.click(row);
  expect(row.getAttribute("aria-expanded")).toBeNull();
});

it("넘친 미리보기를 펼치고 링크를 눌러도 접지 않는다", async () => {
  vi.spyOn(window, "open").mockImplementation(() => null);
  vi.spyOn(HTMLElement.prototype, "scrollHeight", "get").mockReturnValue(120);
  const { calls } = setup({ type: "feed", format: "markdown", entries: [{ key: "a", layout: "line", preview_lines: 2, body: "**긴 글** [링크](https://example.com)" }] } as unknown as Block, {}, 74);
  const row = (await screen.findByText("긴 글")).closest("article")!;
  await waitFor(() => expect(row.getAttribute("aria-expanded")).toBe("false"));
  expect(row.querySelector(".ks-feed-line-toggle .lucide-chevron-down")).toBeTruthy();
  fireEvent.click(row);
  expect(row.getAttribute("aria-expanded")).toBe("true");
  fireEvent.click(within(row).getByText("링크"));
  expect(row.getAttribute("aria-expanded")).toBe("true");
  await waitFor(() => expect(calls.mock.calls.some(([request]) => request.op === "external.open")).toBe(true));
});

it("고를 수 있는 상위 한 줄은 자식을 접지 않고 선택만 한다", async () => {
  const { calls } = setup({ type: "feed", on_select: { set_state: "choice" }, entries: [{ key: "p", layout: "line", body: "상위", children: [{ key: "c", body: "하위" }] }] } as unknown as Block, { choice: "" }, 74);
  const row = (await screen.findByText("상위")).closest("article")!;
  expect(row.getAttribute("aria-expanded")).toBeNull();
  expect(row.querySelector(".ks-feed-line-toggle")).toBeNull();
  fireEvent.click(row);
  expect(screen.getByText("하위")).toBeTruthy();
  await waitFor(() => expect(calls.mock.calls.filter(([request]) => request.op === "data.act")).toHaveLength(1));
});

it("마크다운 한 줄 미리보기는 기호 없이 글만 보인다", async () => {
  setup({ type: "feed", format: "markdown", entries: [{ key: "a", layout: "line", body: "# **굵게** [링크](https://example.com) `코드`" }] } as unknown as Block, {}, 74);
  const row = (await screen.findByText(/굵게/)).closest("article")!;
  expect(row.querySelector(".ks-feed-line-body")?.textContent).toBe("굵게 링크 코드");
});

it("접는 한 줄은 두 번 누름의 글 선택을 막는다", async () => {
  setup({ type: "feed", entries: [{ key: "p", layout: "line", selectable: false, body: "묶음", children: [{ key: "c", body: "하위" }] }] } as unknown as Block, {}, 74);
  const row = (await screen.findByText("묶음")).closest("article")!;
  const event = new MouseEvent("mousedown", { bubbles: true, cancelable: true, detail: 2 });
  expect(row.dispatchEvent(event)).toBe(false);
});
