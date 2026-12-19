import {
  useEffect, useLayoutEffect, useRef, useState,
  type CSSProperties, type HTMLAttributes, type ReactNode, type RefObject,
} from "react";
import { createPortal } from "react-dom";

import { isTopPanel, popPanel, pushPanel } from "./panelStack";

type FloatingPanelProps = Omit<HTMLAttributes<HTMLDivElement>, "style" | "className"> & {
  anchor: HTMLElement | null;
  onClose: () => void;
  align?: "start" | "end" | "match";
  initialFocus?: RefObject<HTMLElement | null>;
  className: string;
  style?: CSSProperties;
  children: ReactNode;
};

const GAP = 6;
const MARGIN = 8;

export function FloatingPanel({
  anchor, onClose, align = "start", initialFocus, className, style, children, ...rest
}: FloatingPanelProps) {
  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState<{ top: number; left: number; width?: number } | null>(null);
  const host = anchor?.closest<HTMLElement>("[aria-modal=true]") ?? document.body;

  useLayoutEffect(() => {
    const place = () => {
      const node = ref.current;
      if (!node) return;
      const panel = node.getBoundingClientRect();
      const vw = window.innerWidth;
      const vh = window.innerHeight;
      const rect = anchor?.getBoundingClientRect();

      if (!rect) {
        setPos({ top: MARGIN * 6, left: Math.max(MARGIN, (vw - panel.width) / 2) });
        return;
      }

      const width = align === "match" ? rect.width : panel.width;
      const below = rect.bottom + GAP;
      const fitsBelow = below + panel.height <= vh - MARGIN;
      const top = fitsBelow || rect.top < vh - rect.bottom
        ? Math.min(below, Math.max(MARGIN, vh - MARGIN - panel.height))
        : Math.max(MARGIN, rect.top - GAP - panel.height);
      const wanted = align === "end" ? rect.right - width : rect.left;

      setPos({
        top,
        left: Math.min(Math.max(MARGIN, wanted), Math.max(MARGIN, vw - MARGIN - width)),
        width: align === "match" ? width : undefined,
      });
    };

    place();
    window.addEventListener("scroll", place, true);
    window.addEventListener("resize", place);
    return () => {
      window.removeEventListener("scroll", place, true);
      window.removeEventListener("resize", place);
    };
  }, [anchor, align]);

  const placed = pos !== null;
  useEffect(() => {
    if (placed) initialFocus?.current?.focus();
  }, [placed, initialFocus]);

  const onCloseRef = useRef(onClose);
  const anchorRef = useRef(anchor);
  useLayoutEffect(() => {
    onCloseRef.current = onClose;
    anchorRef.current = anchor;
  }, [onClose, anchor]);

  useEffect(() => {
    const id = pushPanel();
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || !isTopPanel(id)) return;
      e.stopPropagation();
      e.stopImmediatePropagation();
      onCloseRef.current();
    };
    const onPointerDown = (e: PointerEvent) => {
      const target = e.target as Node;
      if (ref.current?.contains(target) || anchorRef.current?.contains(target)) return;
      onCloseRef.current();
    };
    window.addEventListener("keydown", onKey, true);
    document.addEventListener("pointerdown", onPointerDown);
    return () => {
      popPanel(id);
      window.removeEventListener("keydown", onKey, true);
      document.removeEventListener("pointerdown", onPointerDown);
    };
  }, []);

  useLayoutEffect(() => {
    const node = ref.current;
    return () => {
      if (node?.contains(document.activeElement)) anchorRef.current?.focus?.();
    };
  }, []);

  return createPortal(
    <div
      ref={ref}
      {...rest}
      style={{
        ...style,
        top: pos?.top ?? 0,
        left: pos?.left ?? 0,
        width: pos?.width ?? style?.width,
        visibility: pos ? "visible" : "hidden",
      }}
      className={`fixed z-60 ${className}`}
    >
      {children}
    </div>,
    host,
  );
}
