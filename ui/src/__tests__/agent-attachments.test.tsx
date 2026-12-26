import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { HistoryAttachmentView } from "../blocks/agent-attachments";
import type { AttachmentPreviewRequest } from "../data/attachments";

const PNG = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";

let cacheSequence = 0;
function cacheKey(label: string): readonly unknown[] {
  cacheSequence += 1;
  return [label, cacheSequence];
}

function previewSource(onPreview: ReturnType<typeof vi.fn>, call: number) {
  const request = onPreview.mock.calls[call][0] as AttachmentPreviewRequest;
  if (request.source.kind !== "later") throw new Error("expected deferred preview source");
  return request.source;
}

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

it("already loaded image attachment is reused when preview opens repeatedly", async () => {
  const load = vi.fn(async () => ({ mime: "image/png", data_base64: PNG }));
  const onPreview = vi.fn();
  render(<HistoryAttachmentView attachment={{ id: "img", name: "그림.png", mime: "image/png" }} cacheKey={cacheKey("image")} load={load} onPreview={onPreview} />);

  const button = await screen.findByRole("button", { name: "그림.png" });
  await waitFor(() => expect(load).toHaveBeenCalledTimes(1));
  fireEvent.click(button);
  await expect(previewSource(onPreview, 0).load()).resolves.toEqual({ kind: "bytes", mime: "image/png", data_base64: PNG });
  expect(load).toHaveBeenCalledTimes(1);

  fireEvent.click(screen.getByRole("button", { name: "그림.png" }));
  await expect(previewSource(onPreview, 1).load()).resolves.toEqual({ kind: "bytes", mime: "image/png", data_base64: PNG });
  expect(load).toHaveBeenCalledTimes(1);
});

it("non-image attachment load result is reused on repeated opens", async () => {
  const load = vi.fn(async () => ({ mime: "text/markdown", data_base64: "IyDtnKjrtoTseqHAjw==" }));
  const onPreview = vi.fn();
  render(<HistoryAttachmentView attachment={{ id: "md", name: "회의록.md", mime: "text/markdown" }} cacheKey={cacheKey("markdown")} load={load} onPreview={onPreview} />);

  fireEvent.click(await screen.findByRole("button", { name: "회의록.md" }));
  await expect(previewSource(onPreview, 0).load()).resolves.toEqual({ kind: "bytes", mime: "text/markdown", data_base64: "IyDtnKjrtoTseqHAjw==" });
  expect(load).toHaveBeenCalledTimes(1);

  fireEvent.click(screen.getByRole("button", { name: "회의록.md" }));
  await expect(previewSource(onPreview, 1).load()).resolves.toEqual({ kind: "bytes", mime: "text/markdown", data_base64: "IyDtnKjrtoTseqHAjw==" });
  expect(load).toHaveBeenCalledTimes(1);
});

it("failed thumbnail load is not kept as a permanent cache entry", async () => {
  const load = vi
    .fn()
    .mockRejectedValueOnce(new Error("첫 로드 실패"))
    .mockResolvedValue({ mime: "image/png", data_base64: PNG });
  const onPreview = vi.fn();
  render(<HistoryAttachmentView attachment={{ id: "retry", name: "다시.png", mime: "image/png" }} cacheKey={cacheKey("retry")} load={load} onPreview={onPreview} />);

  const button = await screen.findByRole("button", { name: "다시.png" });
  await waitFor(() => expect(load).toHaveBeenCalledTimes(1));
  fireEvent.click(button);
  await expect(previewSource(onPreview, 0).load()).resolves.toEqual({ kind: "bytes", mime: "image/png", data_base64: PNG });
  expect(load).toHaveBeenCalledTimes(2);

  fireEvent.click(screen.getByRole("button", { name: "다시.png" }));
  await expect(previewSource(onPreview, 1).load()).resolves.toEqual({ kind: "bytes", mime: "image/png", data_base64: PNG });
  expect(load).toHaveBeenCalledTimes(2);
});
