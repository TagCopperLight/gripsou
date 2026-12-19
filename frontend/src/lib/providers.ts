import type { Provider, ProviderKind } from "../api/wire";

export type ProviderGroup = { kind: ProviderKind; providers: Provider[] };

/** The server lists providers in registry order, which is also the order a kind tries them in. */
export function groupByKind(providers: Provider[]): ProviderGroup[] {
  const groups: ProviderGroup[] = [];
  for (const p of providers) {
    const group = groups.find((g) => g.kind === p.kind);
    if (group) group.providers.push(p);
    else groups.push({ kind: p.kind, providers: [p] });
  }
  return groups;
}
