export type Weight = { name: string; weight: number };

export function allocationPercents(items: Weight[]): {
  listed: { name: string; percent: number }[];
  other: number;
} {
  const listed = [...items]
    .sort((a, b) => b.weight - a.weight)
    .map((a) => ({ name: a.name, percent: Math.round(a.weight * 100) }));
  return { listed, other: 100 - listed.reduce((sum, s) => sum + s.percent, 0) };
}
