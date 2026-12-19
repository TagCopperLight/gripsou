import type { UserPrefs } from "../api/wire";
import { getPrefs } from "./prefs";
import { currencySymbol } from "./currency";

type SignOption = {
  signed?: boolean;
};

type PrefsOption = {
  prefs?: UserPrefs;
};

type SepOptions = PrefsOption & {
  groupSep?: string;
  decimalSep?: string;
};

export type MoneyFormatOptions = SignOption &
  SepOptions & {
    currency?: string;
    currencySymbol?: string;
    currencyPosition?: "before" | "after";
    fractionDigits?: number;
    compact?: boolean;
  };

export type PercentFormatOptions = SignOption &
  SepOptions & {
    fractionDigits?: number;
  };

type RenderOptions = {
  style: "decimal" | "percent";
  groupSep: string;
  decimalSep: string;
  minFrac: number;
  maxFrac: number;
  signed: boolean;
  compact?: boolean;
};

const numberFormats = new Map<string, Intl.NumberFormat>();

function numberFormat(o: RenderOptions): Intl.NumberFormat {
  const key = `${o.style}:${o.minFrac}:${o.maxFrac}:${o.signed}:${o.compact ?? false}`;
  let formatter = numberFormats.get(key);
  if (!formatter) {
    formatter = new Intl.NumberFormat("en-US", {
      style: o.style,
      useGrouping: "always",
      minimumFractionDigits: o.minFrac,
      maximumFractionDigits: o.maxFrac,
      signDisplay: o.signed ? "exceptZero" : "auto",
      ...(o.compact && { notation: "compact" }),
    });
    if (numberFormats.size >= 32) {
      numberFormats.delete(numberFormats.keys().next().value!);
    }
    numberFormats.set(key, formatter);
  }
  return formatter;
}

function renderParts(
  value: string | number,
  o: RenderOptions,
): { sign: string; body: string } {
  const parts = numberFormat(o).formatToParts(value as unknown as number);

  let sign = "";
  let body = "";
  for (const p of parts) {
    if (p.type === "minusSign" || p.type === "plusSign") sign = p.value;
    else if (p.type === "group") body += o.groupSep;
    else if (p.type === "decimal") body += o.decimalSep;
    else body += p.value;
  }
  return { sign, body };
}

export function formatMaskedMoney(
  value: string | number,
  masked: boolean,
  options?: MoneyFormatOptions,
): string {
  const text = formatMoney(value, options);
  return masked ? "*".repeat(text.length) : text;
}

export function formatMoney(
  value: string | number,
  options: MoneyFormatOptions = {},
): string {
  const p = options.prefs ?? getPrefs();
  const frac = options.fractionDigits ?? p.numberDecimals;
  const compact = options.compact ?? false;
  const { sign, body } = renderParts(value, {
    style: "decimal",
    groupSep: options.groupSep ?? p.numberGroupSep,
    decimalSep: options.decimalSep ?? p.numberDecimalSep,
    minFrac: compact ? 0 : frac,
    maxFrac: compact ? 1 : frac,
    signed: options.signed ?? false,
    compact,
  });
  const symbol =
    options.currencySymbol ?? currencySymbol(options.currency ?? p.currency);
  const position = options.currencyPosition ?? p.currencyPosition;
  const withSymbol =
    position === "before" ? `${symbol}${body}` : `${body} ${symbol}`;
  return `${sign}${withSymbol}`;
}

export function formatQuantity(
  value: string | number,
  options: SepOptions & { fractionDigits?: number } = {},
): string {
  const p = options.prefs ?? getPrefs();
  const { sign, body } = renderParts(value, {
    style: "decimal",
    groupSep: options.groupSep ?? p.numberGroupSep,
    decimalSep: options.decimalSep ?? p.numberDecimalSep,
    minFrac: 0,
    maxFrac: options.fractionDigits ?? 8,
    signed: false,
  });
  return `${sign}${body}`;
}

export function formatPercent(
  value: string | number,
  options: PercentFormatOptions = {},
): string {
  const p = options.prefs ?? getPrefs();
  const { sign, body } = renderParts(value, {
    style: "percent",
    groupSep: options.groupSep ?? p.numberGroupSep,
    decimalSep: options.decimalSep ?? p.numberDecimalSep,
    minFrac: 0,
    maxFrac: options.fractionDigits ?? p.percentDecimals,
    signed: options.signed ?? false,
  });
  return `${sign}${body}`;
}
