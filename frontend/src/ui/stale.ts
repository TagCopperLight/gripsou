export function staleClass(stale: boolean): string {
  return `transition-opacity duration-200 ${stale ? "opacity-40 delay-(--loading-delay)" : ""}`;
}

export function staleRowsClass(stale: boolean): string {
  return `[&>tbody>tr]:transition-opacity [&>tbody>tr]:duration-200 ${stale ? "[&>tbody>tr]:opacity-40 [&>tbody>tr]:delay-(--loading-delay)" : ""}`;
}
