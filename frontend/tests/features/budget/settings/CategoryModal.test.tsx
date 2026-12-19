import { describe, it, expect, vi, afterEach } from "vitest";
import { screen, fireEvent, waitFor, act } from "@testing-library/react";

import { CategoryModal } from "../../../../src/features/budget/settings/CategoryModal";
import { DeleteCategoryModal } from "../../../../src/features/budget/settings/DeleteCategoryModal";
import type { BudgetCategory } from "../../../../src/api/wire";
import i18n from "../../../../src/i18n";
import { renderWithApp, jsonResponse, stubFetch } from "../../../kit";

function cat(over: Partial<BudgetCategory>): BudgetCategory {
  return {
    id: "x", name: "X", defaultKey: null, color: "#9bb06b", icon: "shopping-cart",
    hint: null, kind: "expense", systemKey: null, archived: false, txCount: 0, ...over,
  };
}

const GROCERIES = cat({
  id: "c1", name: "Groceries", defaultKey: "groceries", kind: "expense",
  hint: "Supermarkets and corner shops", txCount: 137,
});

const SYSTEM = cat({
  id: "sys", name: "Internal transfer", defaultKey: "internal", kind: "neutral",
  systemKey: "internal_transfer", color: "#aeaaa7", icon: "arrow-left-right", txCount: 8,
});

function renderModal(props: { category?: BudgetCategory; onClose?: () => void } = {}) {
  return renderWithApp(<CategoryModal category={props.category} onClose={props.onClose ?? vi.fn()} onDelete={vi.fn()} />);
}

describe("CategoryModal: create", () => {
  it("previews the typed name in the heading, refuses a blank one, and POSTs a trimmed body", async () => {
    stubFetch(async () => jsonResponse({ ...cat({ id: "new" }) }, 201));
    renderModal();
    expect(screen.getByTestId("category-preview")).toHaveTextContent("New category");
    const submit = screen.getByRole("button", { name: "Create category" });
    expect(submit).toBeDisabled();

    fireEvent.change(screen.getByLabelText("Name"), { target: { value: "  Coffee  " } });
    expect(screen.getByTestId("category-preview")).toHaveTextContent("Coffee");
    fireEvent.click(submit);

    await waitFor(() =>
      expect(fetch).toHaveBeenCalledWith(
        "/api/budget/categories",
        expect.objectContaining({
          method: "POST",
          body: JSON.stringify({
            name: "Coffee", color: "#5b9bf0", icon: null, hint: null,
            kind: "expense", archived: false,
          }),
        }),
      ),
    );
  });

  it("keeps the draft and explains a 409 instead of closing", async () => {
    stubFetch(async () => new Response("dup", { status: 409 }));
    const onClose = vi.fn();
    renderModal({ onClose });
    fireEvent.change(screen.getByLabelText("Name"), { target: { value: "Groceries" } });
    fireEvent.click(screen.getByRole("button", { name: "Create category" }));

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "A category with this name already exists.",
    );
    expect(onClose).not.toHaveBeenCalled();
    expect(screen.getByLabelText("Name")).toHaveValue("Groceries");
  });

  it("does not fire a second write while the first is in flight", async () => {
    let resolve!: (r: Response) => void;
    stubFetch(() => new Promise<Response>((r) => { resolve = r; }));
    renderModal();
    fireEvent.change(screen.getByLabelText("Name"), { target: { value: "Coffee" } });
    const submit = screen.getByRole("button", { name: "Create category" });
    fireEvent.click(submit);
    await waitFor(() => expect(submit).toBeDisabled());
    fireEvent.click(submit);
    expect(vi.mocked(fetch)).toHaveBeenCalledTimes(1);
    resolve(jsonResponse(cat({ id: "new" }), 201));
  });
});

