// What the server derives from the providers switched on and set up (`registry::Providers`).

import type { Provider } from "../../src/api/wire.ts";
import type { Store } from "../store.ts";

export function inUse(store: Store, key: string): boolean {
  return store.providers.some((p) => p.key === key && p.inUse);
}

/** The bank providers offered for a new connection. */
export function banks(store: Store): Provider[] {
  return store.providers.filter((p) => p.kind === "bank" && p.inUse);
}

/** The AI categoriser in use: at most one is on. */
export function categorizer(store: Store): Provider | undefined {
  return store.providers.find((p) => p.kind === "categorize" && p.inUse);
}
