const WIDTHS = [46, 34, 52, 40];

export function boneWidths(rows: number): number[] {
  return WIDTHS.slice(0, rows);
}
