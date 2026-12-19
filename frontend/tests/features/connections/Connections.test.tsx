import { describe, it, expect, vi, beforeEach } from "vitest";
import { screen, fireEvent, waitFor } from "@testing-library/react";
import { SettingsConnections } from "../../../src/features/connections/Connections";
import type { EnabledProvider, ProviderGroup } from "../../../src/api/wire";
import { goTo } from "../../../src/lib/navigate";
import { renderWithApp, jsonResponse, stubFetch } from "../../kit";

vi.mock("../../../src/lib/navigate", () => ({ goTo: vi.fn() }));

let providers: EnabledProvider[];
let fetchMock: ReturnType<typeof stubFetch>;

const GROUPS: ProviderGroup[] = [
  {
    providerKey: "powens",
    providerName: "Powens",
    connections: [
      {
        id: "c1",
        displayName: "Boursorama",
        canManage: false,
        providerOn: true,
        health: null,
        status: "ok",
        lastSyncAt: 1_700_000_000_000,
        lastError: null,
        accounts: [
          { id: "a1", name: "Compte courant", color: "#3b82f6", typeKey: "checking", value: "1234.50", lastSyncAt: 1_700_000_000_000, health: null },
          { id: "a2", name: "Livret A", color: "#4dd0b1", typeKey: "savings", value: "8000.00", lastSyncAt: 1_700_000_000_000, health: null },
        ],
        logo: null,
      },
      {
        id: "c2",
        displayName: "Example Broker",
        canManage: false,
        providerOn: true,
        health: null,
        status: "error",
        lastSyncAt: null,
        lastError: "Credentials expired",
        accounts: [],
        logo: null,
      },
    ],
  },
];

