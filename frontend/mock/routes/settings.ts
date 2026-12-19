import { fail, reply, type Router } from "../router.ts";
import { settle } from "../data/backend.ts";
import { banks, categorizer } from "../views/providers.ts";
import type { Store } from "../store.ts";

export function settingsRoutes(r: Router<Store>): void {
  r.route("GET /health", () => ({ status: "ok", version: "0.0.0-mock" }));
  r.route("GET /users", ({ store }) => store.users);
  // Made-up tokens that lead to the review's invite and reset pages.
  r.route("POST /invites", () => reply(201, { token: "mock-invite-token" }));
  r.route("POST /users/:id/reset-link", () => reply(201, { token: "mock-reset-token" }));
  r.route("PATCH /users/:id", ({ store, params, body: { role } }) => {
    const user = store.users.find((u) => u.id === params.id);
    if (!user) return fail(404, "user not found");
    if (user.isSelf) return fail(409, "cannot change your own role");
    if (role === "user" && !store.users.some((u) => u.role === "admin" && u !== user)) return fail(409, "cannot demote the last admin");
    user.role = role;
    return reply(204);
  });
  r.route("DELETE /users/:id", ({ store, params }) => {
    store.users = store.users.filter((u) => u.id !== params.id || u.isSelf);
    return reply(204);
  });
  r.route("GET /providers", ({ store }) => store.providers);
  r.route("GET /providers/enabled", ({ store }) =>
    banks(store).map(({ key, displayName, description }) => ({ key, displayName, description })),
  );
  // Switching on an AI categoriser switches the others off.
  r.route("PATCH /providers/:key", ({ store, params, body: { enabled } }) => {
    const p = store.providers.find((x) => x.key === params.key);
    if (!p) return fail(404, "provider not found");
    for (const other of store.providers) {
      if (other === p) other.enabled = enabled;
      else if (enabled && p.kind === "categorize" && other.kind === "categorize") other.enabled = false;
      settle(other);
    }
    return store.providers;
  });
  // One field at a time; null removes it.
  r.route("PATCH /providers/:key/fields", ({ store, params, body: { field, value = null } }) => {
    const p = store.providers.find((x) => x.key === params.key);
    if (!p) return fail(404, "provider not found");
    const f = p.fields.find((x) => x.key === field);
    if (!f) return fail(404, "field not found");
    if (f.secret) f.set = value !== null;
    else f.value = value;
    return settle(p);
  });
  r.route("GET /settings/budget-ai", ({ store }) => {
    const p = categorizer(store);
    return { provider: p?.key ?? null, model: store.aiModel, defaultModel: p ? "jev-small" : null };
  });
  r.route("GET /settings/budget-ai/usage", ({ store }) => store.aiUsage);
  r.route("GET /settings/budget-ai/models/:provider", () => ["jev-small", "jev-large"]);
  r.route("PATCH /settings/budget-ai", ({ store, body: { model = null } }) => {
    store.aiModel = model;
    return reply(204);
  });
  r.route("PUT /settings/budget-ai/prices", ({ store, body: prices }) => {
    let total = 0;
    for (const m of store.aiUsage.models) {
      const p = prices[m.model];
      m.priceIn = p?.in ?? null;
      m.priceOut = p?.out ?? null;
      m.cost = p ? ((m.tokensIn * Number(p.in) + m.tokensOut * Number(p.out)) / 1e6).toFixed(2) : null;
      if (m.cost) total += Number(m.cost);
    }
    store.aiUsage.totalCost = total.toFixed(2);
    return reply(204);
  });
}
