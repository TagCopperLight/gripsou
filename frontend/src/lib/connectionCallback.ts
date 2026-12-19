export function parseCallbackParams(search: string): {
  connectionId: string | null;
  rest: Record<string, string>;
} {
  const { state: connectionId = null, ...rest } = Object.fromEntries(new URLSearchParams(search));
  return { connectionId, rest };
}
