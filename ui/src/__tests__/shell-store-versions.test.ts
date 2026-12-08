import { describe, expect, it } from "vitest";
import type { CoreEvent, ShellSnapshot } from "../contract/contract";
import type { CoreTransport } from "../core/core-transport";
import { createShellStore } from "../core/shell-store";
import { makeTestSnapshot } from "./fixtures";

function manualCore(initial: ShellSnapshot) {
  let listener: (event: CoreEvent) => void = () => undefined;
  let reply: () => void = () => undefined;
  const replied = new Promise<void>((resolve) => { reply = resolve; });
  const transport: CoreTransport = {
    call: (async () => {
      await replied;
      return { op: "state.get", snapshot: structuredClone(initial), sequence: 1 };
    }) as CoreTransport["call"],
    subscribe(next) {
      listener = next;
      return () => undefined;
    },
  };
  const emit = (sequence: number, snapshot: ShellSnapshot, unchanged = false) => listener({
    event: "state.changed",
    sequence,
    snapshot: structuredClone(unchanged ? { ...snapshot, shared: { ...snapshot.shared, app_versions: [] } } : snapshot),
    ...(unchanged ? { app_versions_unchanged: true } : {}),
  });
  return { transport, reply, emit };
}

function renamedWindow(snapshot: ShellSnapshot, x: number): ShellSnapshot {
  return { ...snapshot, shared: { ...snapshot.shared, windows: snapshot.shared.windows.map((item) => ({ ...item, rect: { ...item.rect, x } })) } };
}

describe("화면 상점의 앱 정의", () => {
  it("정의 없는 사건에는 직전 정의를 유지하고, 정의가 실린 사건은 새 정의로 바꾼다", async () => {
    const initial = makeTestSnapshot();
    const core = manualCore(initial);
    const store = createShellStore(core.transport);
    core.reply();
    await store.ready;
    const versions = store.getSnapshot()!.shared.app_versions;
    expect(versions.length).toBeGreaterThan(0);

    core.emit(2, renamedWindow(initial, 77), true);
    expect(store.getSnapshot()!.shared.windows[0].rect.x).toBe(77);
    expect(store.getSnapshot()!.shared.app_versions).toBe(versions);

    const added = { ...versions[0], app_id: "added-app" };
    core.emit(3, { ...initial, shared: { ...initial.shared, app_versions: [...versions, added] } });
    expect(store.getSnapshot()!.shared.app_versions.map((item) => item.app_id)).toContain("added-app");
    store.dispose();
  });

  it("첫 상태 응답보다 먼저 온 정의 없는 사건은 응답의 정의에 얹는다", async () => {
    const initial = makeTestSnapshot();
    const core = manualCore(initial);
    const store = createShellStore(core.transport);
    core.emit(2, renamedWindow(initial, 88), true);
    expect(store.getSnapshot()).toBeNull();
    core.reply();
    await store.ready;
    expect(store.getSnapshot()!.shared.windows[0].rect.x).toBe(88);
    expect(store.getSnapshot()!.shared.app_versions).toHaveLength(initial.shared.app_versions.length);
    store.dispose();
  });
});
