import { windowReturn } from "./assetSeries";
import { RED } from "./theme";

export type ChartUnit = "value" | "reporting" | "percent";

export type ChartSeries = {
  name: string;
  data: [number, number | null][];
  color: string;
  dashed?: boolean;
  area?: boolean;
};

export function numberOrNull(v: string | null): number | null {
  return v === null ? null : Number(v);
}

export function plotSeries(series: ChartSeries[], unit: ChartUnit, percentLabel?: string): ChartSeries[] {
  if (unit !== "percent") return series;
  const baseline = series.find((s) => s.dashed);
  if (baseline) {
    return series
      .filter((s) => !s.dashed)
      .map((s) => ({ ...s, name: percentLabel ?? s.name, data: windowReturn(s.data, baseline.data) }));
  }
  return series.map((s) => {
    const base = firstValue(s) ?? 0;
    return {
      ...s,
      name: percentLabel ?? s.name,
      data: s.data.map(([t, v]) => [t, v === null ? null : base ? (v - base) / base : 0] as [number, number | null]),
    };
  });
}

function firstValue(s: ChartSeries): number | null {
  return s.data.find(([, v]) => v !== null)?.[1] ?? null;
}

function lastValue(s: ChartSeries): number | null {
  return s.data.findLast(([, v]) => v !== null)?.[1] ?? null;
}

export function lineColor(s: ChartSeries): string {
  const last = lastValue(s) ?? 0;
  return s.area && (last < 0 || last < (firstValue(s) ?? 0)) ? RED : s.color;
}

export function legendItems(plotted: ChartSeries[]): { label: string; color: string; dashed?: boolean }[] {
  return [...plotted].reverse().map((s) => ({ label: s.name, color: lineColor(s), dashed: s.dashed }));
}
