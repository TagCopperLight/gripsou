import type { TFunction } from "i18next";

import type { BudgetCategory, CategoryKind, Transaction } from "../api/wire";
import { AMBER, FG_DIM } from "./theme";

export const BUDGET_KINDS: readonly CategoryKind[] = ["expense", "income", "neutral"];

export const FALLBACK_COLOR = FG_DIM;
export const UNCATEGORISED_COLOR = AMBER;
const HEX = /^#(?:[0-9a-fA-F]{3}|[0-9a-fA-F]{6})$/;

export function safeBudgetColor(color: string | null | undefined): string {
  return color && HEX.test(color) ? color : FALLBACK_COLOR;
}

export function categoryLabel(
  t: TFunction,
  c: Pick<BudgetCategory, "name" | "defaultKey">,
): string {
  return c.defaultKey ? t(`budget.defaults.${c.defaultKey}`, { defaultValue: c.name }) : c.name;
}

export type CategoryLike = Pick<BudgetCategory, "name" | "defaultKey" | "color" | "icon">;

export function sortCategories(list: BudgetCategory[]): BudgetCategory[] {
  return [...list].sort(
    (a, b) => BUDGET_KINDS.indexOf(a.kind) - BUDGET_KINDS.indexOf(b.kind),
  );
}

type Orderable = Pick<BudgetCategory, "id" | "kind">;

export function categoryNeighbour<C extends Orderable>(visible: C[], c: C, dir: -1 | 1): C | undefined {
  const siblings = visible.filter((r) => r.kind === c.kind);
  return siblings[siblings.findIndex((r) => r.id === c.id) + dir];
}

export function categoryOrderAfterMove(rows: Orderable[], visible: Orderable[], c: Orderable, dir: -1 | 1): string[] | null {
  const target = categoryNeighbour(visible, c, dir);
  if (!target) return null;
  const kindRows = rows.filter((r) => r.kind === c.kind);
  const to = kindRows.findIndex((r) => r.id === target.id);
  const moved = kindRows.filter((r) => r.id !== c.id);
  moved.splice(to, 0, c);
  return BUDGET_KINDS.flatMap((k) => (k === c.kind ? moved : rows.filter((r) => r.kind === k))).map((r) => r.id);
}

export function categoryOfTransaction(tx: Transaction): CategoryLike | null {
  if (!tx.categoryId) return null;
  return {
    name: tx.categoryName ?? "",
    defaultKey: tx.categoryDefaultKey,
    color: tx.categoryColor ?? "",
    icon: tx.categoryIcon,
  };
}
