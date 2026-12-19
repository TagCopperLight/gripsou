import type { Provider } from "../../src/api/wire.ts";
import type { Store } from "../store.ts";

export function inUse(store: Store, key: string): boolean {
  return store.providers.some((p) => p.key === key && p.inUse);
}

export function banks(store: Store): Provider[] {
  return store.providers.filter((p) => p.kind === "bank" && p.inUse);
}

export function categorizer(store: Store): Provider | undefined {
  return store.providers.find((p) => p.kind === "categorize" && p.inUse);
}
