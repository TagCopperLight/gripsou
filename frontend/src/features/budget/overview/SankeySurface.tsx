import { useMemo } from "react";
import ReactECharts from "../../../ui/EChart";
import type { EChartsOption } from "echarts";
import { useTranslation } from "react-i18next";
import { ChevronRight } from "lucide-react";
import { ChartBone } from "../../../ui/Skeleton";

import { Surface } from "../../../ui/Surface";
import { formatMaskedMoney } from "../../../lib/money";
import { sliceLabel } from "../../../lib/slice";
import { sankeyGraph, HUB } from "../../../lib/sankeyGraph";
import { FONT_MONO } from "../../../lib/theme";
import { CHART_BASE, chartTooltip, tooltipRow } from "../../../lib/chartTheme";
import type { Sankey } from "../../../api/wire";
import { LoadingFrame } from "../../../ui/LoadingFrame";
import { staleClass } from "../../../ui/stale";

const HEIGHT = 380;

type SankeySurfaceProps =
  | {
    sankey: Sankey;
    onSeeTransactions: () => void;
    masked?: boolean;
    stale?: boolean;
  }
  | { sankey?: undefined; onSeeTransactions?: undefined; masked?: undefined; stale?: undefined };

export function SankeySurface({ sankey, onSeeTransactions, masked = false, stale = false }: SankeySurfaceProps) {
  const { t } = useTranslation();
  return (
    <Surface className="w-full">
      <LoadingFrame loading={sankey === undefined} className="flex flex-col p-5 max-md:p-4">
        <div className="flex items-center justify-between gap-4">
          <h2 className="text-fg font-semibold text-sm">{t("budget.overview.sankey.title")}</h2>
          <button
            type="button"
            data-testid="sankey-see-transactions"
            onClick={onSeeTransactions}
            className="flex cursor-pointer items-center gap-0.5 text-sm text-fg-dim transition-colors duration-140 enabled:hover:text-fg"
          >
            {t("budget.overview.sankey.seeTransactions")}
            <ChevronRight className="size-4" />
          </button>
        </div>
        <div className={`mt-2 overflow-x-auto ${staleClass(stale)}`}>
          <div className="md:min-w-[560px]">
            {sankey === undefined ? <ChartBone style={{ height: HEIGHT }} /> : <SankeyChart sankey={sankey} masked={masked} />}
          </div>
        </div>
      </LoadingFrame>
    </Surface>
  );
}

function SankeyChart({ sankey, masked }: { sankey: Sankey; masked: boolean }) {
  const { t } = useTranslation();

  const option = useMemo<EChartsOption>(() => {
    const graph = sankeyGraph(sankey, {
      slice: (s) => sliceLabel(t, s),
      notSpent: t("budget.overview.sankey.notSpent"),
      drawnFromSavings: t("budget.overview.sankey.drawnFromSavings"),
    });
    const byName = new Map(graph.nodes.map((n) => [n.name, n]));

    return {
      ...CHART_BASE,
      tooltip: chartTooltip("item", (p) => {
        const params = p as unknown as {
          dataType: string;
          name: string;
          data: { source?: string; target?: string };
        };
        const name =
          params.dataType === "edge"
            ? params.data.target === HUB
              ? params.data.source!
              : params.data.target!
            : params.name;
        const node = byName.get(name);
        if (!node) return "";
        return tooltipRow(
          node.name === HUB ? "transparent" : node.color,
          node.name === HUB ? t("common.total") : node.label,
          formatMaskedMoney(node.amount, masked),
          false,
          0,
        );
      }),
      series: [
        {
          type: "sankey",
          left: 8,
          right: 8,
          top: 8,
          bottom: 8,
          nodeGap: 10,
          nodeWidth: 12,
          emphasis: { focus: "adjacency" },
          layoutIterations: 0,
          data: graph.nodes.map((n) => ({
            name: n.name,
            itemStyle: { color: n.color, borderWidth: 0 },
            label: {
              position: n.name.startsWith("out:") ? "left" : "right",
              show: n.name !== HUB,
              color: n.color,
              fontFamily: FONT_MONO,
              fontSize: 11,
              formatter: () => n.label,
            },
          })),
          links: graph.links.map((l) => ({
            source: l.source,
            target: l.target,
            value: l.value,
            lineStyle: {
              color: byName.get(l.target === HUB ? l.source : l.target)?.color,
              opacity: 0.25,
            },
          })),
        },
      ],
    };
  }, [sankey, t, masked]);

  return <ReactECharts option={option} notMerge style={{ height: HEIGHT, width: "100%" }} />;
}
