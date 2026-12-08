import type {
  AdoptableConversation,
  AppDefinition,
  AppWindow,
  ConversationItem, ConversationModel, ConversationThread, ConversationUpload,
  ConversationProfile, ConversationStart,
  CoreError,
  CoreEvent,
  CoreReply,
  CoreRequest,
  FileEntry,
  Grant,
  LinkStatus,
  MediaPlayback,
  PcAccess,
  Rect,
  ShellSnapshot,
  WebPage,
  VisibleView,
  StorageEntryDecl,
  DesktopWallpaper,
} from "../contract/contract";
import type { JsonValue } from "../contract/serde_json/JsonValue";
import { SHARE_TEXT_MAX_BYTES } from "../contract/limits";
import { toCoreError, type CoreTransport } from "./core-transport";
import { SHELL_REALTIME_NATIVE_CORE_REQUIRED } from "../contract/shell-errors";
import { createFakeData, type FakeDataSeed } from "./fake-data";
import { fillDefinitionDefaults } from "./app-defaults";

export interface FakeTransportSeed {
  snapshot: ShellSnapshot;
  folder: { root_path: string; root_name: string } | null;
  files: Record<string, string>;
  conversation?: FakeConversationSeed;
  updateRestartError?: string;
  data?: FakeDataSeed;
  storage?: Array<{ window_id: string; entry: string; content: JsonValue }>;
  storageWriteDelayMs?: number;
  webUnavailable?: boolean;
  media?: Record<string, string>;
  /** 미디어 키 → 실패 문구와 오류 id. 큰 첨부의 실패 화면을 잡을 때 쓴다. */
  mediaErrors?: Record<string, string | { message: string; id?: string }>;
  /** 미디어 키 → 실패 문구와 오류 id. 크기 요청이 없는 원본 읽기만 실패한다. */
  mediaOriginalErrors?: Record<string, string | { message: string; id?: string }>;
  /** 미디어 키 → 지연(ms). 크기 요청이 없는 원본 읽기만 늦춘다. 뷰어의 로딩 화면을 잡을 때 쓴다. */
  mediaOriginalDelayMs?: Record<string, number>;
  playback?: Record<string, MediaPlayback>;
  /** 있으면 `data.media.save`가 취소로 끝난다. */
  saveCancelled?: boolean;
  /** 있으면 `data.media.save`가 이 문구로 실패한다. */
  saveError?: string;
  /** 있으면 호스트가 스스로 고른 저장 위치로 응답한다(iOS 파일 앱). */
  saveLocation?: string;
  /** 배경 그림 자산 id → 서버가 돌려주는 원본. */
  wallpaperMedia?: Record<string, { data_base64: string; mime: string }>;
  wallpaperUploadError?: string;
  wallpaperUploadDelayMs?: number;
  /** 데스크톱 id → 미디어 응답 지연. 늦은 응답 역전 시험에 쓴다. */
  wallpaperMediaDelayMs?: Record<string, number>;
  /** 배경 그림 읽기가 연결된 상태에서도 이 문구로 실패한다. */
  wallpaperMediaError?: string;
}

interface FakeConversationSeed {
  thread: ConversationThread | null;
  items: ConversationItem[];
  older?: ConversationItem[];
  olderPages?: ConversationItem[][];
  models: ConversationModel[];
  profiles?: ConversationProfile[];
  start?: ConversationStart;
  loginRequired?: boolean;
  conflict?: boolean;
  delayMs?: number;
  getError?: string;
  sendDelayMs?: number;
  sendError?: string;
  /** 시험이 「보내는 중」 상태를 잡아 둘 관문. 있으면 지연 대기 뒤, item을 넣기 전에 기다린다. */
  waitForSend?: () => Promise<void>;
  /** 시험이 「연결하는 중」 상태를 잡아 둘 관문. 있으면 연결을 끝내기 전에 기다린다. */
  waitForAttach?: () => Promise<void>;
  /** 시작과 연결이 이 오류로 실패한다. 시작 판의 오류 자리를 보려고 쓴다. */
  startError?: CoreError;
  /** 이미 있는 기록의 첨부 내용. 키는 `item_id:attachment_id`다. `url`이면 받을 때 내려받는다. */
  uploads?: Record<string, ConversationUpload | { name: string; mime: string; url: string }>;
  draft?: { request_id: string; text: string; attachments: ConversationUpload[]; failed: boolean };
  /** 연결한 대화임을 표시한다. 없으면 이 작업이 만든 대화다. */
  attached?: boolean;
  /** 이 작업이 이미 가진 대화. 시작 판에서 다시 연결할 수 있다. */
  own?: ConversationThread | null;
  /** 연결할 수 있는 다른 대화. */
  adoptable?: AdoptableConversation[];
}

export interface FakeTransport extends CoreTransport {
  getFiles(): Record<string, string>;
  subscribeFiles(listener: () => void): () => void;
  getWebViews(): FakeWebViewSnapshot[];
  subscribeWebViews(listener: () => void): () => void;
  getWebPlaces(): Array<{ window_id: string; bounds: Rect | null }>;
  getWebAttachCount(windowId: string): number;
  /** Test and harness controls; the real core does not expose these methods. */
  setLink(status: LinkStatus): void;
  emit(event: Exclude<CoreEvent, { event: "state.changed" }> | { event: "state.changed"; snapshot: ShellSnapshot; sequence?: number }): void;
  getShareCalls(): Array<{ window_id: string; view: VisibleView }>;
  getCalls(): CoreRequest[];
  failNextStorageWrite(message: string): void;
}

export interface FakeWebViewSnapshot {
  windowId: string;
  page: WebPage;
  bounds: Rect | null;
}

interface FakeFile {
  text: string;
  revision: string;
}

/** 가짜 코어의 파일 목록이 모든 항목에 주는 바뀐 시각. */
const FAKE_MODIFIED = "2026-10-30T01:00:00Z";
const FAKE_PC_ROOTS: FileEntry[] = [
  { name: "문서", path: "documents", kind: "dir", size: 0, modified: "", root_kind: "known" },
  { name: "다운로드", path: "downloads", kind: "dir", size: 0, modified: "", root_kind: "known" },
  { name: "로컬 디스크 (C:)", path: "C", kind: "dir", size: 0, modified: "", root_kind: "volume" },
];

interface FakeWebView {
  page: WebPage;
  history: string[];
  historyIndex: number;
  bounds: Rect | null;
}

function clone<T>(value: T): T {
  return JSON.parse(JSON.stringify(value)) as T;
}

function fail(code: CoreError["code"], message: string, details: string[] = [], id?: string): never {
  throw { code, message, details, ...(id ? { id } : {}) } satisfies CoreError;
}

function validRelativePath(path: string, allowEmpty = false): boolean {
  if (path === "") return allowEmpty;
  return !path.startsWith("/")
    && !path.endsWith("/")
    && path.split("/").every((part) => part !== "" && part !== "." && part !== ".." && !/[\\:\0]/.test(part));
}

