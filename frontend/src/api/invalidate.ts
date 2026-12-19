import type { QueryClient } from "@tanstack/react-query";
import { keys } from "./keys";
import type { ProviderGroup } from "./wire";
import { anySyncing } from "../lib/connectionState";
import type { PrefsPatch } from "../lib/prefsPatch";

function invalidateAll(qc: QueryClient, groups: readonly (readonly unknown[])[]) {
  return Promise.all(groups.map(async (queryKey) => {
    await qc.cancelQueries({ queryKey });
    await qc.invalidateQueries({ queryKey });
  }));
}

function invalidateQuietly(
  qc: QueryClient,
  groups: readonly (readonly unknown[])[],
  refetchType: "active" | "none" = "active",
) {
  for (const queryKey of groups)
    qc.invalidateQueries({ queryKey, refetchType }, { cancelRefetch: false });
}

export function afterSyncFinished(qc: QueryClient) {
  return invalidateAll(qc, [
    keys.netWorth(),
    keys.accounts(),
    keys.accountSeries(),
    keys.holdings(),
    keys.holdingPrices(),
    keys.holdingLots(),
    keys.investmentReturns(),
    keys.transactions(),
    keys.transactionCounts(),
    keys.budgetLatestMonth(),
    keys.budgetCategories(),
    keys.budgetTags(),
    keys.budgetSummary(),
    keys.budgetTrend(),
    keys.budgetAiStatus(),
  ]);
}

export async function afterSyncRequested(qc: QueryClient) {
  const before = qc.getQueryData<ProviderGroup[]>(keys.connections());
  await invalidateAll(qc, [keys.connections()]);
  const next = qc.getQueryData<ProviderGroup[]>(keys.connections());
  if (!before && next && !anySyncing(next)) await afterSyncFinished(qc);
}

export function afterConnectFailed(qc: QueryClient) {
  return invalidateAll(qc, [keys.connections()]);
}

export function afterAccountEdit(qc: QueryClient) {
  return invalidateAll(qc, [
    keys.accounts(),
    keys.connections(),
    keys.accountSeries(),
    keys.holdings(),
    keys.investmentReturns(),
    keys.transactions(),
    keys.transactionCounts(),
  ]);
}

export function afterConnectionDeleted(qc: QueryClient) {
  return Promise.all([invalidateAll(qc, [keys.connections()]), afterSyncFinished(qc)]);
}

export function afterLotsSaved(qc: QueryClient, holdingId: string) {
  return invalidateAll(qc, [
    keys.holdings(),
    keys.investmentReturns(),
    keys.transactions(),
    keys.transactionCounts(),
    keys.budgetLatestMonth(),
    keys.netWorth(),
    keys.accountSeries(),
    keys.holdingLots(holdingId),
    keys.holdingPrices(holdingId),
  ]);
}

export function afterSessionChange(qc: QueryClient) {
  return invalidateAll(qc, [keys.sessions()]);
}

export function afterMfaChange(qc: QueryClient) {
  return invalidateAll(qc, [keys.mfaStatus(), keys.sessions()]);
}

export function afterUserChange(qc: QueryClient) {
  return invalidateAll(qc, [keys.users()]);
}

export function afterBudgetCategoryCreated(qc: QueryClient) {
  return invalidateAll(qc, [keys.budgetCategories()]);
}

export function afterBudgetTagCreated(qc: QueryClient) {
  return invalidateAll(qc, [keys.budgetTags()]);
}

export function afterBudgetCategoryReorder(qc: QueryClient) {
  return invalidateAll(qc, [keys.budgetCategories()]);
}

export function afterBudgetCategoryChange(qc: QueryClient) {
  return invalidateAll(qc, [
    keys.budgetCategories(),
    keys.transactions(),
    keys.transactionCounts(),
    keys.budgetLatestMonth(),
    keys.budgetSummary(),
    keys.budgetTrend(),
    keys.budgetAiStatus(),
  ]);
}

export function afterBudgetTagChange(qc: QueryClient) {
  return invalidateAll(qc, [keys.budgetTags(), keys.transactions(), keys.transactionCounts()]);
}

export function afterTransactionChange(qc: QueryClient) {
  return invalidateAll(qc, [
    keys.budgetCategories(),
    keys.budgetTags(),
    keys.transactions(),
    keys.transactionCounts(),
    keys.budgetLatestMonth(),
    keys.budgetSummary(),
    keys.budgetTrend(),
    keys.budgetAiStatus(),
  ]);
}

export function afterCheckedChange(qc: QueryClient) {
  return invalidateAll(qc, [keys.transactions()]);
}

export function afterReviewChange(qc: QueryClient) {
  return invalidateAll(qc, [
    keys.budgetCategories(),
    keys.budgetAiStatus(),
    keys.transactions(),
    keys.transactionCounts(),
    keys.budgetLatestMonth(),
    keys.budgetSummary(),
    keys.budgetTrend(),
  ]);
}

export function afterCategorizeRequested(qc: QueryClient) {
  return invalidateAll(qc, [keys.budgetAiStatus()]);
}

export function afterAiRunProgress(qc: QueryClient) {
  invalidateQuietly(qc, [keys.budgetSummary(), keys.budgetTrend(), keys.budgetAiUsage()]);
  invalidateQuietly(qc, [keys.transactions(), keys.transactionCounts()], "none");
}

export function afterAiRunFinished(qc: QueryClient) {
  return invalidateAll(qc, [
    keys.budgetCategories(),
    keys.transactions(),
    keys.transactionCounts(),
    keys.budgetLatestMonth(),
    keys.budgetSummary(),
    keys.budgetTrend(),
    keys.budgetAiUsage(),
  ]);
}

export function afterBudgetAiSettingsChange(qc: QueryClient) {
  return invalidateAll(qc, [keys.budgetAiSettings(), keys.budgetAiStatus()]);
}

export function afterBudgetAiPricesChange(qc: QueryClient) {
  return invalidateAll(qc, [keys.budgetAiUsage()]);
}

export function afterProviderChange(qc: QueryClient) {
  return invalidateAll(qc, [
    keys.providers(),
    keys.providersEnabled(),
    keys.budgetAiSettings(),
    keys.budgetAiStatus(),
    keys.connections(),
    keys.accounts(),
    keys.holdings(),
    keys.transactions(),
  ]);
}

const PREF_EFFECTS: { [K in keyof PrefsPatch]?: "everything" | readonly (readonly unknown[])[] } = {
  currency: "everything",
  timeZone: "everything",
  budgetAiThreshold: [keys.transactions(), keys.transactionCounts(), keys.budgetAiStatus()],
  budgetAiEnabled: [keys.budgetAiStatus()],
};

export async function afterPrefsSaved(qc: QueryClient, patch: PrefsPatch) {
  const effects = (Object.keys(patch) as (keyof PrefsPatch)[]).map((key) => PREF_EFFECTS[key]);
  if (effects.includes("everything")) {
    await qc.cancelQueries();
    await qc.invalidateQueries();
    return;
  }
  await invalidateAll(qc, effects.flatMap((groups) => (Array.isArray(groups) ? groups : [])));
}
