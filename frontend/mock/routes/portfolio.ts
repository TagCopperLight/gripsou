import { fail, reply, type Router } from "../router.ts";
import { DEFAULT_RANGE } from "../../src/api/wire.ts";
import type { Store } from "../store.ts";
import * as v from "../views/portfolio.ts";
import { inUse } from "../views/providers.ts";
import { connectionRow } from "../data/rows.ts";
import en from "../../src/i18n/en.json" with { type: "json" };

const owned = (store: Store, holdingId: string) => v.holdings(store).some((h) => h.id === holdingId);

export function portfolioRoutes(r: Router<Store>): void {
  r.route("GET /dashboard/net-worth", ({ store, query }) => v.netWorth(store, query.range ?? DEFAULT_RANGE));
  r.route("GET /accounts", ({ store }) => v.accounts(store));
  r.route("GET /accounts/series", ({ store, query }) => v.accountSeries(store, query.range ?? DEFAULT_RANGE));
  r.route("PATCH /accounts/:id", ({ store, params, body: { name, typeKey, color } }) => {
    const account = store.accounts.find((a) => a.id === params.id);
    if (!account) return fail(404, "account not found");
    Object.assign(account, { name, typeKey, color });
    return { id: account.id, name, color, typeKey };
  });
  // A backend test pins the labelled types to the seeded `account_type` rows.
  r.route("GET /account-types", () => Object.keys(en.accountTypes));
  r.route("GET /connections", ({ store }) => v.connections(store));
  r.route("POST /sync", ({ store }) => {
    const ready = store.connections.filter((c) => c.status !== "pending" && c.status !== "syncing" && inUse(store, c.providerKey));
    for (const c of ready) v.syncConnection(store, c.id);
    return reply(202, { started: ready.length });
  });
  r.route("POST /connections/:id/sync", ({ store, params }) => {
    const c = store.connections.find((x) => x.id === params.id);
    if (!c) return fail(404, "connection not found");
    if (c.status === "syncing") return fail(409, "connection is already syncing");
    if (!inUse(store, c.providerKey)) return fail(409, "the connection's provider is off");
    v.syncConnection(store, c.id);
    return reply(202, { id: c.id, status: c.status, lastSyncAt: c.lastSyncAt, lastError: c.lastError });
  });
  // No provider page: the new bank syncs for a few seconds, then is healthy with no account.
  r.route("POST /connections/init", ({ store, body: { providerKey } }) => {
    const connectionId = store.ids.next("connection");
    store.connections.push(connectionRow(connectionId, "Banque Populaire", {
      providerKey, status: "syncing", lastSyncAt: null, health: null,
    }));
    v.syncConnection(store, connectionId);
    return reply(201, { connectionId, redirectUrl: null });
  });
  // An `error` from the provider fails it.
  r.route("POST /connections/complete", ({ body }) =>
    body.params.error ? fail(400, "provider error") : reply(204),
  );
  r.route("DELETE /connections/:id", ({ store, params }) => {
    const gone = new Set(store.accounts.filter((a) => a.connectionId === params.id).map((a) => a.id));
    store.connections = store.connections.filter((c) => c.id !== params.id);
    store.accounts = store.accounts.filter((a) => !gone.has(a.id));
    store.securities = store.securities.filter((s) => !gone.has(s.accountId));
    store.txns = store.txns.filter((x) => !gone.has(x.accountId));
    return reply(204);
  });
  // Powens' management page doesn't exist here: the tab opens blank.
  r.route("POST /connections/:id/manage", () => ({ redirectUrl: "about:blank" }));
  r.route("GET /holdings", ({ store }) => v.holdings(store));
  r.route("GET /investments/returns", ({ store }) => v.returns(store));
  r.route("GET /holdings/:id/prices", ({ store, params, query }) =>
    owned(store, params.id) ? v.prices(store, params.id, query.range ?? DEFAULT_RANGE) : fail(404, "unknown holding"));
  r.route("GET /holdings/:id/lots", ({ store, params }) =>
    owned(store, params.id) ? v.lotsOf(store, params.id) : fail(404, "unknown holding"));
  r.route("GET /holdings/:id/lots/suggestions", ({ store, params }) =>
    owned(store, params.id) ? (store.lotSuggestions[params.id] ?? []) : fail(404, "unknown holding"));
  r.route("POST /holdings/:id/lots/preview", ({ store, params, body }) => {
    const refused = v.refusedLot(body.rows);
    if (refused) return fail(400, refused);
    return owned(store, params.id) ? v.previewLots(store, params.id, body.rows) : fail(404, "unknown holding");
  });
  r.route("PUT /holdings/:id/lots", ({ store, params, body }) => {
    const refused = v.refusedLot(body.adds ?? []);
    if (refused) return fail(400, refused);
    if (!owned(store, params.id)) return fail(404, "unknown holding");
    v.saveLots(store, params.id, body);
    return reply(204);
  });
}
