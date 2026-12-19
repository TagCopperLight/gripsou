/** A country or sector line, named for display. */
export type Weight = { name: string; weight: number };

/** Whole percents, largest first, plus the remainder that makes exactly 100%:
 *  providers list only the top lines. Sorted here because a provider's order breaks
 *  once repeated lines are merged. */
export function allocationPercents(items: Weight[]): {
  listed: { name: string; percent: number }[];
  other: number;
} {
  const listed = [...items]
    .sort((a, b) => b.weight - a.weight)
    .map((a) => ({ name: a.name, percent: Math.round(a.weight * 100) }));
  return { listed, other: 100 - listed.reduce((sum, s) => sum + s.percent, 0) };
}
