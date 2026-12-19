import type { TFunction } from "i18next";

import type { Sector } from "../api/wire";

const regionDisplayNames = new Map<string, Intl.DisplayNames>();

function regionNames(lang: string): Intl.DisplayNames {
  let dn = regionDisplayNames.get(lang);
  if (!dn) {
    dn = new Intl.DisplayNames([lang], { type: "region" });
    regionDisplayNames.set(lang, dn);
  }
  return dn;
}

/** A country's ISO code in the reader's language. */
export function localizeCountry(code: string, lang: string): string {
  return regionNames(lang).of(code) ?? code;
}

export function localizeSector(sector: Sector, t: TFunction): string {
  return t(`sectors.${sector}`);
}
