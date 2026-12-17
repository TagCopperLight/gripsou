import { useEffect, useRef, type CSSProperties } from "react";
import type { EChartsOption, EChartsType } from "echarts";
import { echarts } from "../lib/echarts";

type EventHandler = (params: never, chart: EChartsType) => void;

type EChartProps = {
  option: EChartsOption;
  notMerge?: boolean;
  lazyUpdate?: boolean;
  onEvents?: Record<string, EventHandler>;
  opts?: Parameters<typeof echarts.init>[2];
  style?: CSSProperties;
  className?: string;
};

/** Direct ECharts wrapper sized via ResizeObserver. */
export default function EChart({
  option,
  notMerge = false,
  lazyUpdate = false,
  onEvents,
  opts,
  style,
  className,
}: EChartProps) {
  const containerRef = useRef<HTMLDivElement>(null);
  const chartRef = useRef<EChartsType | null>(null);
  const eventsRef = useRef(onEvents);
  useEffect(() => {
    eventsRef.current = onEvents;
  });

  const renderer = opts?.renderer;
  const devicePixelRatio = opts?.devicePixelRatio;
  const width = opts?.width;
  const height = opts?.height;

  useEffect(() => {
    const el = containerRef.current;
    if (!el) return;
    const chart = echarts.init(el, undefined, {
      ...(renderer ? { renderer } : {}),
      ...(devicePixelRatio ? { devicePixelRatio } : {}),
      ...(width ? { width } : {}),
      ...(height ? { height } : {}),
    }) as unknown as EChartsType;
    chartRef.current = chart;

    const ro = new ResizeObserver(() => {
      if (!chart.isDisposed()) chart.resize();
    });
    ro.observe(el);

    return () => {
      ro.disconnect();
      chart.dispose();
      chartRef.current = null;
    };
  }, [renderer, devicePixelRatio, width, height]);

  useEffect(() => {
    const chart = chartRef.current;
    if (!chart || chart.isDisposed()) return;
    chart.setOption(option, { notMerge, lazyUpdate });
  }, [option, notMerge, lazyUpdate]);

  const eventKeys = onEvents ? Object.keys(onEvents).sort().join("\0") : "";
  useEffect(() => {
    const chart = chartRef.current;
    if (!chart || chart.isDisposed() || !eventKeys) return;
    const names = eventKeys.split("\0");
    const bound = names.map((name) => {
      const fn = (params: unknown) => {
        eventsRef.current?.[name]?.(params as never, chart);
      };
      chart.on(name, fn);
      return [name, fn] as const;
    });
    return () => {
      if (chart.isDisposed()) return;
      for (const [name, fn] of bound) {
        chart.off(name, fn);
      }
    };
  }, [eventKeys, renderer, devicePixelRatio, width, height]);

  return <div ref={containerRef} className={className} style={style} />;
}
