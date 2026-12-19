export function canonicalDecimal(value: string): string | null {
  const m = /^([+-]?)(\d*)(?:\.(\d*))?$/.exec(value);
  if (!m) return null;
  const [, sign, int, frac = ""] = m;
  if (int === "" && frac === "") return null;
  return `${sign === "-" ? "-" : ""}${int || "0"}${frac ? `.${frac}` : ""}`;
}

type Scaled = { units: bigint; scale: number };

function parse(value: string): Scaled {
  const m = /^(-)?(\d+)(?:\.(\d+))?$/.exec(value.trim());
  if (!m) throw new Error(`not a decimal string: ${value}`);
  const [, negative, intPart, fracPart = ""] = m;
  const magnitude = BigInt(intPart + fracPart);
  return { units: negative ? -magnitude : magnitude, scale: fracPart.length };
}

function rescale(d: Scaled, scale: number): bigint {
  return d.units * 10n ** BigInt(scale - d.scale);
}

function render({ units, scale }: Scaled): string {
  const negative = units < 0n;
  const digits = (negative ? -units : units).toString().padStart(scale + 1, "0");
  const body = scale === 0 ? digits : `${digits.slice(0, -scale)}.${digits.slice(-scale)}`;
  return negative ? `-${body}` : body;
}

export function sumDecimals(values: string[]): string {
  if (values.length === 0) return "0";
  const parsed = values.map(parse);
  const scale = Math.max(...parsed.map((p) => p.scale));
  return render({ units: parsed.reduce((sum, p) => sum + rescale(p, scale), 0n), scale });
}

export function negateDecimal(value: string): string {
  const d = parse(value);
  return render({ units: -d.units, scale: d.scale });
}

export function subtractDecimals(a: string, b: string): string {
  return sumDecimals([a, negateDecimal(b)]);
}

export function multiplyDecimals(a: string, b: string): string {
  const x = parse(a);
  const y = parse(b);
  return render({ units: x.units * y.units, scale: x.scale + y.scale });
}

export function compareDecimals(a: string, b: string): -1 | 0 | 1 {
  const x = parse(a);
  const y = parse(b);
  const scale = Math.max(x.scale, y.scale);
  const diff = rescale(x, scale) - rescale(y, scale);
  return diff < 0n ? -1 : diff > 0n ? 1 : 0;
}

export function normaliseDecimal(raw: string, language: string): string {
  const s = raw.trim();
  if (s.includes(".") && s.includes(",")) return s;
  if ((s.match(/,/g) ?? []).length > 1) return s;
  if (!language.toLowerCase().startsWith("fr")) return s;
  return s.replace(",", ".");
}
