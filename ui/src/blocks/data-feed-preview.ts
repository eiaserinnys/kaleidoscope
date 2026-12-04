import { parser } from "@lezer/markdown";
import { useLayoutEffect, useRef, useState } from "react";

export function plainMarkdown(text: string): string {
  const hidden: Array<[number, number]> = [];
  parser.parse(text).iterate({ enter(node) {
    if (["HeaderMark", "EmphasisMark", "LinkMark", "URL", "CodeMark", "ListMark", "QuoteMark"].includes(node.name)) hidden.push([node.from, node.to]);
  } });
  let result = "";
  let offset = 0;
  for (const [from, to] of hidden) { result += text.slice(offset, from); offset = to; }
  return (result + text.slice(offset)).trim();
}

export function useFeedPreview(lines: number | undefined, body: string, expanded: boolean) {
  const ref = useRef<HTMLDivElement>(null);
  const [overflow, setOverflow] = useState(false);
  useLayoutEffect(() => {
    const element = ref.current;
    if (!element || !lines) { setOverflow(false); return; }
    const measure = () => {
      const previous = element.style.maxHeight;
      element.style.maxHeight = `calc(${lines} * 1lh)`;
      const next = element.scrollHeight > element.clientHeight + 1;
      element.style.maxHeight = previous;
      setOverflow(next);
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => observer.disconnect();
  }, [lines, body, expanded]);
  return { ref, overflow };
}
