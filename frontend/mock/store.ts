// The review mode's in-memory database, built fresh by `createStore`.

import type { AiStatus, BudgetAiUsage, LotSuggestion, Provider, ProviderField, SyncHealth } from "../src/api/wire.ts";
import { baseData, type BaseData } from "./data/base.ts";
import { REGISTRY, onByDefault, settle } from "./data/backend.ts";
import type { Fault } from "./faults.ts";

export type Store = BaseData & {
  /** Secrets are never kept: a secret field only says whether it is set. */
  providers: Provider[];
  /** `null` is the categoriser's default model. */
  aiModel: string | null;
  aiUsage: BudgetAiUsage;
  aiStatus: AiStatus;
  lotSuggestions: Record<string, LotSuggestion[]>;
  deletedLots: string[];
  providerLots: string[];
  accountHealth: Record<string, SyncHealth>;
  loginMfa: boolean;
  setupNeeded: boolean;
  faults: Fault[];
};

/** Absent is unset; a secret is a boolean. JEV's key is saved and switched on, as an instance using the AI. */
const SAVED_KEYS: Record<string, Record<string, string | boolean>> = {
  powens: { client_id: "48211093", domain: "myapp-sandbox.biapi.pro", client_secret: true },
  jev: { api_key: true },
  brandfetch: { client_id: "1idmockclient" },
};
const SWITCHED: Record<string, boolean> = { jev: true };

function providers(): Provider[] {
  return REGISTRY.map((p) =>
    settle({
      ...p,
      enabled: SWITCHED[p.key] ?? onByDefault(p.kind),
      ready: false,
      inUse: false,
      fields: p.fields.map(({ key, label, secret, required }): ProviderField => {
        const saved = SAVED_KEYS[p.key]?.[key];
        return secret ? { key, label, required, secret, set: saved === true } : { key, label, required, secret, value: typeof saved === "string" ? saved : null };
      }),
    }),
  );
}

export function createStore(): Store {
  const data = baseData();
  data.user.prefs.budgetAiEnabled = true;
  return {
    ...data,
    lotSuggestions: {},
    deletedLots: [],
    providerLots: [],
    accountHealth: {},
    loginMfa: false,
    setupNeeded: false,
    faults: [],
    providers: providers(),
    aiModel: "jev-small",
    aiUsage: {
      currency: "USD",
      models: [{ model: "jev-small", runs: 14, runsWithoutUsage: 0, tokensIn: 412_300, tokensOut: 38_150, priceIn: "0.10", priceOut: "0.40", cost: "0.06" }],
      totalCost: "0.06",
    },
    aiStatus: {
      configured: true,
      running: false,
      remaining: 0,
      reviewCount: 0,
      lastRun: { outcome: "ok", error: null, startedAt: new Date(Date.now() - 2 * 3_600_000).toISOString() },
    },
  };
}