function isFakeHttpAddress(value: string): boolean {
  if (!/^https?:\/\//i.test(value)) return false;
  try {
    const url = new URL(value);
    return url.protocol === "http:" || url.protocol === "https:";
  } catch {
    return false;
  }
}

/// 앱 정의가 가짜 코어로 들어오는 모든 길(시드와 state.changed)이 쓰는 함수다.
/// 코어의 serde가 읽을 때 채우는 기본값을 스냅숏 안의 정의마다 채운 새 스냅숏을 돌려준다.
function fillSnapshotDefinitions(snapshot: ShellSnapshot): ShellSnapshot {
  const cloned = clone(snapshot);
  return {
    ...cloned,
    shared: {
      ...cloned.shared,
      app_versions: cloned.shared.app_versions.map((version) => ({
        ...version,
        definition: fillDefinitionDefaults(version.definition),
      })),
    },
  };
}

export function createFakeTransport(seed: FakeTransportSeed): FakeTransport {
  let snapshot: ShellSnapshot = fillSnapshotDefinitions(seed.snapshot);
  let sequence = 0;
  let sentVersions: ShellSnapshot["shared"]["app_versions"] | null = null;
  const files = new Map<string, FakeFile>();
  const storage = new Map<string, { content: JsonValue; revision: string }>();
  const eventListeners = new Set<(event: CoreEvent) => void>();
  const fileListeners = new Set<() => void>();
  const webListeners = new Set<() => void>();
  const webViews = new Map<string, FakeWebView>();
  const webAttachCounts = new Map<string, number>();
  const shareCalls: Array<{ window_id: string; view: VisibleView }> = [];
  const calls: CoreRequest[] = [];
  const webPlaces: Array<{ window_id: string; bounds: Rect | null }> = [];
  const pcOpenedFileGrants = new Set<string>();
  let revisionNumber = 1;
  let storageFailure: string | null = null;
  let windowNumber = 1;
  const conversation = seed.conversation ? clone(seed.conversation) : null;
  // 관문은 함수라 clone에 남지 않는다. 원래 시드에서 따로 쥔다.
  const waitForSend = seed.conversation?.waitForSend;
  const waitForAttach = seed.conversation?.waitForAttach;
  const conversationOlderPages = conversation?.olderPages ?? (conversation?.older?.length ? [conversation.older] : []);
  let conversationLoggedIn = !conversation?.loginRequired;
  let conversationWatching = false;
  const conversationAttachments = new Map<string, ConversationUpload | { name: string; mime: string; url: string }>(Object.entries(seed.conversation?.uploads ?? {}));
  for (const [path, text] of Object.entries(seed.files)) {
    files.set(path, { text, revision: `fake-revision-${revisionNumber++}` });
  }
  const wallpaperAssets = new Map<string, { data_base64: string; mime: string }>(
    Object.entries(seed.wallpaperMedia ?? {}).map(([asset, media]) => [asset, { ...media }]));
  let wallpaperNumber = 1;

  const emitState = () => {
    const unchanged = snapshot.shared.app_versions === sentVersions;
    sentVersions = snapshot.shared.app_versions;
    const sent = unchanged ? { ...snapshot, shared: { ...snapshot.shared, app_versions: [] } } : snapshot;
    const event: CoreEvent = { event: "state.changed", snapshot: clone(sent), sequence: ++sequence, ...(unchanged ? { app_versions_unchanged: true } : {}) };
    for (const listener of eventListeners) listener(event);
  };

  const emit = (event: Exclude<CoreEvent, { event: "state.changed" }> | { event: "state.changed"; snapshot: ShellSnapshot; sequence?: number }) => {
    if (event.event === "state.changed") {
      snapshot = fillSnapshotDefinitions(event.snapshot);
      sentVersions = snapshot.shared.app_versions;
      const next = { ...event, snapshot: clone(snapshot), sequence: ++sequence };
      for (const listener of eventListeners) listener(clone(next));
    } else for (const listener of eventListeners) listener(clone(event));
  };

  const delay = (milliseconds: number) => new Promise<void>((resolve) => setTimeout(resolve, milliseconds));

  const watchConversation = () => {
    if (!conversation?.thread || conversationWatching) return;
    conversationWatching = true;
    setTimeout(() => emit({ event: "conversation.update", thread_id: conversation.thread!.id, update: { kind: "snapshot", snapshot: { cursor: "1", busy: false, tool: null, stream_id: null, text: null, items: clone(conversation.items) } } }), 20);
  };

  const findWindow = (windowId: string): AppWindow => {
    const window = snapshot.shared.windows.find((item) => item.id === windowId);
    if (!window) return fail("not_found", "앱 창을 찾을 수 없습니다");
    return window;
  };

  const patchWindow = (windowId: string, patch: Partial<AppWindow>): AppWindow => {
    const updated = { ...findWindow(windowId), ...patch, updated_at: new Date().toISOString() };
    snapshot = {
      ...snapshot,
      shared: { ...snapshot.shared, windows: snapshot.shared.windows.map((item) => item.id === windowId ? updated : item) },
    };
    emitState();
    return updated;
  };

  const definitionFor = (window: AppWindow): AppDefinition | null => snapshot.shared.app_versions
    .find((version) => version.app_id === window.app_id && version.version === window.app_version)
    ?.definition ?? null;

  const storageEntry = (windowId: string, entry: string) => {
    const window = findWindow(windowId);
    const declaration = definitionFor(window)?.storage?.entries.find((item) => item.id === entry);
    if (!declaration) return fail("not_found", "저장 항목을 찾을 수 없습니다");
    const workspace = snapshot.shared.desktops.find((desktop) => desktop.id === window.desktop_id)?.workspace_id;
    const key = declaration.key.replace("{workspace_id}", workspace ?? "");
    return { window, declaration, key, id: JSON.stringify([window.app_id, key]) };
  };
  for (const item of seed.storage ?? []) {
    const { id } = storageEntry(item.window_id, item.entry);
    storage.set(id, { content: clone(item.content), revision: `fake-revision-${revisionNumber++}` });
  }
  const emitStorage = (appId: string, key: string, declaration: StorageEntryDecl, revision: string | null) => {
    for (const window of snapshot.shared.windows) {
      if (window.app_id !== appId) continue;
      const target = storageEntry(window.id, declaration.id);
      if (target.key !== key) continue;
      emit({ event: "storage.update", window_id: window.id, update: { kind: "changed", changed: {
        bucket_id: appId, item: { entry_id: declaration.id, key, kind: declaration.kind, revision, exists: revision !== null },
      } } });
    }
  };

  const data = createFakeData(seed.data ?? {}, findWindow, (window) => definitionFor(window) ?? undefined,
    async (windowId, patch) => { await callRequest({ op: "window.patch_state", window_id: windowId, patch }); },
    (windowId, view) => emit({ event: "data.update", window_id: windowId, view }));

  const permissionFor = (windowId: string, permission: string) => {
    const window = findWindow(windowId);
    const definition = definitionFor(window);
    const declaration = definition?.permissions.find((item) => item.id === permission && item.module === "files");
    if (!declaration || declaration.module !== "files") return fail("permission_denied", "앱이 선언하지 않은 파일 권한입니다");
    return { window, declaration };
  };

  const requireGrant = (windowId: string, permission: string): Grant => {
    const { window, declaration } = permissionFor(windowId, permission);
    if (declaration.scope === "pc") {
      const access = snapshot.device.pc_access.find((item) => item.app_id === window.app_id && item.permission === permission);
      if (!access) return fail("not_granted", "이 PC의 파일 읽기를 먼저 허용해야 합니다");
      return { window_id: windowId, permission, root_path: "", root_name: declaration.label, granted_at: access.granted_at };
    }
    const grant = snapshot.device.grants.find((item) => item.window_id === windowId && item.permission === permission);
    if (!grant) return fail("not_granted", "이 기기에서 폴더를 먼저 골라야 합니다");
    return grant;
  };

  const grantKey = (windowId: string, permission: string) => JSON.stringify([windowId, permission]);

  const filePathForGrant = (grant: Grant, path: string, pcOpened = false): string => {
    let rooted = path;
    if (grant.root_path) rooted = path ? `${grant.root_path}/${path}` : grant.root_path;
    return pcOpened || files.has(rooted) ? rooted : path;
  };

  const directoryExists = (directory: string): boolean => directory === ""
    || [...files.keys()].some((path) => path.startsWith(`${directory}/`));

  const emitWebViews = () => {
    for (const listener of webListeners) listener();
  };

  const updateWindowState = (windowId: string, state: AppWindow["state"]) => {
    const window = findWindow(windowId);
    const updated = { ...window, state: clone(state), updated_at: new Date().toISOString() };
    snapshot = {
      ...snapshot,
      shared: {
        ...snapshot.shared,
        windows: snapshot.shared.windows.map((item) => item.id === windowId ? updated : item),
      },
    };
    emitState();
    return updated;
  };

  const appCurrentDefinition = (appId: string): AppDefinition | null => {
    const app = snapshot.shared.apps.find((item) => item.id === appId);
    return app
      ? snapshot.shared.app_versions.find((version) => version.app_id === appId && version.version === app.current_version)?.definition ?? null
      : null;
  };

  const emitWebPage = (windowId: string) => {
    const view = webViews.get(windowId);
    if (!view) return;
    emit({ event: "web.update", window_id: windowId, page: clone(view.page) });
    const window = snapshot.shared.windows.find((item) => item.id === windowId);
    const definition = window ? definitionFor(window) : null;
    const block = definition?.ui.type === "web_view" ? definition.ui : null;
    if (!window || !block?.on_navigate) return;
    const state = { ...window.state, [block.on_navigate.set_state]: view.page.url };
    updateWindowState(windowId, state);
  };

  const makeWebPage = (url: string, historyIndex: number, history: string[]): WebPage => ({
    url,
    title: "가짜 페이지",
    loading: false,
    can_go_back: historyIndex > 0,
    can_go_forward: historyIndex < history.length - 1,
  });

  const raiseWindow = (windowId: string): AppWindow => {
    const window = findWindow(windowId);
    const topZ = Math.max(0, ...snapshot.shared.windows
      .filter((item) => item.desktop_id === window.desktop_id)
      .map((item) => item.z));
    return patchWindow(windowId, { minimized: false, z: topZ + 1 });
  };

  async function callRequest(request: CoreRequest): Promise<CoreReply> {
    if (request.op.startsWith("connection.realtime.")) throw SHELL_REALTIME_NATIVE_CORE_REQUIRED();
    calls.push(clone(request));
    switch (request.op) {
      case "profiler.report":
        return { op: "profiler.report" };
      case "share.freeze":
        return { op: "share.freeze", frozen: false };
      case "share.capture":
        return { op: "share.capture", captured: false };
      case "share.unfreeze":
        return { op: "share.unfreeze" };
      case "share.set": {
        const window = findWindow(request.window_id);
        if (snapshot.sharing.includes(request.window_id) === request.on) return { op: "share.set" };
        snapshot = {
          ...snapshot,
          sharing: request.on ? [...snapshot.sharing, request.window_id] : snapshot.sharing.filter((id) => id !== request.window_id),
          shared: {
            ...snapshot.shared,
            desktops: snapshot.shared.desktops.map((desktop) => {
              if (desktop.id !== window.desktop_id) return desktop;
              const sharing = desktop.sharing ?? [];
              return {
                ...desktop,
                sharing: request.on
                  ? sharing.includes(request.window_id) ? sharing : [...sharing, request.window_id]
                  : sharing.filter((id) => id !== request.window_id),
              };
            }),
          },
        };
        emitState();
        return { op: "share.set" };
      }
      case "share.view":
        findWindow(request.window_id);
        if (!snapshot.sharing.includes(request.window_id)) return { op: "share.view" };
        if (new TextEncoder().encode(request.view.text).length > SHARE_TEXT_MAX_BYTES) return fail("invalid_request", "같이 보기 글이 너무 깁니다");
        shareCalls.push({ window_id: request.window_id, view: clone(request.view) });
        return { op: "share.view" };
      case "state.get":
        return { op: "state.get", snapshot: clone(snapshot), sequence };
      case "shell.preferences.set_default":
      case "shell.preferences.answer": {
        if (snapshot.link.state !== "connected" || !snapshot.shared.preferences) return fail("server", "서버에 연결되어 있지 않습니다", [], "SERVER_PREFERENCES_NOT_CONNECTED");
        const old = snapshot.shared.preferences;
        const preferences = {
          revision: old.revision + 1,
          default_message_app_id: request.op === "shell.preferences.set_default" ? request.app_id : request.use_as_default ? request.app_id : old.default_message_app_id,
          asked_message_app_ids: request.op === "shell.preferences.answer" && !old.asked_message_app_ids.includes(request.app_id)
            ? [...old.asked_message_app_ids, request.app_id] : old.asked_message_app_ids,
        };
        snapshot = { ...snapshot, shared: { ...snapshot.shared, preferences } };
        emitState();
        return { op: request.op, preferences };
      }
      case "data.attach":
        return { op: "data.attach", view: await data.attach(request.window_id) };
      case "data.dormant":
        return { op: "data.dormant" };
      case "data.detach":
        data.detach(request.window_id);
        return { op: "data.detach" };
      case "data.read":
        return { op: "data.read", ...data.read(request.window_id) };
      case "data.refresh":
        await data.refresh(request.window_id, request.sources ?? []);
        return { op: "data.refresh" };
      case "data.more":
        return { op: "data.more", started: await data.more(request.window_id, request.source) };
      case "data.act":
        await data.act(request.window_id, request.pointer, request.event ?? null, request.item);
        return { op: "data.act", sequence };
      case "app.icon": {
        const definition = snapshot.shared.app_versions.find((item) => item.app_id === request.app_id && item.version === request.app_version)?.definition;
        if (!definition) return fail("not_found", "앱 정의를 찾을 수 없습니다");
        if (!definition.icon) return { op: "app.icon", media: null };
        const url = seed.media?.[definition.icon.asset];
        if (!url) return fail("not_found", "아이콘을 찾을 수 없습니다");
        const response = await fetch(url);
        if (!response.ok) return fail("not_found", "아이콘을 찾을 수 없습니다");
        const bytes = new Uint8Array(await response.arrayBuffer());
        const encoded = btoa(Array.from(bytes, (byte) => String.fromCharCode(byte)).join(""));
        return { op: "app.icon", media: { mime: response.headers.get("content-type")?.split(";")[0] || "image/png", data_base64: encoded, width: null, height: null } };
      }
      case "data.media":
      case "data.media.open": {
        const key = "blob" in request.media ? request.media.blob : "asset" in request.media ? request.media.asset : "app_icon" in request.media ? request.media.app_icon : request.media.path;
        const playback = seed.playback?.[key];
        if (request.op === "data.media.open" && playback) return { op: "data.media.open", playback };
        const mediaError = (request.op === "data.media" && request.max_px == null ? seed.mediaOriginalErrors?.[key] : undefined) ?? seed.mediaErrors?.[key];
        if (mediaError) {
          const detail = typeof mediaError === "string" ? { message: mediaError } : mediaError;
          return fail("io", detail.message, [], detail.id);
        }
        const originalDelay = request.op === "data.media" && request.max_px == null ? seed.mediaOriginalDelayMs?.[key] : undefined;
        if (originalDelay) await new Promise((resolve) => setTimeout(resolve, originalDelay));
        const url = seed.media?.[key];
        if (!url) return fail("not_found", "미디어를 찾을 수 없습니다");
        const response = await fetch(url);
        if (!response.ok) return fail("not_found", "미디어를 찾을 수 없습니다");
        const bytes = new Uint8Array(await response.arrayBuffer());
        const encoded = btoa(Array.from(bytes, (byte) => String.fromCharCode(byte)).join(""));
        const media = { mime: response.headers.get("content-type")?.split(";")[0] || "image/png", data_base64: encoded, width: null, height: null };
        return request.op === "data.media" ? { op: "data.media", media } : { op: "data.media.open", playback: { kind: "inline", media } };
      }
      case "data.media.close": return { op: "data.media.close" };
      case "data.media.status": return { op: "data.media.status", error: null };
      case "data.media.save": {
        if (seed.saveError) return fail("io", seed.saveError);
        return {
          op: "data.media.save",
          cancelled: seed.saveCancelled ?? false,
          ...(seed.saveLocation ? { saved_to: seed.saveLocation } : {}),
        };
      }
      case "external.open": {
        const url = new URL(request.url);
        if (url.protocol !== "http:" && url.protocol !== "https:") return fail("invalid_request", "주소가 올바르지 않습니다");
        globalThis.window.open(url.href, "_blank", "noopener,noreferrer");
        return { op: "external.open" };
      }
      case "connection.login":
        if (conversation) { if (conversation.delayMs) await delay(conversation.delayMs); conversationLoggedIn = true; return { op: "connection.login" }; }
        return fail("unavailable", "로그인을 사용할 수 없습니다");
      case "conversation.get": {
        if (!conversation) return fail("unavailable", "대화를 사용할 수 없습니다");
        if (conversation.delayMs) await delay(conversation.delayMs);
        if (!conversationLoggedIn) return fail("login_required", "로그인이 필요합니다");
        if (conversation.conflict) return fail("binding_conflict", "대화 연결이 충돌합니다");
        if (conversation.getError) return fail("server", conversation.getError);
        if (conversation.draft) emit({ event: "conversation.draft", window_id: request.window_id, ...conversation.draft });
        watchConversation();
        return { op: "conversation.get", thread: clone(conversation.thread), items: clone(conversation.items), cursor: "1", next_before: conversationOlderPages.length ? "older-0" : undefined, models: clone(conversation.models), profiles: clone(conversation.profiles ?? []), start: clone(conversation.start ?? { profile: conversation.profiles?.find((profile) => profile.available)?.id ?? "", model: conversation.models.find((model) => model.available)?.id ?? null }), attached: Boolean(conversation.attached), own: conversation.thread ? null : clone(conversation.own ?? null), adoptable: conversation.thread ? [] : clone(conversation.adoptable ?? []) };
      }
      case "conversation.history": {
        if (!conversation) return fail("unavailable", "대화를 사용할 수 없습니다");
        if (conversation.delayMs) await delay(conversation.delayMs);
        const page = Number(request.before.slice("older-".length));
        return { op: "conversation.history", items: clone(conversationOlderPages[page] ?? []), next_before: page + 1 < conversationOlderPages.length ? `older-${page + 1}` : undefined };
      }
      case "conversation.create": {
        if (!conversation) return fail("unavailable", "대화를 사용할 수 없습니다");
        if (conversation.delayMs) await delay(conversation.delayMs);
        if (!conversationLoggedIn) return fail("login_required", "로그인이 필요합니다");
        if (conversation.startError) throw clone(conversation.startError);
        const model = conversation.models.find((item) => item.id === request.model && item.available);
        if (!model) return fail("invalid_request", "고를 수 없는 모델입니다");
        conversation.thread ??= { id: "fake-thread", external: { namespace: "fake", key: request.window_id }, title: "대화", model: { id: model.id, label: model.label, group: model.group }, profile: conversation.profiles?.find((profile) => profile.id === request.profile) ? { id: request.profile!, label: conversation.profiles.find((profile) => profile.id === request.profile)!.label } : undefined, created_at: new Date().toISOString(), archived: false };
        watchConversation();
        return { op: "conversation.create", thread: clone(conversation.thread) };
      }
      case "conversation.attach": {
        if (!conversation) return fail("unavailable", "대화를 사용할 수 없습니다");
        if (conversation.delayMs) await delay(conversation.delayMs);
        if (!conversationLoggedIn) return fail("login_required", "로그인이 필요합니다");
        if (conversation.startError) throw clone(conversation.startError);
        const candidate = [conversation.own ?? null, ...(conversation.adoptable ?? [])].find((item) => item?.id === request.thread_id);
        if (!candidate) return fail("not_found", "고른 대화를 찾을 수 없습니다");
        const fallback = conversation.models.find((item) => item.available);
        if (waitForAttach) await waitForAttach();
        conversation.thread = {
          id: candidate.id,
          external: { namespace: "fake-attached", key: candidate.id },
          title: candidate.title,
          model: candidate.model ?? { id: fallback?.id ?? "", label: fallback?.label ?? "", group: fallback?.group },
          profile: candidate.profile,
          created_at: "updated_at" in candidate ? candidate.updated_at : candidate.created_at,
          archived: false,
        };
        conversation.attached = candidate.id !== conversation.own?.id;
        watchConversation();
        return { op: "conversation.attach", thread: clone(conversation.thread) };
      }
      case "conversation.detach": {
        if (!conversation) return fail("unavailable", "대화를 사용할 수 없습니다");
        conversation.thread = null;
        conversation.attached = false;
        return { op: "conversation.detach" };
      }
      case "conversation.switch": {
        if (!conversation?.thread) return fail("not_found", "대화가 없습니다");
        if (conversation.delayMs) await delay(conversation.delayMs);
        if (!conversationLoggedIn) return fail("login_required", "로그인이 필요합니다");
        const model = request.model ? conversation.models.find((item) => item.id === request.model && item.available) : conversation.models.find((item) => item.id === conversation.thread?.model.id);
        if (request.model && !model) return fail("invalid_request", "고를 수 없는 모델입니다");
        const profile = request.profile ? conversation.profiles?.find((item) => item.id === request.profile && item.available) : conversation.profiles?.find((item) => item.id === conversation.thread?.profile?.id);
        if (request.profile && !profile) return fail("invalid_request", "고를 수 없는 프로필입니다");
        conversation.thread = {
          ...conversation.thread,
          ...(model ? { model: { id: model.id, label: model.label, group: model.group } } : {}),
          ...(profile ? { profile: { id: profile.id, label: profile.label } } : {}),
        };
        return { op: "conversation.switch", thread: clone(conversation.thread), notices: [] };
      }
      case "conversation.send": {
        if (!conversation?.thread) return fail("not_found", "대화가 없습니다");
        if (conversation.sendDelayMs) await delay(conversation.sendDelayMs);
        if (conversation.sendError) return fail("server", conversation.sendError);
        if (conversation.delayMs) await delay(conversation.delayMs);
        if (!conversationLoggedIn) return fail("login_required", "로그인이 필요합니다");
        if (waitForSend) await waitForSend();
        const threadId = conversation.thread.id;
        const id = `fake-${conversation.items.length + 1}`;
        request.attachments.forEach((upload, index) => conversationAttachments.set(`${id}:${index}`, upload));
        const item: ConversationItem = { id, kind: "user", text: request.text, at: new Date().toISOString(), attachments: request.attachments.map((upload, index) => ({ id: String(index), name: upload.name, mime: upload.mime })) };
        conversation.items.push(item); conversation.draft = undefined;
        emit({ event: "conversation.update", thread_id: threadId, update: { kind: "item", item } });
        emit({ event: "conversation.update", thread_id: threadId, update: { kind: "activity", busy: true, tool: "문서 읽기" } });
        void (async () => {
          await delay(150);
          emit({ event: "conversation.update", thread_id: threadId, update: { kind: "text", stream_id: "fake-stream", text: "답변" } });
          await delay(150);
          emit({ event: "conversation.update", thread_id: threadId, update: { kind: "text", stream_id: "fake-stream", text: "답변을 준비했습니다." } });
          await delay(150);
          const answer: ConversationItem = { id: `fake-${conversation.items.length + 1}`, kind: "assistant", text: "답변을 준비했습니다.", at: new Date().toISOString(), attachments: [] };
          conversation.items.push(answer);
          emit({ event: "conversation.update", thread_id: threadId, update: { kind: "item", item: answer } });
          emit({ event: "conversation.update", thread_id: threadId, update: { kind: "activity", busy: false, tool: null } });
        })();
        return { op: "conversation.send" };
      }
      case "conversation.attachment": {
        const attachment = conversationAttachments.get(`${request.item_id}:${request.attachment_id}`);
        if (!attachment) return fail("not_found", "첨부를 찾을 수 없습니다");
        if ("url" in attachment) {
          const response = await fetch(attachment.url);
          if (!response.ok) return fail("not_found", "첨부를 찾을 수 없습니다");
          const bytes = new Uint8Array(await response.arrayBuffer());
          const encoded = btoa(Array.from(bytes, (byte) => String.fromCharCode(byte)).join(""));
          return { op: "conversation.attachment", name: attachment.name, mime: attachment.mime, data_base64: encoded };
        }
        return { op: "conversation.attachment", ...attachment };
      }
      case "conversation.attachment_open": return { op: "conversation.attachment_open" };
      case "link.start": {
        const userCode = "123456";
        const expiresAt = new Date(Date.now() + 10 * 60 * 1000).toISOString();
        snapshot = {
          ...snapshot,
          link: { state: "pairing", server_url: request.server_url || "https://kaleidoscope.example", user_code: userCode, expires_at: expiresAt },
        };
        emitState();
        return { op: "link.start", user_code: userCode, expires_at: expiresAt };
      }
      case "link.use_local":
        snapshot = { ...snapshot, link: { state: "connected", mode: "embedded", server_url: "http://127.0.0.1:4219", device_name: "내 PC" } };
        emitState();
        return { op: "link.use_local" };
      case "link.sync_local_to_remote": return { op: "link.sync_local_to_remote", result: { imported: 3, skipped: [] } };
      case "link.cancel": {
        if (snapshot.link.state === "pairing") {
          snapshot = { ...snapshot, link: { state: "unlinked" } };
          emitState();
        }
        return { op: "link.cancel" };
      }
      case "link.unlink":
        snapshot = { ...snapshot, link: { state: "unlinked" } };
        emitState();
        return { op: "link.unlink" };
      case "update.restart":
        if (seed.updateRestartError) return fail("io", seed.updateRestartError);
        return { op: "update.restart" };
      case "theme.set":
        snapshot = { ...snapshot, theme: request.theme };
        emitState();
        return { op: "theme.set" };
      case "workspace.activate": {
        const workspace = snapshot.shared.workspaces.find((item) => item.id === request.workspace_id);
        if (!workspace) return fail("not_found", "작업을 찾을 수 없습니다");
        snapshot = { ...snapshot, device: { ...snapshot.device, active_workspace_id: workspace.id } };
        emitState();
        return { op: "workspace.activate" };
      }
      case "desktop.activate": {
        const desktop = snapshot.shared.desktops.find((item) => item.id === request.desktop_id);
        if (!desktop) return fail("not_found", "데스크톱을 찾을 수 없습니다");
        snapshot = {
          ...snapshot,
          device: {
            ...snapshot.device,
            active_workspace_id: desktop.workspace_id,
            active_desktop_ids: { ...snapshot.device.active_desktop_ids, [desktop.workspace_id]: desktop.id },
          },
        };
        emitState();
        return { op: "desktop.activate" };
      }
      case "desktop.wallpaper.upload": {
        if (seed.wallpaperUploadDelayMs) await delay(seed.wallpaperUploadDelayMs);
        if (snapshot.link.state !== "connected") return fail("server", "서버에 연결되어 있지 않습니다", [], "DESK_WALLPAPER_SERVER_REQUIRED");
        if (seed.wallpaperUploadError) return fail("server", seed.wallpaperUploadError);
        if (!snapshot.shared.desktops.some((item) => item.id === request.desktop_id)) return fail("not_found", "데스크톱을 찾을 수 없습니다");
        const asset = `wallpaper-${wallpaperNumber++}`;
        wallpaperAssets.set(asset, {
          data_base64: request.data_base64,
          mime: request.format === "jpeg" ? "image/jpeg" : request.format === "webp" ? "image/webp" : "image/png",
        });
        const wallpaper: DesktopWallpaper = {
          id: request.desktop_id,
          desktop_id: request.desktop_id,
          asset: { id: asset, version: 1 },
          updated_at: new Date().toISOString(),
        };
        snapshot = {
          ...snapshot,
          shared: {
            ...snapshot.shared,
            desktop_wallpapers: [
              ...(snapshot.shared.desktop_wallpapers ?? []).filter((item) => item.desktop_id !== request.desktop_id),
              wallpaper,
            ],
          },
        };
        emitState();
        return { op: "desktop.wallpaper.upload", wallpaper };
      }
      case "desktop.wallpaper.media": {
        const wait = seed.wallpaperMediaDelayMs?.[request.desktop_id];
        if (wait) await delay(wait);
        // 실제 코어는 링크가 Connected가 아니면 MEDIA_LOAD_SERVER_NOT_CONNECTED를 내고, 배경 읽기는 이를 DESK_WALLPAPER_MEDIA_READ_FAILED로 감싼다.
        if (snapshot.link.state === "offline" || snapshot.link.state === "pairing") {
          return fail("server", "저장된 배경 그림을 읽지 못했습니다. 기본 배경으로 보여 줍니다. 서버 연결을 확인하세요.",
            ["kaleidoscope 서버에 연결되어 있지 않아 미디어를 불러올 수 없습니다. 서버를 연결한 뒤 다시 시도하세요."], "DESK_WALLPAPER_MEDIA_READ_FAILED");
        }
        if (seed.wallpaperMediaError) return fail("server", seed.wallpaperMediaError, [], "DESK_WALLPAPER_MEDIA_READ_FAILED");
        const wallpaper = snapshot.shared.desktop_wallpapers?.find((item) => item.desktop_id === request.desktop_id);
        const media = wallpaper ? wallpaperAssets.get(wallpaper.asset.id) : undefined;
        return {
          op: "desktop.wallpaper.media",
          media: media ? { mime: media.mime, data_base64: media.data_base64, width: null, height: null } : null,
        };
      }
      case "desktop.wallpaper.reset":
        snapshot = {
          ...snapshot,
          shared: {
            ...snapshot.shared,
            desktop_wallpapers: (snapshot.shared.desktop_wallpapers ?? []).filter((item) => item.desktop_id !== request.desktop_id),
          },
        };
        emitState();
        return { op: "desktop.wallpaper.reset" };
      case "window.raise":
        return { op: "window.raise", window: clone(raiseWindow(request.window_id)) };
      case "window.minimize": {
        const window = patchWindow(request.window_id, { minimized: true });
        return { op: "window.minimize", window: clone(window) };
      }
      case "window.maximize": {
        const window = findWindow(request.window_id);
        const topZ = Math.max(0, ...snapshot.shared.windows.filter((item) => item.desktop_id === window.desktop_id).map((item) => item.z));
        const updated = patchWindow(request.window_id, { maximized: true, minimized: false, z: topZ + 1 });
        return { op: "window.maximize", window: clone(updated) };
      }
      case "window.restore": {
        const window = findWindow(request.window_id);
        const topZ = Math.max(0, ...snapshot.shared.windows.filter((item) => item.desktop_id === window.desktop_id).map((item) => item.z));
        const updated = patchWindow(request.window_id, { maximized: false, minimized: false, z: topZ + 1 });
        return { op: "window.restore", window: clone(updated) };
      }
      case "window.set_rect": {
        const window = findWindow(request.window_id);
        const updated: AppWindow = {
          ...window,
          rect: clone(request.rect),
          maximized: false,
          updated_at: new Date().toISOString(),
        };
        snapshot = {
          ...snapshot,
          shared: {
            ...snapshot.shared,
            windows: snapshot.shared.windows.map((item) => item.id === updated.id ? updated : item),
          },
        };
        emitState();
        return { op: "window.set_rect", window: clone(updated) };
      }
      case "window.set_state":
      case "window.patch_state": {
        const window = findWindow(request.window_id);
        const definition = definitionFor(window);
        const declared = definition?.state ?? {};
        const next = request.op === "window.patch_state" ? { ...window.state, ...request.patch } : request.state;
        const unknownKeys = Object.keys(next).filter((key) => !Object.hasOwn(declared, key));
        if (unknownKeys.length > 0) {
          return fail("invalid_request", "선언되지 않은 창 상태 키입니다", unknownKeys);
        }
        const updated: AppWindow = { ...window, state: clone(next), updated_at: new Date().toISOString() };
        snapshot = {
          ...snapshot,
          shared: {
            ...snapshot.shared,
            windows: snapshot.shared.windows.map((item) => item.id === updated.id ? updated : item),
          },
        };
        emitState();
        await data.stateChanged(updated);
        return { op: request.op, window: clone(updated) };
      }
      case "files.open": {
        const { window: explorerWindow, declaration: sourcePermission } = permissionFor(request.window_id, request.permission);
        const sourceDefinition = definitionFor(explorerWindow);
        if (sourceDefinition?.ui.type !== "explorer") return fail("invalid_request", "탐색기 창에서만 파일을 열 수 있습니다");
        const sourceGrant = requireGrant(request.window_id, request.permission);
        if (!validRelativePath(request.path)) return fail("invalid_request", "파일 경로가 올바르지 않습니다");
        if (directoryExists(request.path) && !files.has(request.path)) return fail("invalid_request", "폴더는 앱으로 열 수 없습니다");
        if (!files.has(request.path)) return fail("not_found", "파일을 찾을 수 없습니다");

        const targetDefinition = appCurrentDefinition(request.app_id);
        const opens = targetDefinition?.opens;
        if (!opens) return fail("invalid_request", "파일을 여는 앱이 아닙니다");
        const extensionStart = request.path.slice(request.path.lastIndexOf("/") + 1).lastIndexOf(".");
        const fileName = request.path.slice(request.path.lastIndexOf("/") + 1);
        const extension = extensionStart > 0 ? fileName.slice(extensionStart + 1).toLowerCase() : "";
        if (!opens.extensions.some((candidate) => candidate.toLowerCase() === extension)) {
          return fail("invalid_request", "이 앱은 파일 확장자를 열지 않습니다");
        }
        if (!targetDefinition.permissions.some((item) => item.module === "files" && item.id === opens.permission)) {
          return fail("invalid_request", "앱의 파일 권한을 찾을 수 없습니다");
        }
        const pcOpen = sourcePermission.scope === "pc";
        const parentSeparator = request.path.lastIndexOf("/");
        const openRootPath = pcOpen ? parentSeparator < 0 ? "" : request.path.slice(0, parentSeparator) : sourceGrant.root_path;
        const openRootName = pcOpen ? openRootPath.slice(openRootPath.lastIndexOf("/") + 1) : sourceGrant.root_name;
        const currentFile = pcOpen ? fileName : request.path;
        const candidates = snapshot.shared.windows
          .filter((item) => item.desktop_id === explorerWindow.desktop_id && item.app_id === request.app_id)
          .filter((item) => snapshot.device.grants.some((grant) =>
            grant.window_id === item.id && grant.permission === opens.permission && grant.root_path === openRootPath))
          .sort((left, right) => right.z - left.z);
        const existing = candidates[0];
        let opened: AppWindow;
        if (existing) {
          const state = { ...existing.state, [opens.state]: currentFile, ...clone(opens.set_state ?? {}) };
          const topZ = Math.max(0, ...snapshot.shared.windows
            .filter((item) => item.desktop_id === explorerWindow.desktop_id)
            .map((item) => item.z));
          opened = {
            ...existing,
            state,
            minimized: false,
            z: topZ + 1,
            updated_at: new Date().toISOString(),
          };
          snapshot = {
            ...snapshot,
            shared: {
              ...snapshot.shared,
              windows: snapshot.shared.windows.map((item) => item.id === opened.id ? opened : item),
            },
          };
          if (pcOpen) pcOpenedFileGrants.add(grantKey(existing.id, opens.permission));
        } else {
          const app = snapshot.shared.apps.find((item) => item.id === request.app_id);
          if (!app) return fail("not_found", "앱을 찾을 수 없습니다");
          const id = `fake-window-${windowNumber++}`;
          const topZ = Math.max(0, ...snapshot.shared.windows
            .filter((item) => item.desktop_id === explorerWindow.desktop_id)
            .map((item) => item.z));
          const at = new Date().toISOString();
          opened = {
            id,
            desktop_id: explorerWindow.desktop_id,
            app_id: app.id,
            app_version: app.current_version,
            rect: clone(request.rect ?? { x: 48, y: 48, width: 720, height: 520 }),
            z: topZ + 1,
            state: { ...clone(targetDefinition.state), [opens.state]: currentFile, ...clone(opens.set_state ?? {}) },
            created_at: at,
            updated_at: at,
          };
          const copiedGrant: Grant = {
            window_id: id,
            permission: opens.permission,
            root_path: openRootPath,
            root_name: openRootName,
            granted_at: at,
          };
          snapshot = {
            ...snapshot,
            shared: {
              ...snapshot.shared,
              windows: [...snapshot.shared.windows, opened],
            },
            device: { ...snapshot.device, grants: [...snapshot.device.grants, copiedGrant] },
          };
          if (pcOpen) pcOpenedFileGrants.add(grantKey(id, opens.permission));
        }
        emitState();
        return { op: "files.open", window: clone(opened) };
      }
      case "web.attach": {
        const window = findWindow(request.window_id);
        if (definitionFor(window)?.ui.type !== "web_view") return fail("invalid_request", "웹 화면이 없는 앱입니다");
        if (!isFakeHttpAddress(request.url)) return fail("invalid_request", "웹 주소는 http 또는 https여야 합니다");
        if (seed.webUnavailable) return fail("unavailable", "가짜 쉘에서 웹 화면을 사용할 수 없습니다");
        const current = webViews.get(request.window_id);
        if (current) return { op: "web.attach", page: clone(current.page) };
        const history = [request.url];
        const view: FakeWebView = {
          history,
          historyIndex: 0,
          page: makeWebPage(request.url, 0, history),
          bounds: null,
        };
        webViews.set(request.window_id, view);
        webAttachCounts.set(request.window_id, (webAttachCounts.get(request.window_id) ?? 0) + 1);
        emitWebViews();
        return { op: "web.attach", page: clone(view.page) };
      }
      case "web.navigate": {
        const view = webViews.get(request.window_id);
        if (!view) return fail("not_found", "웹 화면이 연결되지 않았습니다");
        if (!isFakeHttpAddress(request.url)) return fail("invalid_request", "웹 주소는 http 또는 https여야 합니다");
        view.history = [...view.history.slice(0, view.historyIndex + 1), request.url];
        view.historyIndex = view.history.length - 1;
        view.page = makeWebPage(request.url, view.historyIndex, view.history);
        emitWebPage(request.window_id);
        emitWebViews();
        return { op: "web.navigate" };
      }
      case "web.history": {
        const view = webViews.get(request.window_id);
        if (!view) return fail("not_found", "웹 화면이 연결되지 않았습니다");
        if (request.action === "back") {
          if (view.historyIndex === 0) return { op: "web.history" };
          view.historyIndex -= 1;
        } else if (request.action === "forward") {
          if (view.historyIndex >= view.history.length - 1) return { op: "web.history" };
          view.historyIndex += 1;
        }
        view.page = makeWebPage(view.history[view.historyIndex], view.historyIndex, view.history);
        emitWebPage(request.window_id);
        emitWebViews();
        return { op: "web.history" };
      }
      case "web.place": {
        const view = webViews.get(request.window_id);
        if (!view) return fail("not_found", "웹 화면이 연결되지 않았습니다");
        view.bounds = clone(request.bounds);
        webPlaces.push({ window_id: request.window_id, bounds: clone(request.bounds) });
        emitWebViews();
        return { op: "web.place" };
      }
      case "web.capture": {
        if (!webViews.has(request.window_id)) return fail("not_found", "웹 화면이 연결되지 않았습니다");
        return { op: "web.capture", image: "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+/n7sAAAAASUVORK5CYII=" };
      }
      case "web.detach":
        webViews.delete(request.window_id);
        emitWebViews();
        return { op: "web.detach" };
      case "files.pick_folder": {
        permissionFor(request.window_id, request.permission);
        if (!seed.folder) return { op: "files.pick_folder", grant: null };
        const grant: Grant = {
          window_id: request.window_id,
          permission: request.permission,
          root_path: seed.folder.root_path,
          root_name: seed.folder.root_name,
          granted_at: new Date().toISOString(),
        };
        snapshot = {
          ...snapshot,
          device: {
            ...snapshot.device,
            grants: [
              ...snapshot.device.grants.filter((item) => !(item.window_id === grant.window_id && item.permission === grant.permission)),
              grant,
            ],
          },
        };
        emitState();
        return { op: "files.pick_folder", grant: clone(grant) };
      }
      case "files.prepare_default_folder":
      case "files.allow_default_folder": {
        const { window, declaration } = permissionFor(request.window_id, request.permission);
        const grant = snapshot.device.grants.find((item) => item.window_id === request.window_id && item.permission === request.permission);
        if (grant) return { op: request.op, result: { status: "ready", grant: clone(grant) } };
        const folder = declaration.default_folder;
        if (!folder || declaration.scope === "pc") return fail("invalid_request", "기본 폴더가 선언되지 않았습니다");
        if (!seed.folder) return { op: request.op, result: { status: "unavailable" } };
        const granted = snapshot.device.default_folder_access.some((item) => item.app_id === window.app_id && item.permission === request.permission && item.folder === folder && item.access === declaration.access);
        if (!granted && request.op === "files.prepare_default_folder") {
          return { op: request.op, result: { status: "consent_required", folder, access: declaration.access } };
        }
        const now = new Date().toISOString();
        const nextGrant: Grant = { window_id: request.window_id, permission: request.permission, ...seed.folder, granted_at: now };
        snapshot = { ...snapshot, device: { ...snapshot.device,
          grants: [...snapshot.device.grants, nextGrant],
          default_folder_access: granted ? snapshot.device.default_folder_access : [...snapshot.device.default_folder_access, { app_id: window.app_id, permission: request.permission, folder, access: declaration.access, granted_at: now }],
        } };
        emitState();
        return { op: request.op, result: { status: "ready", grant: clone(nextGrant) } };
      }
      case "files.allow_pc": {
        const { window, declaration } = permissionFor(request.window_id, request.permission);
        if (declaration.scope !== "pc") return fail("invalid_request", "내 PC 범위가 아닌 권한입니다");
        const existing = snapshot.device.pc_access.find((item) => item.app_id === window.app_id && item.permission === request.permission);
        if (existing) return { op: "files.allow_pc", access: clone(existing) };
        const access: PcAccess = {
          app_id: window.app_id,
          permission: request.permission,
          granted_at: new Date().toISOString(),
        };
        snapshot = {
          ...snapshot,
          device: { ...snapshot.device, pc_access: [...snapshot.device.pc_access, access] },
        };
        emitState();
        return { op: "files.allow_pc", access: clone(access) };
      }
      case "files.list": {
        const { declaration } = permissionFor(request.window_id, request.permission);
        const grant = requireGrant(request.window_id, request.permission);
        if (!validRelativePath(request.dir, true)) {
          return fail("not_found", "폴더를 찾을 수 없습니다");
        }
        if (declaration.scope === "pc" && request.dir === "") {
          return { op: "files.list", entries: clone(FAKE_PC_ROOTS) };
        }
        const pcOpened = pcOpenedFileGrants.has(grantKey(request.window_id, request.permission));
        const backingDirectory = pcOpened
          ? filePathForGrant(grant, request.dir, true)
          : request.dir;
        const exists = (declaration.scope === "pc" && FAKE_PC_ROOTS.some((entry) => entry.path === request.dir))
          || directoryExists(backingDirectory);
        if (!exists) return fail("not_found", "폴더를 찾을 수 없습니다");
        const prefix = backingDirectory === "" ? "" : `${backingDirectory}/`;
        const relativePrefix = request.dir === "" ? "" : `${request.dir}/`;
        const entries = new Map<string, FileEntry>();
        for (const path of files.keys()) {
          if (!path.startsWith(prefix)) continue;
          const rest = path.slice(prefix.length);
          const [name, ...tail] = rest.split("/");
          if (!name || name.startsWith(".")) continue;
          const relativePath = `${relativePrefix}${name}`;
          if (tail.length > 0) {
            const directoryPath = relativePath;
            entries.set(directoryPath, { name, path: directoryPath, kind: "dir", size: 0, modified: FAKE_MODIFIED });
          } else {
            const size = new TextEncoder().encode(files.get(path)?.text ?? "").length;
            entries.set(relativePath, { name, path: relativePath, kind: "file", size, modified: FAKE_MODIFIED });
          }
        }
        const ordered = [...entries.values()].sort((left, right) => {
          if (left.kind !== right.kind) return left.kind === "dir" ? -1 : 1;
          const leftName = left.name.toLowerCase();
          const rightName = right.name.toLowerCase();
          return leftName.localeCompare(rightName) || left.name.localeCompare(right.name);
        });
        return { op: "files.list", entries: ordered };
      }
      case "files.read": {
        const { declaration } = permissionFor(request.window_id, request.permission);
        if (declaration.scope === "pc") return fail("not_granted", "내 PC 권한으로 파일을 직접 읽을 수 없습니다");
        const grant = requireGrant(request.window_id, request.permission);
        if (!validRelativePath(request.path)) return fail("invalid_request", "파일 경로가 올바르지 않습니다");
        const pcOpened = pcOpenedFileGrants.has(grantKey(request.window_id, request.permission));
        const file = files.get(filePathForGrant(grant, request.path, pcOpened));
        if (!file) return fail("not_found", "파일을 찾을 수 없습니다");
        return { op: "files.read", path: request.path, text: file.text, revision: file.revision };
      }
      case "storage.get": {
        const { declaration, id } = storageEntry(request.window_id, request.entry);
        const item = storage.get(id);
        return { op: "storage.get", result: {
          kind: declaration.kind, content: clone(item ? item.content : declaration.default),
          revision: item?.revision ?? null, exists: item !== undefined,
        } };
      }
      case "storage.write": {
        const { window, declaration, key, id } = storageEntry(request.window_id, request.entry);
        if (seed.storageWriteDelayMs) await delay(seed.storageWriteDelayMs);
        if (storageFailure) { const message = storageFailure; storageFailure = null; return fail("server", message); }
        const current = storage.get(id);
        if ((request.expected_revision ?? null) !== (current?.revision ?? null)) return fail("conflict", "문서가 읽은 뒤에 바뀌었습니다");
        if (declaration.kind === "md" && typeof request.content !== "string") return fail("invalid_request", "마크다운 문서는 글이어야 합니다");
        if (typeof request.content === "string" && declaration.schema?.minLength && request.content.length < declaration.schema.minLength) return fail("invalid_request", "값을 입력해 주세요");
        if (current && JSON.stringify(current.content) === JSON.stringify(request.content)) return { op: "storage.write", revision: current.revision };
        const revision = `fake-revision-${revisionNumber++}`;
        storage.set(id, { content: clone(request.content), revision });
        emitStorage(window.app_id, key, declaration, revision);
        return { op: "storage.write", revision };
      }
      case "storage.reset": {
        const { window, declaration, key, id } = storageEntry(request.window_id, request.entry);
        const current = storage.get(id);
        if ((request.expected_revision ?? null) !== (current?.revision ?? null)) return fail("conflict", "문서가 읽은 뒤에 바뀌었습니다");
        storage.delete(id);
        emitStorage(window.app_id, key, declaration, null);
        return { op: "storage.reset", revision: null };
      }
      case "files.write": {
        const { declaration } = permissionFor(request.window_id, request.permission);
        const grant = requireGrant(request.window_id, request.permission);
        if (declaration.access !== "readwrite") return fail("permission_denied", "읽기 전용 폴더입니다");
        if (!validRelativePath(request.path)) return fail("invalid_request", "파일 경로가 올바르지 않습니다");
        const pcOpened = pcOpenedFileGrants.has(grantKey(request.window_id, request.permission));
        const path = filePathForGrant(grant, request.path, pcOpened);
        const current = files.get(path);
        if (request.expected_revision === undefined && current !== undefined) {
          return fail("conflict", `파일 이름 ${request.path}: 같은 이름의 항목이 있어 만들지 못했습니다. 다른 이름을 입력하세요.`, [], "FILE_CREATE_FILE_NAME_TAKEN");
        }
        if (request.expected_revision !== undefined && !current) {
          return fail("conflict", `파일 ${request.path}: 처음 읽은 뒤 삭제되어 저장하지 못했습니다. 덮어쓰기를 누르면 내 내용으로 다시 만듭니다.`, [], "FILE_SAVE_FILE_DELETED");
        }
        if (request.expected_revision !== undefined && current && current.revision !== request.expected_revision) {
          return fail("conflict", `파일 ${request.path}: 처음 읽은 뒤 내용이 바뀌어 저장하지 못했습니다. 다시 불러오기로 새 내용을 받거나 덮어쓰기로 내 내용을 저장하세요.`, [], "FILE_SAVE_REVISION_CHANGED");
        }
        const revision = `fake-revision-${revisionNumber++}`;
        files.set(path, { text: request.text, revision });
        emit({ event: "files.changed", root: grant.root_path, changes: [{ to: request.path }] });
        for (const listener of fileListeners) listener();
        return { op: "files.write", path: request.path, revision };
      }
      default:
        return fail("invalid_request", "가짜 코어가 지원하지 않는 명령입니다");
    }
  }

  async function call<K extends CoreRequest["op"]>(request: Extract<CoreRequest, { op: K }>): Promise<Extract<CoreReply, { op: K }>> {
    try {
      return await callRequest(request) as Extract<CoreReply, { op: K }>;
    } catch (error) {
      throw toCoreError(error);
    }
  }

  return {
    call,
    subscribe(listener) {
      eventListeners.add(listener);
      return () => eventListeners.delete(listener);
    },
    getFiles() {
      return Object.fromEntries([...files.entries()].map(([path, file]) => [path, file.text]));
    },
    getWebViews() {
      return [...webViews.entries()].map(([windowId, view]) => ({
        windowId,
        page: clone(view.page),
        bounds: clone(view.bounds),
      }));
    },
    subscribeWebViews(listener) {
      webListeners.add(listener);
      return () => webListeners.delete(listener);
    },
    getWebPlaces() {
      return clone(webPlaces);
    },
    getWebAttachCount(windowId) {
      return webAttachCounts.get(windowId) ?? 0;
    },
    subscribeFiles(listener) {
      fileListeners.add(listener);
      return () => fileListeners.delete(listener);
    },
    setLink(status) {
      snapshot = { ...snapshot, link: clone(status) };
      emitState();
    },
    emit,
    failNextStorageWrite(message) { storageFailure = message; },
    getShareCalls() { return clone(shareCalls); },
    getCalls() { return clone(calls); },
  };
}
