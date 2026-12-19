import { useCallback } from "react";
import { useNavigate } from "@tanstack/react-router";
import type { UseQueryResult } from "@tanstack/react-query";

import { CardError } from "../../../ui/CardError";
import { PeriodLine } from "./PeriodLine";
import { FiguresSurface } from "./FiguresSurface";
import { SankeySurface } from "./SankeySurface";
import { BreakdownSurface } from "./BreakdownSurface";
import { TrendSurface } from "./TrendSurface";
import { EmptyPeriodSurface } from "./EmptyPeriodSurface";
import { AiBanner, AiRunningPill } from "./AiBanner";
import { useBudget } from "../budgetContext";
import {
  useBudgetSummary, useBudgetTrend, useLatestDataMonth,
} from "../../../api/overview";
import { anchorMonth, currentMonth, periodBounds, type Period } from "../../../lib/period";
import { addMonths } from "../../../lib/month";
import { hasFlow } from "../../../lib/sankeyGraph";
import type { BudgetSummary, Slice } from "../../../api/wire";
import { usePrivacy } from "../../../auth/usePrivacy";
import { staleClass } from "../../../ui/stale";

export function BudgetOverview() {
  const { period: picked } = useBudget();
  const latest = useLatestDataMonth();

  const lastMonth: string | null = latest.isSuccess ? latest.data : currentMonth();
  const period: Period | undefined =
    picked ?? (latest.isPending ? undefined : { mode: "month", month: lastMonth ?? currentMonth() });

  const summary = useBudgetSummary(period);
  return <OverviewPage period={period} lastMonth={lastMonth} summary={summary} />;
}

function OverviewPage({ period, lastMonth, summary }: {
  period: Period | undefined;
  lastMonth: string | null;
  summary: UseQueryResult<BudgetSummary>;
}) {
  const navigate = useNavigate();
  const { setPeriod, patchFilters } = useBudget();
  const privacy = usePrivacy();

  const data = summary.data;
  const stale = summary.isPlaceholderData;
  const empty = data !== undefined && data.txnCount === 0;

  const month = period?.mode === "month" ? period.month : null;
  const canStepBack = month !== null;
  const canStepForward = month !== null && lastMonth !== null && month < lastMonth;
  const step = (delta: number) => {
    if (month !== null) setPeriod({ mode: "month", month: addMonths(month, delta) });
  };
  const selectMonth = useCallback(
    (m: string) => setPeriod({ mode: "month", month: m }),
    [setPeriod],
  );

  const openTransactions = (slice?: Slice) => {
    if (period === undefined) return;
    const { from, to } = periodBounds(period);
    const base = {
      categoryIds: [] as string[],
      uncategorized: false,
      bucket: "all" as const,
      needsReview: false,
      transfers: false,
      timeFrame: "custom" as const,
      from,
      to,
      period,
    };
    if (slice?.kind === "category") {
      patchFilters({ ...base, categoryIds: [slice.category.id] });
    } else if (slice?.kind === "uncategorised") {
      patchFilters({ ...base, uncategorized: true, bucket: "out" });
    } else {
      patchFilters(base);
    }
    void navigate({ to: "/budget/transactions" });
  };

  return (
    <div className="flex flex-col gap-5">
      <PeriodLine
        period={period}
        privacy={privacy}
        canStepBack={canStepBack}
        canStepForward={canStepForward}
        onStep={step}
        end={<AiRunningPill />}
      />

      <AiBanner />

      {summary.isError && data === undefined ? (
        <CardError onRetry={() => void summary.refetch()} className="h-40" />
      ) : (
        <>
          <div className="flex flex-col gap-5">
            <FiguresSurface summary={data} masked={privacy.masked} stale={stale} />
            {data === undefined ? (
              <>
                <SankeySurface />
                <BreakdownSurface />
              </>
            ) : empty ? (
              <div className={staleClass(stale)}>
                <EmptyPeriodSurface />
              </div>
            ) : (
              <>
                {hasFlow(data.sankey) && (
                  <SankeySurface sankey={data.sankey} onSeeTransactions={() => openTransactions()} masked={privacy.masked} stale={stale} />
                )}
                {data.breakdown.length > 0 && (
                  <BreakdownSurface
                    rows={data.breakdown}
                    expensesTotal={data.figures.expenses.amount}
                    onOpen={openTransactions}
                    masked={privacy.masked}
                    stale={stale}
                  />
                )}
              </>
            )}
          </div>
          {!empty && (
            <TrendSection anchor={period && anchorMonth(period)} onSelectMonth={selectMonth} masked={privacy.masked} />
          )}
        </>
      )}
    </div>
  );
}

function TrendSection({
  anchor, onSelectMonth, masked,
}: {
  anchor: string | undefined;
  onSelectMonth: (month: string) => void;
  masked: boolean;
}) {
  const trend = useBudgetTrend(anchor);
  if (trend.isError && trend.data === undefined) {
    return <CardError onRetry={() => void trend.refetch()} className="h-60" />;
  }
  return trend.data === undefined ? (
    <TrendSurface />
  ) : (
    <TrendSurface trend={trend.data} onSelectMonth={onSelectMonth} masked={masked} stale={trend.isPlaceholderData} />
  );
}
