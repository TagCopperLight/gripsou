// The base dataset: one healthy household, generated from a fixed seed and anchored on today.

import type { Composition, Lot, MfaStatus, Session, SessionUser, User } from "../../src/api/wire.ts";
import { DEFAULT_PREFS } from "../../src/api/wire.ts";
import { CATEGORY_SEED } from "./backend.ts";
import { createIds, named, type Ids } from "./ids.ts";
import {
  accountRow,
  cashRow,
  connectionRow,
  lotRow,
  newestFirst,
  type AccountRow,
  type CategoryRow,
  type ConnectionRow,
  type SecurityRow,
  type TagRow,
  type TxnRow,
} from "./rows.ts";
import { DAY_MS, TODAY, daysAgo, money, rng } from "./util.ts";

export type BaseData = {
  ids: Ids;
  user: SessionUser;
  users: User[];
  sessions: Session[];
  mfa: MfaStatus;
  connections: ConnectionRow[];
  accounts: AccountRow[];
  openingCash: Record<string, number>;
  securities: SecurityRow[];
  manualLots: Record<string, Lot[]>;
  txns: TxnRow[];
  categories: CategoryRow[];
  tags: TagRow[];
  fx: { missing: string[]; budget: boolean; rateDown: boolean; reportingFrom: number };
};

export const HISTORY_DAYS = 800;

export const USER_ID = named("user", 1);
export const CHECKING = named("account", 1);
export const SAVINGS = named("account", 2);
export const PEA = named("account", 3);
export const BANK = named("connection", 1);
export const BROKER = named("connection", 2);
export const CW8 = named("security", 1);
export const ESE = named("security", 2);

function categories(ids: Ids): CategoryRow[] {
  const order: Record<string, number> = {};
  return CATEGORY_SEED.map(([name, key, color, icon, kind, systemKey, hint]) => {
    order[kind] = (order[kind] ?? 0) + 1;
    return {
      id: ids.next("category"),
      name,
      defaultKey: key,
      seedKey: key,
      color,
      icon,
      hint,
      kind,
      systemKey,
      archived: false,
      sortOrder: order[kind],
    };
  });
}

export function cat(rows: CategoryRow[], key: string): string {
  const row = rows.find((c) => c.seedKey === key);
  if (!row) throw new Error(`no seeded category ${key}`);
  return row.id;
}

export function closes(seed: number, last: number, drift: number, vol: number): number[] {
  const r = rng(seed);
  const out = new Array<number>(HISTORY_DAYS);
  out[HISTORY_DAYS - 1] = last;
  for (let i = HISTORY_DAYS - 2; i >= 0; i--) {
    const shock = (r() - 0.5) * 2 * vol;
    out[i] = Math.max(1, out[i + 1] / (1 + drift + shock));
  }
  return out.map((p) => Math.round(p * 100) / 100);
}

// Countries by ISO code and sectors by GICS key, as production stores them: the app names them for display.
export const WORLD: Composition = {
  countries: [
    { country: "US", weight: 0.71 },
    { country: "JP", weight: 0.055 },
    { country: "GB", weight: 0.037 },
    { country: "CA", weight: 0.03 },
    { country: "FR", weight: 0.027 },
    { country: "CH", weight: 0.025 },
    { country: "DE", weight: 0.022 },
  ],
  sectors: [
    { sector: "information_technology", weight: 0.26 },
    { sector: "financials", weight: 0.16 },
    { sector: "industrials", weight: 0.11 },
    { sector: "health_care", weight: 0.1 },
    { sector: "consumer_discretionary", weight: 0.16 },
    { sector: "communication_services", weight: 0.08 },
  ],
};

export const SP500: Composition = {
  countries: [{ country: "US", weight: 1 }],
  sectors: [
    { sector: "information_technology", weight: 0.31 },
    { sector: "financials", weight: 0.13 },
    { sector: "health_care", weight: 0.1 },
    { sector: "consumer_discretionary", weight: 0.1 },
    { sector: "communication_services", weight: 0.09 },
    { sector: "industrials", weight: 0.08 },
  ],
};

/** The index of an emerging-markets swap fund, as Amundi gives it (December 2026). */
export const EMERGING: Composition = {
  countries: [
    { country: "TW", weight: 0.258 },
    { country: "CN", weight: 0.21 },
    { country: "KR", weight: 0.181 },
    { country: "IN", weight: 0.148 },
    { country: "BR", weight: 0.037 },
    { country: "ZA", weight: 0.032 },
    { country: "SA", weight: 0.026 },
  ],
  sectors: [
    { sector: "information_technology", weight: 0.381 },
    { sector: "financials", weight: 0.22 },
    { sector: "consumer_discretionary", weight: 0.084 },
    { sector: "industrials", weight: 0.065 },
    { sector: "communication_services", weight: 0.064 },
    { sector: "materials", weight: 0.051 },
    { sector: "health_care", weight: 0.035 },
  ],
};

