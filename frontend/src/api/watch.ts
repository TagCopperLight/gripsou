import { hashKey, type QueryClient, type QueryKey } from "@tanstack/react-query";

const watched = new WeakMap<QueryClient, Set<string>>();

export function watchQuery<T>(
  qc: QueryClient,
  queryKey: QueryKey,
  onChange: (prev: T, next: T) => void,
) {
  const hash = hashKey(queryKey);
  const installed = watched.get(qc) ?? new Set<string>();
  watched.set(qc, installed);
  if (installed.has(hash)) return;
  installed.add(hash);
  let last = qc.getQueryData<T>(queryKey);
  qc.getQueryCache().subscribe((event) => {
    if (event.query.queryHash !== hash) return;
    if (event.type === "removed") {
      last = undefined;
      return;
    }
    if (event.type !== "updated" || event.action.type !== "success") return;
    const next = event.query.state.data as T | undefined;
    const prev = last;
    last = next;
    if (prev !== undefined && next !== undefined) onChange(prev, next);
  });
}