describe("CategoryModal: edit", () => {
  it("sends the raw stored name when a translated seed's other fields change", async () => {
    stubFetch(async () => jsonResponse(GROCERIES));
    renderModal({ category: GROCERIES });
    expect(screen.getByLabelText("Name")).toHaveValue("Groceries");
    fireEvent.change(screen.getByLabelText("Hint for the AI"), { target: { value: "Supermarkets" } });
    fireEvent.click(screen.getByRole("button", { name: "Save changes" }));

    await waitFor(() => {
      const body = JSON.parse((vi.mocked(fetch).mock.calls[0][1] as RequestInit).body as string);
      expect(body).toMatchObject({ name: "Groceries", hint: "Supermarkets" });
    });
  });

  it("sends the user's literal text once they actually rename it", async () => {
    stubFetch(async () => jsonResponse(GROCERIES));
    renderModal({ category: GROCERIES });
    fireEvent.change(screen.getByLabelText("Name"), { target: { value: "Mes courses" } });
    fireEvent.click(screen.getByRole("button", { name: "Save changes" }));
    await waitFor(() => {
      const body = JSON.parse((vi.mocked(fetch).mock.calls[0][1] as RequestInit).body as string);
      expect(body.name).toBe("Mes courses");
    });
  });

  it("a language switch with the draft open is not a rename", async () => {
    stubFetch(async () => jsonResponse(GROCERIES));
    renderModal({ category: GROCERIES });
        // Edit something unrelated first so Save is enabled: a bare language switch is a no-op.
    fireEvent.change(screen.getByLabelText("Hint for the AI"), { target: { value: "Supermarkets" } });
    await act(async () => { await i18n.changeLanguage("fr"); });
    fireEvent.click(screen.getByRole("button", { name: "Enregistrer" }));
    await waitFor(() => {
      const body = JSON.parse((vi.mocked(fetch).mock.calls[0][1] as RequestInit).body as string);
      expect(body).toMatchObject({ name: "Groceries", hint: "Supermarkets" });
    });
    await act(async () => { await i18n.changeLanguage("en"); });
  });

  it("a language switch mid-draft, then manually retyping the now-current translated label, is still not a rename", async () => {
        // The modal opens in English, then the language flips to French. Typing the French label ("Courses") must not
        // count as a rename: it would send the literal "Courses" and un-seed the row.
    stubFetch(async () => jsonResponse(GROCERIES));
    renderModal({ category: GROCERIES });
    expect(screen.getByLabelText("Name")).toHaveValue("Groceries");
    await act(async () => { await i18n.changeLanguage("fr"); });
    fireEvent.change(screen.getByLabelText("Indication pour l'IA"), { target: { value: "Supermarchés" } });
    fireEvent.change(screen.getByLabelText("Nom"), { target: { value: "Courses" } });
    fireEvent.click(screen.getByRole("button", { name: "Enregistrer" }));
    await waitFor(() => {
      const body = JSON.parse((vi.mocked(fetch).mock.calls[0][1] as RequestInit).body as string);
      expect(body.name).toBe("Groceries");
    });
    await act(async () => { await i18n.changeLanguage("en"); });
  });

  it("mounted while already French, sends the raw stored name, not the displayed 'Courses'", async () => {
    stubFetch(async () => jsonResponse(GROCERIES));
    await act(async () => { await i18n.changeLanguage("fr"); });
    renderModal({ category: GROCERIES });
    expect(screen.getByLabelText("Nom")).toHaveValue("Courses");
    fireEvent.change(screen.getByLabelText("Indication pour l'IA"), { target: { value: "Supermarchés" } });
    fireEvent.click(screen.getByRole("button", { name: "Enregistrer" }));
    await waitFor(() => {
      const body = JSON.parse((vi.mocked(fetch).mock.calls[0][1] as RequestInit).body as string);
      expect(body.name).toBe("Groceries");
    });
    await act(async () => { await i18n.changeLanguage("en"); });
  });

  it("disables saving until something changes, and re-enables on a colour change alone", () => {
    renderModal({ category: GROCERIES });
    const save = screen.getByRole("button", { name: "Save changes" });
    expect(save).toBeDisabled();
    fireEvent.click(screen.getByRole("button", { name: "Colour #4dd0b1" }));
    expect(save).toBeEnabled();
  });

  it("locks the kind and the hint of the system category, but not name, colour or icon", () => {
    renderModal({ category: SYSTEM });
    const kind = screen.getByLabelText("Kind");
    expect(kind).toBeDisabled();
    expect(kind).toHaveTextContent("Neutral");

    expect(screen.getByLabelText("Hint for the AI")).toBeDisabled();

    expect(screen.getByLabelText("Name")).toBeEnabled();
    expect(screen.getByRole("button", { name: "Colour #4dd0b1" })).toBeEnabled();
    expect(screen.getByRole("button", { name: "Piggy bank" })).toBeEnabled();
  });

  it("explains a 404 as a vanished row", async () => {
    stubFetch(async () => new Response("gone", { status: 404 }));
    renderModal({ category: GROCERIES });
    fireEvent.change(screen.getByLabelText("Hint for the AI"), { target: { value: "x" } });
    fireEvent.click(screen.getByRole("button", { name: "Save changes" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("This category no longer exists");
  });

  it("cannot be dismissed while the write is in flight", async () => {
    let resolve!: (r: Response) => void;
    stubFetch(() => new Promise<Response>((r) => { resolve = r; }));
    const onClose = vi.fn();
    renderModal({ category: GROCERIES, onClose });
    fireEvent.change(screen.getByLabelText("Hint for the AI"), { target: { value: "x" } });
    fireEvent.click(screen.getByRole("button", { name: "Save changes" }));
    await waitFor(() => expect(screen.getByRole("button", { name: /close/i })).toBeDisabled());
    fireEvent.keyDown(document, { key: "Escape" });
    expect(onClose).not.toHaveBeenCalled();
    resolve(jsonResponse(GROCERIES));
  });
});

describe("DeleteCategoryModal", () => {
  it("says the transactions survive, then DELETEs on confirmation", async () => {
    stubFetch(async () => new Response(null, { status: 204 }));
    const onClose = vi.fn();
    renderWithApp(<DeleteCategoryModal category={GROCERIES} onClose={onClose} />);
    expect(screen.getByText(/137 transactions are kept and become uncategorised/)).toBeVisible();
    fireEvent.click(screen.getByRole("button", { name: "Delete category" }));
    await waitFor(() =>
      expect(fetch).toHaveBeenCalledWith("/api/budget/categories/c1", expect.objectContaining({ method: "DELETE" })),
    );
    await waitFor(() => expect(onClose).toHaveBeenCalled());
  });

  it("stays open and explains a failed deletion", async () => {
    stubFetch(async () => new Response("no", { status: 500 }));
    const onClose = vi.fn();
    renderWithApp(<DeleteCategoryModal category={GROCERIES} onClose={onClose} />);
    fireEvent.click(screen.getByRole("button", { name: "Delete category" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Couldn't delete the category");
    expect(onClose).not.toHaveBeenCalled();
  });
});

afterEach(() => {
  vi.unstubAllGlobals();
});
