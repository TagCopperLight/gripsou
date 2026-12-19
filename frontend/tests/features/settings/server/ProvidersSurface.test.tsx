import { describe, it, expect, vi, beforeEach } from "vitest";
import { screen, fireEvent, waitFor, within } from "@testing-library/react";
import { ProvidersSurface } from "../../../../src/features/settings/server/ProvidersSurface";
import type { Provider } from "../../../../src/api/wire";
import { renderWithApp, jsonResponse, stubFetch } from "../../../kit";

const PROVIDERS: Provider[] = [
  {
    key: "powens",
    kind: "bank",
    displayName: "Powens",
    description: "Bank aggregation.",
    enabled: true,
    ready: true,
    inUse: true,
    returnAddress: "https://gripsou.example/connections/callback",
    fields: [
      { key: "client_id", label: "Client ID", required: true, secret: false, value: "id-1" },
      { key: "client_secret", label: "Client secret", required: true, secret: true, set: true },
    ],
  },
  { key: "yahoo", kind: "prices", displayName: "Yahoo Finance", description: "Prices.", enabled: true, ready: true, inUse: true, returnAddress: null, fields: [] },
  { key: "boursorama", kind: "composition", displayName: "Boursorama", description: "Breakdowns.", enabled: true, ready: true, inUse: true, returnAddress: null, fields: [] },
  { key: "amundi", kind: "composition", displayName: "Amundi", description: "Breakdowns.", enabled: true, ready: true, inUse: true, returnAddress: null, fields: [] },
  {
    key: "brandfetch",
    kind: "logos",
    displayName: "Brandfetch",
    description: "Logos.",
    enabled: true,
    ready: false,
    inUse: false,
    returnAddress: null,
    fields: [{ key: "client_id", label: "Brandfetch client ID", required: true, secret: false, value: null }],
  },
];

const patches = () =>
  (fetch as unknown as ReturnType<typeof vi.fn>).mock.calls.filter(([, init]) => init?.method === "PATCH");

beforeEach(() => {
  let saved = PROVIDERS;
  stubFetch(async (url: string, init?: RequestInit) => {
    if (init?.method !== "PATCH") return jsonResponse(saved);
    if (url.endsWith("/fields")) return jsonResponse(saved[0]);
    const enabled = JSON.parse(String(init.body)).enabled;
    saved = saved.map((p) => (url.endsWith(`/${p.key}`) ? { ...p, enabled } : p));
    return jsonResponse(saved);
  });
});

describe("ProvidersSurface", () => {
  it("lists each kind's providers in the server's order", async () => {
    renderWithApp(<ProvidersSurface />);
    const breakdown = await screen.findByRole("region", { name: "Fund breakdown" });
    const names = within(breakdown).getAllByRole("switch").map((s) => s.getAttribute("aria-label"));
    expect(names).toEqual(["Boursorama", "Amundi"]);
  });

  it("opens a provider's keys in a modal, and offers none for a provider without keys", async () => {
    renderWithApp(<ProvidersSurface />);
    expect(await screen.findByRole("switch", { name: "Yahoo Finance" })).toBeVisible();
    expect(screen.queryByRole("button", { name: "Set up Yahoo Finance" })).toBeNull();
    expect(screen.queryByLabelText("Client ID")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Set up Powens" }));
    const dialog = screen.getByRole("dialog", { name: "Powens" });
    expect(within(dialog).getByLabelText("Client ID")).toHaveValue("id-1");
    expect(within(dialog).getByText("https://gripsou.example/connections/callback")).toBeVisible();
  });

  it("flags a provider that is on but waits for its keys", async () => {
    renderWithApp(<ProvidersSurface />);
    expect(await screen.findByRole("button", { name: "Set up Brandfetch" })).toHaveAttribute("title", "Needs its keys");
    expect(screen.getByRole("button", { name: "Set up Powens" })).not.toHaveAttribute("title");
  });

  it("PATCHes the provider when its switch is flipped", async () => {
    renderWithApp(<ProvidersSurface />);
    fireEvent.click(await screen.findByRole("switch", { name: "Yahoo Finance" }));
    await waitFor(() => expect(patches()).toHaveLength(1));
    expect(patches()[0][0]).toBe("/api/providers/yahoo");
    expect(patches()[0][1].body).toBe(JSON.stringify({ enabled: false }));
    await waitFor(() => expect(screen.getByRole("switch", { name: "Yahoo Finance" })).toHaveAttribute("aria-checked", "false"));
  });
});

async function openPowens() {
  renderWithApp(<ProvidersSurface />);
  fireEvent.click(await screen.findByRole("button", { name: "Set up Powens" }));
}

describe("ProvidersSurface: secret field", () => {
  it("sends nothing when the new key is typed and the field is left", async () => {
    await openPowens();
    fireEvent.click(screen.getByRole("button", { name: "Replace" }));
    const input = screen.getByLabelText("Client secret");
    fireEvent.change(input, { target: { value: "new-secret" } });
    fireEvent.blur(input);
    expect(patches()).toHaveLength(0);
  });

  it("sends nothing when the new key is typed and Escape is pressed", async () => {
    await openPowens();
    fireEvent.click(screen.getByRole("button", { name: "Replace" }));
    const input = screen.getByLabelText("Client secret");
    fireEvent.change(input, { target: { value: "new-secret" } });
    fireEvent.keyDown(input, { key: "Escape" });
    expect(patches()).toHaveLength(0);
  });

  it("sends the trimmed key on Enter", async () => {
    await openPowens();
    fireEvent.click(screen.getByRole("button", { name: "Replace" }));
    const input = screen.getByLabelText("Client secret");
    fireEvent.change(input, { target: { value: " new-secret " } });
    fireEvent.keyDown(input, { key: "Enter" });
    await waitFor(() => expect(patches()).toHaveLength(1));
    expect(patches()[0][0]).toBe("/api/providers/powens/fields");
    expect(patches()[0][1].body).toBe(JSON.stringify({ field: "client_secret", value: "new-secret" }));
  });
});

describe("ProvidersSurface: plain field", () => {
  it("sends nothing when a change is dropped with Escape", async () => {
    await openPowens();
    fireEvent.change(screen.getByLabelText("Client ID"), { target: { value: "changed" } });
    fireEvent.keyDown(screen.getByLabelText("Client ID"), { key: "Escape" });
    await new Promise((r) => requestAnimationFrame(r));
    expect(patches()).toHaveLength(0);
  });

  it("removes the value when emptied and left", async () => {
    await openPowens();
    const input = screen.getByLabelText("Client ID");
    fireEvent.change(input, { target: { value: "" } });
    fireEvent.blur(input);
    await waitFor(() => expect(patches()).toHaveLength(1));
    expect(patches()[0][1].body).toBe(JSON.stringify({ field: "client_id", value: null }));
  });
});
