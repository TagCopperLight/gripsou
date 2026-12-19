import type { Provider, ProviderKind } from "../../api/wire";
import { POWENS_KEY } from "../../lib/powens";
import { groupByKind } from "../../lib/providers";

export type ServerPart = "keys" | "realtime";

export function serverParts(kind: ProviderKind, providers: Provider[]): ServerPart[] {
  const realtime = providers.some((p) => p.kind === kind && realtimeField(p) !== undefined);
  return realtime ? ["keys", "realtime"] : ["keys"];
}

export function realtimeSet(kind: ProviderKind, providers: Provider[]): boolean {
  return providers.some((p) => {
    const f = p.kind === kind ? realtimeField(p) : undefined;
    return f !== undefined && (f.secret ? f.set : f.value !== null);
  });
}

export function realtimeField(provider: Provider) {
  const field = KEY_GUIDES[provider.key]?.realtime?.field;
  return provider.fields.find((f) => f.key === field);
}

/** The kinds with a provider that has keys to set, in the server's order. */
export function serverKinds(providers: Provider[]): ProviderKind[] {
  return groupByKind(providers)
    .filter((g) => g.providers.some((p) => p.fields.length > 0))
    .map((g) => g.kind);
}

export type GroupState = "ready" | "notSetUp" | "off";

export function groupState(kind: ProviderKind, providers: Provider[]): GroupState {
  const members = providers.filter((p) => p.kind === kind);
  if (members.some((p) => p.inUse)) return "ready";
  return members.every((p) => !p.enabled) ? "off" : "notSetUp";
}

/** An `<a>` in a step goes to `link`; the field only real-time sync needs sits on its own screen. */
export type KeyGuide = {
  steps: string[];
  link?: string;
  realtime?: { field: string; body: string; link: string };
};

export const KEY_GUIDES: Record<string, KeyGuide> = {
  [POWENS_KEY]: {
    steps: ["welcome.server.guide.powens.app", "welcome.server.guide.powens.keys", "welcome.server.guide.powens.address"],
    // Its steps include a call to Powens' API: they stay in one place.
    realtime: {
      field: "webhook_secret",
      body: "welcome.server.guide.powens.realtime",
      link: "https://github.com/TagCopperLight/gripsou#powens-webhooks-optional",
    },
  },
  jev: {
    steps: ["welcome.server.guide.jev.account", "welcome.server.guide.jev.paste"],
    link: "https://console.typesafe.ai/keys",
  },
  brandfetch: {
    steps: ["welcome.server.guide.brandfetch.account", "welcome.server.guide.brandfetch.paste"],
    link: "https://developers.brandfetch.com/register",
  },
};