describe("SettingsConnections", () => {
  beforeEach(() => {
    vi.mocked(goTo).mockClear();
    providers = [{ key: "powens", displayName: "Powens", description: "" }];
    fetchMock = stubFetch(async (url) => {
      if (url === "/api/providers/enabled") return jsonResponse(providers);
      if (url === "/api/connections/init") return jsonResponse({ connectionId: "c3", redirectUrl: "https://provider.test/connect" });
      return jsonResponse(GROUPS);
    });
  });

  it("keeps adding a connection off until the list is known", async () => {
    let answer!: (r: Response) => void;
    fetchMock.mockImplementation(async (url: string) => {
      if (url === "/api/providers/enabled") return jsonResponse(providers);
      return new Promise<Response>((resolve) => (answer = resolve));
    });
    renderWithApp(<SettingsConnections />);

    expect(screen.getByTestId("skeleton")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /Add connection/ })).toBeDisabled();
    answer(jsonResponse(GROUPS));
    await waitFor(() => expect(screen.getByRole("button", { name: /Add connection/ })).toBeEnabled());
  });

  it("shows an error state with retry when the fetch fails", async () => {
    // isLoading is false once a query errors, so the error branch must not sit under isLoading.
    stubFetch(async () => new Response("nope", { status: 500 }));
    renderWithApp(<SettingsConnections />);
    expect(await screen.findByText("Couldn't load this")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Retry" })).toBeInTheDocument();
  });

  it("names the bank when asking to delete it", async () => {
    renderWithApp(<SettingsConnections />);
    await screen.findByText("Boursorama");
    fireEvent.click(screen.getAllByRole("button", { name: "Delete connection" })[0]);
    expect(screen.getByRole("dialog", { name: "Delete Boursorama?" })).toBeInTheDocument();
  });

  it("starts the only provider directly and follows its redirect", async () => {
    renderWithApp(<SettingsConnections />);
    const add = screen.getByRole("button", { name: "Add connection" });
    await waitFor(() => expect(add).toBeEnabled());
    fireEvent.click(add);
    await waitFor(() => expect(goTo).toHaveBeenCalledWith("https://provider.test/connect"));
    expect(fetchMock).toHaveBeenCalledWith("/api/connections/init", expect.objectContaining({
      method: "POST", body: JSON.stringify({ providerKey: "powens" }),
    }));
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  });

  it("returns to connections when the provider needs no redirect", async () => {
    fetchMock.mockImplementation(async (url: string) => {
      if (url === "/api/providers/enabled") return jsonResponse(providers);
      if (url === "/api/connections/init") return jsonResponse({ connectionId: "c3", redirectUrl: null });
      return jsonResponse(GROUPS);
    });
    renderWithApp(<SettingsConnections />);
    const add = screen.getByRole("button", { name: "Add connection" });
    await waitFor(() => expect(add).toBeEnabled());
    fireEvent.click(add);
    await waitFor(() => expect(goTo).toHaveBeenCalledWith("/settings/connections"));
  });

  it("waits for providers and prevents another start while connecting", async () => {
    let resolveProviders!: (response: Response) => void;
    let resolveInit!: (response: Response) => void;
    const providerResponse = new Promise<Response>((resolve) => { resolveProviders = resolve; });
    const initResponse = new Promise<Response>((resolve) => { resolveInit = resolve; });
    fetchMock.mockImplementation(async (url: string) => {
      if (url === "/api/providers/enabled") return providerResponse;
      if (url === "/api/connections/init") return initResponse;
      return jsonResponse(GROUPS);
    });
    renderWithApp(<SettingsConnections />);
    const add = screen.getByRole("button", { name: "Add connection" });
    expect(add).toBeDisabled();
    fireEvent.click(add);
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    resolveProviders(jsonResponse(providers));
    await waitFor(() => expect(add).toBeEnabled());
    fireEvent.click(add);
    await waitFor(() => expect(add).toBeDisabled());
    fireEvent.click(add);
    expect(fetchMock.mock.calls.filter(([url]) => url === "/api/connections/init")).toHaveLength(1);
    resolveInit(jsonResponse({ connectionId: "c3", redirectUrl: null }));
    await waitFor(() => expect(goTo).toHaveBeenCalledWith("/settings/connections"));
  });

  it("shows a failure and lets the user retry the direct connection", async () => {
    let fail = true;
    fetchMock.mockImplementation(async (url: string) => {
      if (url === "/api/providers/enabled") return jsonResponse(providers);
      if (url === "/api/connections/init") return fail
        ? new Response("nope", { status: 500 })
        : jsonResponse({ connectionId: "c3", redirectUrl: null });
      return jsonResponse(GROUPS);
    });
    renderWithApp(<SettingsConnections />);
    const add = screen.getByRole("button", { name: "Add connection" });
    await waitFor(() => expect(add).toBeEnabled());
    fireEvent.click(add);
    expect(await screen.findByRole("alert")).toHaveTextContent("Couldn't open the bank connection");
    expect(goTo).not.toHaveBeenCalled();
    fail = false;
    fireEvent.click(add);
    await waitFor(() => expect(goTo).toHaveBeenCalledWith("/settings/connections"));
  });

  it("keeps the picker when several providers are enabled", async () => {
    providers.push({ key: "other", displayName: "Other provider", description: "" });
    renderWithApp(<SettingsConnections />);
    const add = screen.getByRole("button", { name: "Add connection" });
    await waitFor(() => expect(add).toBeEnabled());
    fireEvent.click(add);
    expect(await screen.findByRole("dialog")).toBeInTheDocument();
    expect(screen.getByText("Other provider")).toBeInTheDocument();
    expect(fetchMock.mock.calls.some(([url]) => url === "/api/connections/init")).toBe(false);
    fireEvent.click(screen.getByText("Other provider"));
    fireEvent.click(screen.getByRole("button", { name: "Connect" }));
    await waitFor(() => expect(fetchMock).toHaveBeenCalledWith("/api/connections/init", expect.objectContaining({
      body: JSON.stringify({ providerKey: "other" }),
    })));
  });

  it("explains when no providers are enabled", async () => {
    providers = [];
    renderWithApp(<SettingsConnections />);
    const add = screen.getByRole("button", { name: "Add connection" });
    await waitFor(() => expect(add).toBeEnabled());
    fireEvent.click(add);
    expect(await screen.findByText(/No data providers are enabled/)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Connect" })).toBeDisabled();
    expect(fetchMock.mock.calls.some(([url]) => url === "/api/connections/init")).toBe(false);
  });

  it("with no bank, offers one Add button, in the empty state, and the guide", async () => {
    fetchMock.mockImplementation(async (url: string) => (url === "/api/providers/enabled" ? jsonResponse(providers) : jsonResponse([])));
    renderWithApp(<SettingsConnections />);
    expect(await screen.findByText("Connect your first bank")).toBeInTheDocument();
    expect(screen.getAllByRole("button", { name: "Add connection" })).toHaveLength(1);
    expect(screen.getByText("Read-only")).toBeInTheDocument();
  });
});