export function dayIndex(t: number): number {
  return HISTORY_DAYS - 1 - Math.round((TODAY - t) / DAY_MS);
}

type BaseTags = Record<"holidays" | "refundable" | "renovation", string>;

function transactions(ids: Ids, cats: CategoryRow[], tags: BaseTags, securities: SecurityRow[], openingPeaCash: number): TxnRow[] {
  const r = rng(61);
  const rows: TxnRow[] = [];
  const pick = <T,>(xs: T[]) => xs[Math.floor(r() * xs.length)];
  const amt = (lo: number, hi: number) => Math.round((lo + r() * (hi - lo)) * 100) / 100;

  function add(t: number, accountId: string, amount: number, description: string, type: string, categoryKey: string | null, extra: Partial<TxnRow> = {}): TxnRow {
    // Some rows of the last month still wait for a category; "To review" is a state.
    const recent = TODAY - t < 30 * DAY_MS;
    const roll = r();
    let categoryId = categoryKey ? cat(cats, categoryKey) : null;
    let categorySource: TxnRow["categorySource"] = categoryId ? (roll < 0.5 ? "user" : "ai") : null;
    let categoryConfidence = categorySource === "ai" ? money(0.8 + r() * 0.19, 2) : null;
    if (recent && categoryKey && extra.categorySource !== "pair") {
      if (roll < 0.15) {
        categoryId = null;
        categorySource = null;
        categoryConfidence = null;
      }
    }
    const checked = !recent && r() < 0.6;
    const row = cashRow(ids.next("txn"), { t, type, description, amount, accountId, categoryId, categorySource, categoryConfidence, checked, ...extra });
    rows.push(row);
    return row;
  }

  function transfer(t: number, from: string, to: string, amount: number, outText: string, inText: string) {
    const pair = { categorySource: "pair" as const };
    const out = add(t, from, -amount, outText, "transfer", "internal", pair);
    const back = add(t + DAY_MS, to, amount, inText, "transfer", "internal", pair);
    out.pairId = back.id;
    back.pairId = out.id;
  }

  const peaCash = { value: openingPeaCash };
  for (let m = 12; m >= 0; m--) {
    const start = new Date(TODAY);
    start.setUTCDate(1);
    start.setUTCMonth(start.getUTCMonth() - m);
    const base = start.getTime();
    const day = (d: number) => base + (d - 1) * DAY_MS;
    const inPast = (t: number) => t <= TODAY;
    const at = (d: number, f: (t: number) => void) => {
      const t = day(d);
      if (inPast(t)) f(t);
    };

    at(1, (t) => add(t, CHECKING, 2850 + (m % 6 === 0 ? 400 : 0), "VIR SEPA ACME SAS SALAIRE", "transfer", "salary"));
    at(3, (t) => add(t, CHECKING, -950, "PRLV SEPA FONCIA LOYER", "order", "housing"));
    at(5, (t) => add(t, CHECKING, -amt(45, 95), "PRLV SEPA EDF CLIENTS PARTICULIERS", "order", "utilities"));
    at(7, (t) => add(t, CHECKING, -29.99, "PRLV SEPA FREE MOBILE", "order", "internet_phone"));
    at(8, (t) => add(t, CHECKING, -86.4, "CB NAVIGO ANNUEL", "card", "transport"));
    at(9, (t) => add(t, CHECKING, -13.49, "CB NETFLIX.COM", "card", "subscriptions"));
    at(12, (t) => add(t, CHECKING, -10.99, "CB SPOTIFY P1A2B3", "card", "subscriptions"));
    at(14, (t) => add(t, CHECKING, -32.5, "PRLV SEPA MAIF ASSURANCE", "order", "insurance"));
    at(10, (t) => transfer(t, CHECKING, SAVINGS, 300, "VIR VERS LIVRET A", "VIR DEPUIS COMPTE COURANT"));
    at(15, (t) => {
      transfer(t, CHECKING, PEA, 600, "VIR VERS PEA BOURSORAMA", "VIREMENT RECU M CAMILLE MARTIN");
      peaCash.value += 600;
      const buyT = t + 2 * DAY_MS;
      if (!inPast(buyT)) return;
      const sec = securities[m % 2];
      const price = sec.closes[dayIndex(buyT)];
      const fee = 1.99;
      const qty = Math.floor((Math.min(peaCash.value, 600) - fee) / price);
      if (qty <= 0) return;
      peaCash.value -= qty * price + fee;
      rows.push(lotRow(ids.next("txn"), { side: "buy", t: buyT, accountId: PEA, holdingId: sec.id, quantity: qty, unitPrice: price, fee }));
    });

    for (const d of [2, 9, 16, 23, 29]) {
      at(d, (t) => add(t, CHECKING, -amt(28, 115), pick(["CB CARREFOUR MARKET", "CB MONOPRIX PARIS 11", "CB LIDL", "CB BIOCOOP"]), "card", "groceries"));
    }
    for (const d of [4, 11, 18, 25]) {
      at(d, (t) => add(t, CHECKING, -amt(12, 68), pick(["CB LE PETIT BISTROT", "CB UBER EATS", "CB CAFE DES AMIS", "CB DELIVEROO"]), "card", "restaurants"));
    }
    at(20, (t) => add(t, CHECKING, -amt(15, 120), pick(["CB FNAC", "CB AMAZON EU", "CB DECATHLON"]), "card", pick(["shopping", "leisure", "sport"])));
    at(22, (t) => add(t, CHECKING, -amt(25, 60), "CB PHARMACIE DU MARCHE", "card", "health"));
    at(26, (t) => add(t, CHECKING, -60, "RETRAIT DAB 26/", "withdrawal", "cash_withdrawals"));
    if (m === 4) {
      at(6, (t) => add(t, CHECKING, -642.3, "CB AIR FRANCE", "card", "travel", { tagIds: [tags.holidays] }));
      at(19, (t) => add(t, CHECKING, -418, "CB AIRBNB * HMXYZ", "card", "travel", { tagIds: [tags.holidays] }));
    }
    if (m === 2) {
      at(13, (t) => add(t, CHECKING, -89.9, "CB LEROY MERLIN", "card", "home_furniture", { tagIds: [tags.renovation] }));
      at(21, (t) => add(t, CHECKING, 45, "VIR CPAM REMBOURSEMENT", "transfer", "reimbursements", { tagIds: [tags.refundable] }));
    }
    if (m === 9) at(28, (t) => add(t, SAVINGS, 156.12, "INTERETS CREDITEURS", "deposit", "interest"));
  }
  return rows.sort(newestFirst);
}

