export const ROW_CELLS = [
  "col-span-full grid grid-cols-subgrid",
  "[&>td]:flex [&>td]:items-center [&>td]:min-w-0",
  "[&>td]:relative [&>td]:border-y [&>td]:border-b-2 [&>td]:border-transparent [&>td]:bg-clip-padding",
  "[&>td]:after:content-[''] [&>td]:after:absolute [&>td]:after:inset-x-0",
  "[&>td]:after:-top-0.5 [&>td]:after:h-px [&>td]:after:bg-surface-2",
  "[&>td]:transition-colors [&>td]:duration-140",
  "[&>td:first-child]:after:left-3 [&>td:last-child]:after:right-3",
  "[&>td:first-child]:rounded-l-xl [&>td:last-child]:rounded-r-xl",
].join(" ");

export const ROW_HOVER = "hover:[&>td]:bg-hover";

type Size = { min: string; max?: string };

export type Track = Size & { phone?: Size | null };

export const PHONE_HIDDEN = "max-md:hidden!";

type Columns = { template: string; minWidth: string };

function columns(sizes: Size[]): Columns {
  return {
    template: sizes.map((t) => (t.max ? `minmax(${t.min}, ${t.max})` : t.min)).join(" "),
    minWidth: `calc(${sizes.map((t) => t.min).join(" + ")})`,
  };
}

export function gridColumns(tracks: Track[]): { desktop: Columns; phone: Columns } {
  return {
    desktop: columns(tracks),
    phone: columns(tracks.flatMap((t) => (t.phone === undefined ? [t] : t.phone === null ? [] : [t.phone]))),
  };
}

export const HEAD_TEXT = "font-mono text-[11px] font-medium tracking-wide text-fg-faint";

export const HEAD_ROW = `col-span-full grid grid-cols-subgrid text-left uppercase ${HEAD_TEXT}`;

export const HEAD_CELL = "flex items-center py-2 font-medium";
