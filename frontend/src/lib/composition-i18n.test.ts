import { describe, it, expect } from "vitest";
import en from "../i18n/en.json";
import fr from "../i18n/fr.json";
import { SECTORS } from "../api/wire";
import { localizeCountry } from "./composition-i18n";

describe("composition-i18n", () => {
  it("names countries in the reader's language", () => {
    expect(localizeCountry("KR", "en")).toBe("South Korea");
    expect(localizeCountry("KR", "fr")).toBe("Corée du Sud");
  });

  it("names every sector in both languages", () => {
    for (const names of [en.sectors, fr.sectors]) {
      expect(Object.keys(names).sort()).toEqual([...SECTORS].sort());
    }
  });
});