export function baseData(): BaseData {
  const ids = createIds();
  const cats = categories(ids);
  const tags: TagRow[] = [
    { id: ids.next("tag"), name: "Holidays", color: "#60b4f5" },
    { id: ids.next("tag"), name: "Refundable", color: "#ea945e" },
    { id: ids.next("tag"), name: "Renovation", color: null },
  ];
  const [holidays, refundable, renovation] = tags.map((t) => t.id);
  const securities: SecurityRow[] = [
    { id: CW8, accountId: PEA, ticker: "CW8", name: "Amundi MSCI World UCITS ETF", closes: closes(1, 541.32, 0.0003, 0.012), composition: WORLD },
    { id: ESE, accountId: PEA, ticker: "ESE", name: "BNP Paribas Easy S&P 500 UCITS ETF", closes: closes(2, 28.47, 0.0004, 0.014), composition: SP500 },
  ];
  const openingCash = { [CHECKING]: 2400, [SAVINGS]: 6200, [PEA]: 150 };
  const bank = connectionRow(BANK, "Crédit Mutuel");
  const broker = connectionRow(BROKER, "Boursorama");

  return {
    ids,
    user: {
      id: USER_ID,
      name: "Camille Martin",
      email: "camille@example.com",
      role: "admin",
      prefs: { ...DEFAULT_PREFS },
      welcomeDone: true,
    },
    users: [
      { id: USER_ID, name: "Camille Martin", email: "camille@example.com", role: "admin", joinedAt: daysAgo(420), isSelf: true, avatar: null },
      { id: ids.next("user"), name: "Alex Durand", email: "alex@example.com", role: "user", joinedAt: daysAgo(130), isSelf: false, avatar: null },
    ],
    sessions: [
      { id: ids.next("session"), device: "Firefox on Linux", ip: "192.0.2.14", createdAt: daysAgo(12), lastActiveAt: Date.now(), remembered: true, current: true },
      { id: ids.next("session"), device: "Safari on iPhone", ip: "198.51.100.7", createdAt: daysAgo(40), lastActiveAt: daysAgo(2), remembered: true, current: false },
    ],
    mfa: { totp: false, recoveryRemaining: 0, passkeys: [] },
    connections: [bank, broker],
    accounts: [
      accountRow(CHECKING, bank, { name: "Compte courant", color: "#60b4f5", typeKey: "checking" }),
      accountRow(SAVINGS, bank, { name: "Livret A", color: "#34d399", typeKey: "savings" }),
      accountRow(PEA, broker, { name: "PEA", color: "#cb93e2", typeKey: "pea" }),
    ],
    openingCash,
    securities,
    manualLots: {},
    txns: transactions(ids, cats, { holidays, refundable, renovation }, securities, openingCash[PEA]),
    categories: cats,
    tags,
    fx: { missing: [], budget: false, rateDown: false, reportingFrom: 0 },
  };
}
