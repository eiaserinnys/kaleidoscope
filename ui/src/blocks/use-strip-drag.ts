import { useRef, useState } from "react";
import type { DragEvent, MouseEvent, PointerEvent } from "react";

export function useStripDrag(enabled: boolean) {
  const [dragging, setDragging] = useState(false);
  const gesture = useRef<{ pointerId: number; x: number; scrollLeft: number; dragging: boolean } | null>(null);
  const suppressClick = useRef(false);

  return {
    dragging,
    handlers: {
      onPointerDown(event: PointerEvent<HTMLDivElement>) {
        if (event.pointerType !== "mouse" || event.button !== 0) return;
        suppressClick.current = false;
        if (enabled) gesture.current = { pointerId: event.pointerId, x: event.clientX, scrollLeft: event.currentTarget.scrollLeft, dragging: false };
      },
      onPointerMove(event: PointerEvent<HTMLDivElement>) {
        const current = gesture.current;
        if (!current || current.pointerId !== event.pointerId) return;
        const distance = event.clientX - current.x;
        if (!current.dragging && Math.abs(distance) > 6) {
          current.dragging = true;
          suppressClick.current = true;
          event.currentTarget.setPointerCapture(event.pointerId);
          setDragging(true);
        }
        if (current.dragging) {
          event.preventDefault();
          event.currentTarget.scrollLeft = current.scrollLeft - distance;
        }
      },
      onPointerUp(event: PointerEvent<HTMLDivElement>) {
        if (gesture.current?.pointerId !== event.pointerId) return;
        gesture.current = null;
        setDragging(false);
      },
      onPointerCancel() {
        gesture.current = null;
        suppressClick.current = false;
        setDragging(false);
      },
      onLostPointerCapture() {
        gesture.current = null;
        setDragging(false);
      },
      onClickCapture(event: MouseEvent<HTMLDivElement>) {
        if (!suppressClick.current || event.detail === 0) return;
        suppressClick.current = false;
        event.preventDefault();
        event.stopPropagation();
      },
      onDragStart(event: DragEvent<HTMLDivElement>) {
        event.preventDefault();
      },
    },
  };
}
