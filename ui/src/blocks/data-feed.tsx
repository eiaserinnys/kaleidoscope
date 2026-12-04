import { encodeCommentKey } from "../comments/key";
import { useBlockRootProps } from "../comments/block-root";
import { memo, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { BindingMore, Block, FeedEntry } from "../contract/contract";
import type { JsonValue } from "../contract/serde_json/JsonValue";
import { Badge, validColor } from "../components/badge";
import { DataState } from "../components/data-state";
import { isMedia, MediaThumbnail } from "../components/media-thumbnail";
import { useBinding, useWindowData } from "../data/window-data";
import type { BlockContext } from "./block-context";
import { useItemMenu } from "./item-menu";
import { MarkdownText } from "./markdown-text";
import { Badges, GroupHeading, NoItems, VirtualSurface, asArray, asBadges, groups, keepRovingRow, useRoving, useVirtualRows } from "./data-view-common";
import { IconButton } from "../components/primitives";
import { DataIcon } from "../components/data-icons";
import { useWindowStateValue, useWindowVisible } from "../data/window-state";
import { useLoadMore } from "./load-more";
import { MediaAttachment } from "./media-attachment";
import { openContextMenu, writeMenuClipboard } from "../components/context-menu";
import { toCoreError } from "../core/core-transport";
import { checkAppLink } from "../data/app-link";
import type { AttachmentPreviewRequest } from "../data/attachments";
import { AttachmentPreview } from "./attachment-preview";
import { isRecord } from "../core/value-guards";
import { plainMarkdown, useFeedPreview } from "./data-feed-preview";

function asFeedEntry(value: unknown): FeedEntry | null {
  if (!isRecord(value) || typeof value.key !== "string" || !(typeof value.body === "string" || (Array.isArray(value.body) && value.body.every((part) => typeof part === "string")))) return null;
  const entry = { ...value, key: value.key, body: value.body as FeedEntry["body"] } as FeedEntry;
  const name = typeof value.name === "string" ? value.name : typeof value.author === "string" ? value.author : undefined;
  const meta = typeof value.meta === "string" ? value.meta : typeof value.timestamp === "string" ? value.timestamp : undefined;
  const depth = typeof value.depth === "number" && value.depth >= 0 ? Math.floor(value.depth) : undefined;
  if (name === undefined) delete entry.name; else entry.name = name;
  if (meta === undefined) delete entry.meta; else entry.meta = meta;
  if (depth === undefined) delete entry.depth; else entry.depth = depth;
  if (typeof value.collapsed === "boolean") entry.collapsed = value.collapsed; else delete entry.collapsed;
  if (typeof value.checked === "boolean") entry.checked = value.checked; else delete entry.checked;
  if (typeof value.table === "boolean") entry.table = value.table; else delete entry.table;
  if ("badges" in value) entry.badges = asBadges(value.badges); else delete entry.badges;
  if ("children" in value) entry.children = asArray(value.children).flatMap((child) => { const parsed = asFeedEntry(child); return parsed ? [parsed] : []; });
  else delete entry.children;
  return entry;
}
const valid = (value: unknown): value is FeedEntry => isRecord(value) && typeof value.key === "string" && (typeof value.body === "string" || (Array.isArray(value.body) && value.body.every((part) => typeof part === "string")));
type FlattenedFeedItem = { entry: FeedEntry; depth: number; displayDepth: number; replyCount: number };
function flattenFeedEntries(entries: FeedEntry[]): FlattenedFeedItem[] {
  const flattened: FlattenedFeedItem[] = [];
  const walk = (entry: FeedEntry, parentDepth: number, parentDisplayDepth: number, nested: boolean, parentLine: boolean) => {
    const depth = entry.depth ?? (nested ? parentDepth + 1 : 0);
    const displayDepth = nested && parentLine ? parentDisplayDepth : entry.depth ?? (nested ? parentDisplayDepth + 1 : 0);
    flattened.push({ entry, depth, displayDepth, replyCount: 0 });
    (entry.children ?? []).forEach((child) => walk(child, depth, displayDepth, true, entry.layout === "line"));
  };
  entries.forEach((entry) => walk(entry, 0, 0, false, false));
  const ancestors: number[] = [];
  for (let index = 0; index < flattened.length; index++) {
    while (ancestors.length && flattened[ancestors[ancestors.length - 1]].depth >= flattened[index].depth) {
      const ancestor = ancestors.pop()!;
      flattened[ancestor].replyCount = index - ancestor - 1;
    }
    ancestors.push(index);
  }
  while (ancestors.length) {
    const ancestor = ancestors.pop()!;
    flattened[ancestor].replyCount = flattened.length - ancestor - 1;
  }
  return flattened;
}
function declaredCollapsed(value: unknown, grouped: boolean): Map<string, boolean> {
  const declared = new Map<string, boolean>();
  const walk = (entry: FeedEntry) => {
    if (typeof entry.collapsed === "boolean") declared.set(entry.key, entry.collapsed);
    (entry.children ?? []).forEach(walk);
  };
  groups(value, grouped, valid).forEach((group) => {
    group.items.forEach((item) => {
      const entry = asFeedEntry(item);
      if (entry) walk(entry);
    });
  });
  return declared;
}
type Row = { kind: "heading"; title: string; meta?: string; groupKey: string; collapsed: boolean } | { kind: "entry"; item: FlattenedFeedItem; index: number };
type FeedHandlers = {
  focus: (index: number) => void;
  keyDown: (event: React.KeyboardEvent<HTMLElement>, index: number, entry: FeedEntry, previewOverflow: boolean) => void;
  choose: (entry: FeedEntry) => void;
  activate: (entry: FeedEntry, hasChildren: boolean, previewOverflow: boolean) => void;
  menu: (event: React.MouseEvent<HTMLElement>, entry: FeedEntry) => void;
  toggle: (key: string) => void;
  copy: (target: string, text: string) => React.ReactNode;
};
const FeedRow = memo(function FeedRow({ item, index, count, collapsed, expanded, active, focused, selectable, checkable, copy, columns, format, collapsible, avatar, timeline, handlers }: { item: FlattenedFeedItem; index: number; count: number; collapsed: boolean; expanded: boolean; active: boolean; focused: boolean; selectable: boolean; checkable: boolean; copy: boolean; columns: boolean; format: string | undefined; collapsible: boolean; avatar: boolean; timeline: boolean; feedback: string; handlers: React.RefObject<FeedHandlers> }) {
  const entry = item.entry;
  const { ref: previewRef, overflow: previewOverflow } = useFeedPreview(entry.layout === "line" ? entry.preview_lines : undefined, JSON.stringify(entry.body), expanded);
  const nameColor = validColor(entry.color) ? entry.color : undefined;
  const data = useWindowData();
  const [preview, setPreview] = useState<AttachmentPreviewRequest | null>(null);
  const closePreview = useCallback(() => setPreview(null), []);
  const openLink = () => {
    try {
      void data.store.call({ op: "external.open", window_id: data.windowId, url: checkAppLink(entry.link!) })
        .catch((error: unknown) => data.setNotice(toCoreError(error)));
    } catch (error) { data.setNotice(toCoreError(error)); }
  };
  const meta = typeof entry.meta === "string" && (typeof entry.link === "string"
    ? <a className="ks-view-meta ks-feed-link" href={entry.link}
      onClick={(event) => { event.preventDefault(); event.stopPropagation(); openLink(); }}
      onAuxClick={(event) => { event.preventDefault(); event.stopPropagation(); if (event.button === 1) openLink(); }}
      onContextMenu={(event) => openContextMenu(event, [
        { id: "link-open", label: "링크 열기", onSelect: openLink },
        { id: "link-copy", label: "링크 주소 복사", onSelect: () => { void writeMenuClipboard(entry.link!, "링크 주소 복사"); } },
      ])}>{entry.meta}</a>
    : <span className="ks-view-meta">{entry.meta}</span>);
  const table = entry.table === true;
  const hasCheck = typeof entry.checked === "boolean";
  const checked = entry.checked === true;
  const bodyParts = typeof entry.body === "string" ? [entry.body] : entry.body;
  const hasBody = bodyParts.some((part) => part.trim().length > 0);
  const hasMedia = Boolean(entry.media?.some((media) => isMedia(media.image)));
  const canCollapse = item.replyCount > 0 || (collapsible && (hasBody || hasMedia));
  const folded = collapsed && canCollapse;
  const headerToggle = (checkable || table) && canCollapse;
  const collapseBadge = folded ? item.replyCount > 0 ? `답글 ${item.replyCount}개 접힘` : table ? null : "접힘" : item.replyCount > 0 ? `답글 ${item.replyCount}` : null;
  const collapseLabel = folded ? item.replyCount ? `답글 ${item.replyCount}개 펴기` : "본문 펴기" : item.replyCount ? `답글 ${item.replyCount}개 접기` : "접기";
  const rowSelectable = selectable && entry.selectable !== false;
  const line = entry.layout === "line";
  const lineChildren = line && item.replyCount > 0 && !rowSelectable;
  const lineToggle = line && !rowSelectable && (lineChildren || (entry.preview_lines ? previewOverflow : entry.expandable === true));
  const rowProps = { "data-ks-comment-key": encodeCommentKey(entry.key), "aria-setsize": count, "aria-posinset": index + 1, "aria-current": active ? "true" as const : undefined, "data-depth": item.displayDepth, style: { "--ks-feed-depth": Math.min(item.displayDepth, 6) } as React.CSSProperties, "data-focus-index": index, tabIndex: focused ? 0 : -1, onFocus: () => handlers.current.focus(index), onKeyDown: (event: React.KeyboardEvent<HTMLElement>) => { if (event.target === event.currentTarget) handlers.current.keyDown(event, index, entry, previewOverflow); }, onContextMenu: (event: React.MouseEvent<HTMLElement>) => handlers.current.menu(event, entry) };
  const front = isMedia(entry.image) ? <MediaThumbnail media={entry.image} className="ks-feed-avatar" /> : timeline || line ? <span aria-hidden="true" className="ks-feed-avatar ks-feed-dot" /> : avatar ? <span aria-hidden="true" className="ks-feed-avatar is-placeholder" /> : null;
  if (line) return <article {...rowProps} aria-expanded={lineToggle ? lineChildren ? !collapsed : expanded : undefined} className={`ks-feed-entry ks-feed-line-entry${item.displayDepth > 0 ? " ks-feed-entry-nested" : ""}${active ? " is-selected" : ""}${rowSelectable ? " is-selectable" : ""}${entry.tone === "muted" ? " is-muted" : ""}`} onMouseDown={(event) => { if (lineToggle && event.detail > 1 && !(event.target as Element).closest("a,button,input,textarea,select")) event.preventDefault(); }} onClick={(event) => { if (!(event.target as Element).closest("a,button,input,textarea,select")) handlers.current.activate(entry, lineChildren, previewOverflow); }}>
    <div className="ks-feed-line-container"><div className="ks-feed-line">
      {front}
      {typeof entry.name === "string" && <strong className={`ks-feed-line-name${nameColor ? " has-color" : ""}`} style={nameColor ? { "--ks-feed-name-color": nameColor } as React.CSSProperties : undefined}>{entry.name}</strong>}
      {(entry.badges?.length ?? 0) > 0 && <span className="ks-view-badges">{entry.badges!.map((badge, i) => <span key={i} className={typeof badge === "object" && badge.optional ? "is-optional" : undefined}><Badge value={badge} /></span>)}</span>}
      {meta}
      {!entry.preview_lines && !expanded && <span className={`ks-feed-line-body${lineChildren ? " has-toggle" : ""}`}>{format === "markdown" ? plainMarkdown(bodyParts[0]?.split(/\r?\n/, 1)[0] ?? "") : bodyParts[0]?.split(/\r?\n/, 1)[0]}</span>}
      {(lineChildren || (entry.preview_lines && previewOverflow && !rowSelectable)) && <span className="ks-feed-line-toggle" aria-hidden="true"><DataIcon name={(lineChildren ? collapsed : !expanded) ? "chevron-down" : "chevron-up"} size="inline" /></span>}
      {rowSelectable && <span className="ks-feed-line-chevron" aria-hidden="true"><DataIcon name="chevron-right" /></span>}
    </div>{(entry.preview_lines || expanded) && <div ref={entry.preview_lines ? previewRef : undefined} className={`ks-feed-body${entry.preview_lines ? ` ks-feed-preview-body${expanded ? " is-expanded" : ""}` : ""}`} style={entry.preview_lines ? { "--ks-preview-lines": entry.preview_lines } as React.CSSProperties : undefined}>{bodyParts.map((part, i) => <div key={i}>{format === "markdown" ? <MarkdownText>{part}</MarkdownText> : part}</div>)}</div>}</div>
  </article>;
  return <><article {...rowProps} className={`ks-feed-entry${item.displayDepth > 0 ? " ks-feed-entry-nested" : ""}${table ? " is-table-row" : ""}${folded ? " is-collapsed" : ""}${active ? " is-selected" : ""}${rowSelectable ? " is-selectable" : ""}`} onClick={() => { if (rowSelectable) handlers.current.choose(entry); }}>
    {front}
    <div className="ks-feed-content"><div className={`ks-feed-header${copy || canCollapse ? " is-copy" : ""}${headerToggle ? " is-collapsible" : ""}`} onClick={headerToggle ? () => handlers.current.toggle(entry.key) : undefined}>
      <div className="ks-feed-ident"><div className="ks-feed-name-line">{hasCheck ? <button type="button" role="checkbox" aria-checked={checked} aria-label={checked ? "완료 취소" : "완료"} title={checked ? "완료 취소" : "완료"} className={`ks-tree-check${checked ? " is-checked" : ""}`} onClick={(event) => { event.stopPropagation(); handlers.current.choose(entry); }}>{checked ? "✓" : ""}</button> : checkable ? <span aria-hidden="true" className="ks-tree-check is-placeholder" /> : null}{typeof entry.name === "string" && <strong className={nameColor ? "has-color" : undefined} style={nameColor ? { "--ks-feed-name-color": nameColor } as React.CSSProperties : undefined}>{entry.name}</strong>}<Badges values={entry.badges} />{collapseBadge && <Badges values={[collapseBadge]} />}</div>
        {meta && (copy ? <span className="ks-feed-meta-copy">{!folded && handlers.current.copy(JSON.stringify([entry.key, "meta"]), entry.meta!)}{meta}</span> : meta)}</div>
      {canCollapse && <div className="ks-feed-head-actions"><IconButton className="ks-feed-collapse-btn" aria-label={collapseLabel} title={collapseLabel} onClick={(event) => { event.stopPropagation(); handlers.current.toggle(entry.key); }}><DataIcon name={folded ? "chevron-right" : "chevron-down"} /></IconButton></div>}
    </div>
    {!folded && hasBody && <div className={`ks-feed-body tone-${entry.tone ?? "default"}${columns ? " is-columns" : ""}`}>{bodyParts.map((line, part) => copy ? <div className="ks-feed-copy-cell" key={part}>{format === "markdown" ? <MarkdownText>{line}</MarkdownText> : line}{handlers.current.copy(JSON.stringify([entry.key, "body", part]), line)}</div> : <div key={part}>{format === "markdown" ? <MarkdownText>{line}</MarkdownText> : line}</div>)}</div>}
    {!folded && hasMedia ? <div className="ks-feed-media">{entry.media!.map((media, index) => isMedia(media.image) &&
      <MediaAttachment key={index} media={media} name={media.alt || `그림 ${index + 1}`} onPreview={setPreview} />)}</div> : null}
    </div>
  </article>{preview && <AttachmentPreview request={preview} onClose={closePreview} />}</>;
});
export function FeedBlock({ block, context, pointer }: { block: Extract<Block, { type: "feed" }>; context: BlockContext; pointer: string }) {
  const blockRoot = useBlockRootProps();
  const value = useBinding(`${pointer}/entries`, block.entries);
  if (value.status !== "ready") return <DataState rootProps={blockRoot} value={value} />;
  return <FeedReady block={block} context={context} pointer={pointer} value={value.value} more={value.more} />;
}
function FeedReady({ block, context, pointer, value, more }: { block: Extract<Block, { type: "feed" }>; context: BlockContext; pointer: string; value: unknown; more?: BindingMore }) {
  const blockRoot = useBlockRootProps();
  const data = useWindowData();
  const menu = useItemMenu(block.item_menu, pointer);
  const declared = useMemo(() => declaredCollapsed(value, Boolean(block.grouped)), [value, block.grouped]);
  const appliedDeclared = useRef(declared);
  const [collapsedKeys, setCollapsedKeys] = useState<Set<string>>(() => new Set(Array.from(declared).filter(([, collapsed]) => collapsed).map(([key]) => key)));
  useEffect(() => {
    const changes: Array<[string, boolean]> = [];
    for (const [key, collapsed] of declared) {
      if (appliedDeclared.current.get(key) === collapsed) continue;
      appliedDeclared.current.set(key, collapsed);
      changes.push([key, collapsed]);
    }
    if (!changes.length) return;
    setCollapsedKeys((current) => {
      let next = current;
      for (const [key, collapsed] of changes) {
        if (next.has(key) === collapsed) continue;
        if (next === current) next = new Set(current);
        if (collapsed) next.add(key); else next.delete(key);
      }
      return next;
    });
  }, [declared]);
  const [collapsedGroups, setCollapsedGroups] = useState<Set<string>>(() => new Set());
  const [expandedKeys, setExpandedKeys] = useState<Set<string>>(() => new Set());
  const rows = useMemo(() => {
    const sourceGroups = groups(value, Boolean(block.grouped), valid);
    const next: Row[] = [];
    let index = 0;
    sourceGroups.forEach((group, groupIndex) => {
      const groupKey = `${groupIndex}:${group.title}`;
      if (block.grouped) next.push({ kind: "heading", title: group.title, meta: group.meta, groupKey, collapsed: collapsedGroups.has(groupKey) });
      const entries = group.items.map((entry) => asFeedEntry(entry)!).filter(Boolean);
      if (collapsedGroups.has(groupKey)) return;
      const flattened = flattenFeedEntries(entries);
      const collapsedDepths: number[] = [];
      for (const item of flattened) {
        while (collapsedDepths.length && collapsedDepths[collapsedDepths.length - 1] >= item.depth) collapsedDepths.pop();
        const hidden = collapsedDepths.length > 0;
        if (!hidden) {
          next.push({ kind: "entry", item, index: index++ });
          if (collapsedKeys.has(item.entry.key) && !(item.entry.layout === "line" && block.on_select && item.entry.selectable !== false)) collapsedDepths.push(item.depth);
        }
      }
    });
    return next;
  }, [value, block.grouped, block.on_select, collapsedGroups, collapsedKeys]);
  const items = useMemo(() => rows.flatMap((row) => row.kind === "entry" ? [row.item.entry] : []), [rows]);
  // 첨부만 담은 feed(모든 항목의 본문이 비고 media가 하나 이상이며 머리에 보일 것이 없는)인지 자료로 가른다.
  // 화면에 그려진 줄만 보면 긴 feed를 굴리거나 묶음과 답글을 접고 펼 때 이 표지가 뒤집혀 쌓기 안 여백과 누른 머리가 튄다(카드 #1729 6절).
  // 이름, 시각, 배지, 체크, 표 줄, 답글, 초상이 있는 항목은 목록으로 그려야 머리와 첨부 사이 틈이 남는다.
  // 접기 단추(collapsible)나 묶음 제목(grouped)이 있는 feed도 화면에 보이는 머리가 있으므로 목록으로 본다(화면 검수 4회차).
  // 초상(avatars)처럼 접힌 묶음과 답글까지 자료 전체를 본다.
  const mediaOnly = useMemo(() => {
    if (block.collapsible || block.grouped) return false;
    const all = groups(value, Boolean(block.grouped), valid).flatMap((group) => {
      const entries = group.items.map((entry) => asFeedEntry(entry)!).filter(Boolean);
      return flattenFeedEntries(entries).map((item) => item.entry);
    });
    return all.length > 0
      && all.some((entry) => entry.media?.some((media) => isMedia(media.image)))
      && all.every((entry) => {
        const parts = typeof entry.body === "string" ? [entry.body] : entry.body;
        return !parts.some((part) => part.trim().length > 0);
      })
      && all.every((entry) => entry.name === undefined && entry.meta === undefined
        && (entry.badges?.length ?? 0) === 0 && typeof entry.checked !== "boolean" && entry.table !== true
        && (entry.children?.length ?? 0) === 0 && !isMedia(entry.image));
  }, [value, block.grouped, block.collapsible]);
  const checkable = useMemo(() => items.some((entry) => typeof entry.checked === "boolean"), [items]);
  // 접힌 묶음과 답글까지 모든 항목을 본다. 보이는 줄만 세면 초상이 든 묶음을 접을 때 다른 줄의 빈 초상 칸이 사라져 글이 옮겨진다.
  const avatars = useMemo(() => groups(value, Boolean(block.grouped), valid).some((group) => {
    const entries = group.items.map((entry) => asFeedEntry(entry)!).filter(Boolean);
    return flattenFeedEntries(entries).some((item) => isMedia(item.entry.image));
  }), [value, block.grouped]);
  const entryRows = useMemo(() => rows.flatMap((row, index) => row.kind === "entry" ? [index] : []), [rows]);
  const rowKeys = useMemo(() => rows.map((row) => row.kind === "entry" ? [row.item.entry.key] : []), [rows]);
  const { scroll, virtual } = useVirtualRows(rows.length, 72, undefined, false, undefined, undefined, rowKeys);
  const [copyFeedback, setCopyFeedback] = useState<Record<string, "copied" | "failed">>({});
  const copyTimers = useRef(new Map<string, number>());
  useEffect(() => () => {
    for (const timer of copyTimers.current.values()) window.clearTimeout(timer);
  }, []);
  const copyText = async (target: string, text: string) => {
    let feedback: "copied" | "failed";
    try {
      await navigator.clipboard.writeText(text);
      feedback = "copied";
    } catch {
      feedback = "failed";
    }
    setCopyFeedback((current) => ({ ...current, [target]: feedback }));
    const previous = copyTimers.current.get(target);
    if (previous !== undefined) window.clearTimeout(previous);
    copyTimers.current.set(target, window.setTimeout(() => {
      setCopyFeedback((current) => {
        const next = { ...current };
        delete next[target];
        return next;
      });
      copyTimers.current.delete(target);
    }, 1500));
  };
  const copyButton = (target: string, text: string) => {
    const feedback = copyFeedback[target];
    const title = feedback === "failed" ? "복사하지 못했습니다" : "복사";
    return <span className={`ks-feed-copy-control${feedback ? " is-feedback" : ""}`}>
      <IconButton aria-label="복사" title={title} onClick={(event) => { event.stopPropagation(); void copyText(target, text); }}>
        <DataIcon name={feedback === "copied" ? "check" : feedback === "failed" ? "circle-alert" : "copy"} />
      </IconButton>
    </span>;
  };
  const selectedValue = useWindowStateValue(context, block.selected?.state ?? null);
  const selected = block.selected ? selectedValue : null;
  const rowOf = (index: number) => entryRows[index] ?? 0;
  const roving = useRoving(items, selected, scroll, virtual, rowOf);
  const handlers = useRef<FeedHandlers>(null!);
  if (items.length) keepRovingRow(virtual, rowOf(roving.focus));
  const atEnd = useRef(true); const lastScrollTop = useRef(0);
  const totalSize = virtual.getTotalSize();
  useLayoutEffect(() => {
    if (!block.follow || !atEnd.current || !rows.length) return;
    virtual.scrollToIndex(rows.length - 1, { align: "end" });
    if (scroll.current) {
      scroll.current.scrollTop = scroll.current.scrollHeight;
      virtual.scrollOffset = scroll.current.scrollTop;
      lastScrollTop.current = scroll.current.scrollTop;
    }
  }, [rows.length, totalSize, block.follow, scroll, virtual]);
  useLayoutEffect(() => {
    const element = scroll.current;
    if (!block.follow || !element || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(() => {
      if (!atEnd.current || !rows.length) return;
      virtual.scrollToIndex(rows.length - 1, { align: "end" });
      element.scrollTop = element.scrollHeight;
      virtual.scrollOffset = element.scrollTop;
      lastScrollTop.current = element.scrollTop;
    });
    observer.observe(element);
    return () => observer.disconnect();
  }, [block.follow, rows.length, scroll, virtual]);
  const vrows = virtual.getVirtualItems();
  const footer = useLoadMore(block.follow ? undefined : more, rows.length, vrows.at(-1)?.index ?? -1, data, useWindowVisible(context));
  if (!rows.length && (!more || block.follow)) return <NoItems rootProps={blockRoot} />;
  const choose = (entry: FeedEntry) => { if (entry.selectable !== false && block.on_select && !globalThis.getSelection()?.toString()) void data.act(`${pointer}/on_select`, entry.key, entry as unknown as JsonValue); };
  const toggleEntry = (key: string) => setCollapsedKeys((current) => {
    const next = new Set(current);
    if (next.has(key)) next.delete(key); else next.add(key);
    return next;
  });
  const toggleGroup = (key: string) => setCollapsedGroups((current) => {
    const next = new Set(current);
    if (next.has(key)) next.delete(key); else next.add(key);
    return next;
  });
  const activate = (entry: FeedEntry, hasChildren: boolean, previewOverflow: boolean) => {
    if (globalThis.getSelection()?.toString()) return;
    if (entry.layout === "line" && block.on_select && entry.selectable !== false) { choose(entry); return; }
    if (entry.layout === "line" && hasChildren) toggleEntry(entry.key);
    if (entry.layout === "line" && (entry.preview_lines ? previewOverflow : entry.expandable)) setExpandedKeys((current) => {
      const next = new Set(current);
      if (next.has(entry.key)) next.delete(entry.key); else next.add(entry.key);
      return next;
    });
    if (!checkable || entry.layout === "line") choose(entry);
  };
  handlers.current = {
    focus: roving.setFocus,
    keyDown: (event, index, entry, previewOverflow) => {
      const row = rows[rowOf(index)];
      const selectable = Boolean(block.on_select) && entry.selectable !== false;
      const hasChildren = row?.kind === "entry" && row.item.replyCount > 0 && !selectable;
      if (event.key === " " && entry.layout === "line" && !selectable && (hasChildren || (entry.preview_lines ? previewOverflow : entry.expandable))) { event.preventDefault(); activate(entry, hasChildren, previewOverflow); return; }
      roving.keyDown(event, index, () => activate(entry, hasChildren, previewOverflow));
    },
    choose,
    activate,
    menu: (event, entry) => { if (!event.defaultPrevented) menu.open(event, event.currentTarget, entry as unknown as JsonValue, entry.key, "본문 복사", typeof entry.body === "string" ? entry.body : entry.body.join("\n\n")); },
    toggle: toggleEntry,
    copy: copyButton,
  };
  const first = virtual.getVirtualItemForOffset(virtual.scrollOffset ?? 0)?.index ?? 0;
  const heading = block.grouped ? rows.slice(0, first + 1).reverse().find((r) => r.kind === "heading") : undefined;
  let lastRoot = -1;
  rows.forEach((row, index) => { if (row.kind === "entry" && row.item.displayDepth === 0) lastRoot = index; });
  return <><div {...blockRoot} className={`ks-data-view ks-feed${mediaOnly ? " is-media-only" : ""}${block.timeline ? " has-timeline" : ""}`} ref={scroll} role="feed" onScroll={(e) => { const el = e.currentTarget; const line = parseFloat(getComputedStyle(el).lineHeight) || 21; const distance = el.scrollHeight - el.scrollTop - el.clientHeight; atEnd.current = distance <= line || (atEnd.current && el.scrollTop >= lastScrollTop.current); lastScrollTop.current = el.scrollTop; }}>
    {heading?.kind === "heading" && first > 0 && <div className="ks-view-sticky"><GroupHeading title={heading.title} meta={heading.meta} /></div>}
    <VirtualSurface virtual={virtual}>{vrows.map((v) => {
      const row = rows[v.index];
      return <div data-index={v.index} data-last={v.index === rows.length - 1 ? "true" : undefined} data-timeline={block.timeline && v.index <= lastRoot ? v.index === lastRoot ? "last" : "track" : undefined} key={v.key} ref={virtual.measureElement} style={{ position: "absolute", top: 0, left: 0, width: "100%", transform: `translateY(${v.start}px)` }}>
        {row.kind === "heading" ? block.collapsible ? <div className="ks-feed-group-head" role="button" tabIndex={0} aria-expanded={!row.collapsed} onClick={() => toggleGroup(row.groupKey)} onKeyDown={(event) => {
          if (event.key === "Enter" || event.key === " ") { event.preventDefault(); toggleGroup(row.groupKey); }
        }}>
          <GroupHeading title={row.title} meta={row.meta} />
          <span className="ks-feed-group-chevron" aria-hidden="true"><DataIcon name={row.collapsed ? "chevron-right" : "chevron-down"} /></span>
        </div> : <GroupHeading title={row.title} meta={row.meta} /> : (() => {
          const entry = row.item.entry;
          const feedback = JSON.stringify([copyFeedback[JSON.stringify([entry.key, "meta"])], ...(typeof entry.body === "string" ? [entry.body] : entry.body).map((_, index) => copyFeedback[JSON.stringify([entry.key, "body", index])])]);
          return <FeedRow item={row.item} index={row.index} count={entryRows.length} collapsed={collapsedKeys.has(entry.key)} expanded={expandedKeys.has(entry.key)} active={entry.key === selected} focused={roving.focus === row.index} selectable={Boolean(block.on_select) && (!checkable || entry.layout === "line")} checkable={checkable} copy={Boolean(block.copy)} columns={Boolean(block.columns)} format={block.format} collapsible={Boolean(block.collapsible)} avatar={avatars} timeline={Boolean(block.timeline)} feedback={feedback} handlers={handlers} />;
        })()}
      </div>;
    })}</VirtualSurface>
    {footer}
  </div>{menu.dialog}</>;
}
