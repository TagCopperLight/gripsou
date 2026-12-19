import { describe, it, expect } from "vitest";
import type { Sector } from "../../src/api/wire";
import { capped, exposure, regionOf, OTHER, STOCKS, type ExposureHolding } from "../../src/lib/exposure";

const fund = (
  key: string,
  value: number,
  countries: [string, number][],
  sectors: [Sector, number][],
): ExposureHolding => ({
  name: key,
  kind: "etf",
  value,
  composition: {
    countries: countries.map(([country, weight]) => ({ country, weight })),
    sectors: sectors.map(([sector, weight]) => ({ sector, weight })),
  },
});

const shares = (slices: { key: string; share: number }[]) =>
  Object.fromEntries(slices.map((s) => [s.key, Number(s.share.toFixed(4))]));

describe("regionOf", () => {
  it("maps known countries to a geographic region", () => {
    expect(regionOf("US")).toBe("northAmerica");
    expect(regionOf("NL")).toBe("europe");
    expect(regionOf("JP")).toBe("asiaPacific");
  });

  it("puts unknown countries, and regions too small to show, in other", () => {
    expect(regionOf("XX")).toBe(OTHER);
    expect(regionOf("BR")).toBe(OTHER);
  });
});

describe("capped", () => {
  const sl = (key: string, share: number) => ({ key, share });

  it("keeps the largest and folds the rest, OTHER included, into OTHER", () => {
    expect(capped([sl("a", 0.5), sl("b", 0.3), sl("c", 0.1), sl(OTHER, 0.1)], 1)).toEqual([
      sl("a", 0.5),
      { key: OTHER, share: 0.5 },
    ]);
  });

  it("leaves short lists alone", () => {
    const short = [sl("a", 0.6), sl(OTHER, 0.4)];
    expect(capped(short, 1)).toBe(short);
  });
});

describe("exposure", () => {
  it("weights each fund's composition by its value", () => {
    const e = exposure([
      fund("A", 300, [["US", 1]], [["information_technology", 1]]),
      fund("B", 100, [["FR", 1]], [["health_care", 1]]),
    ]);
    expect(shares(e.sectors)).toEqual({ information_technology: 0.75, health_care: 0.25 });
    expect(shares(e.regions)).toEqual({ northAmerica: 0.75, europe: 0.25 });
  });

  it("gives a fund's unlisted remainder to other, sorted last", () => {
    const e = exposure([fund("A", 100, [["US", 0.9]], [["information_technology", 0.02]])]);
    expect(e.sectors.map((s) => s.key)).toEqual(["information_technology", OTHER]);
    expect(e.sectors.at(-1)).toMatchObject({ key: OTHER, share: 0.98 });
    expect(e.regions.at(-1)).toMatchObject({ key: OTHER, countries: [] });
    expect(e.regions.at(-1)!.share).toBeCloseTo(0.1);
  });

  it("ignores rounding noise around 100%", () => {
    const e = exposure([fund("A", 100, [["US", 0.9995]], [["information_technology", 1.0004]])]);
    expect(e.regions.map((r) => r.key)).toEqual(["northAmerica"]);
    expect(e.sectors.map((s) => s.key)).toEqual(["information_technology"]);
  });

  it("nests countries under their region with shares of the whole", () => {
    const e = exposure([
      fund("A", 100, [["US", 0.7], ["CA", 0.1], ["FR", 0.2]], [["information_technology", 1]]),
    ]);
    const na = e.regions.find((r) => r.key === "northAmerica")!;
    expect(na.share).toBeCloseTo(0.8);
    expect(shares(na.countries)).toEqual({ US: 0.7, CA: 0.1 });
  });

  it("leaves holdings without data out of sectors and regions only", () => {
    const e = exposure([
      fund("A", 90, [["US", 1]], [["information_technology", 1]]),
      { name: "Stock", kind: "equity", value: 10, composition: null },
    ]);
    expect(shares(e.regions)).toEqual({ northAmerica: 1 });
    expect(shares(e.indices)).toEqual({ [OTHER]: 0.9, [STOCKS]: 0.1 });
    expect(e.covered).toBe(90);
    expect(e.total).toBe(100);
  });

  it("names the holdings sectors and regions leave out, once each", () => {
    const e = exposure([
      fund("A", 90, [["US", 1]], [["information_technology", 1]]),
      { name: "Bitcoin note", kind: "etf", value: 5, composition: null },
      { name: "Bitcoin note", kind: "etf", value: 3, composition: null },
      fund("Bond fund", 2, [], []),
      { name: "Sold", kind: "etf", value: 0, composition: null },
    ]);
    expect(e.uncovered).toEqual(["Bitcoin note", "Bond fund"]);
  });

  it("groups funds by the index they track, stocks together, the rest as other", () => {
    const e = exposure([
      fund("Example MSCI World", 40, [], []),
      fund("Other MSCI World", 20, [], []),
      fund("Example S&P 500", 20, [], []),
      fund("Example Robotics", 10, [], []),
      { name: "Example Corp", kind: "equity", value: 6, composition: null },
      { name: "Other Corp", kind: "equity", value: 4, composition: null },
    ]);
    expect(e.indices.map((s) => s.key)).toEqual(["MSCI World", "S&P 500", STOCKS, OTHER]);
    expect(shares(e.indices)).toEqual({ "MSCI World": 0.6, "S&P 500": 0.2, [STOCKS]: 0.1, [OTHER]: 0.1 });
  });

  it("keeps the top sectors and the top countries of each region", () => {
    const countries: [string, number][] = [
      ["GB", 0.3], ["FR", 0.2], ["CH", 0.15], ["DE", 0.15],
      ["NL", 0.1], ["SE", 0.06], ["DK", 0.04],
    ];
    const sectors: [Sector, number][] = [
      ["information_technology", 0.3], ["financials", 0.2], ["industrials", 0.15], ["health_care", 0.1],
      ["energy", 0.1], ["materials", 0.05], ["utilities", 0.05], ["real_estate", 0.05],
    ];
    const e = exposure([fund("A", 100, countries, sectors)]);
    expect(e.sectors.map((s) => s.key)).toEqual([
      "information_technology", "financials", "industrials", "health_care", "energy", "materials", OTHER,
    ]);
    expect(e.sectors.at(-1)!.share).toBeCloseTo(0.1);
    const europe = e.regions.find((r) => r.key === "europe")!;
    expect(europe.countries).toHaveLength(6);
    expect(europe.countries.at(-1)).toMatchObject({ key: OTHER });
    expect(europe.countries.at(-1)!.share).toBeCloseTo(0.1);
  });

  it("is empty without any data", () => {
    const e = exposure([{ name: "Stock", kind: "equity", value: 10, composition: null }]);
    expect(e.sectors).toEqual([]);
    expect(e.regions).toEqual([]);
    expect(e.indices).toHaveLength(1);
  });
});
