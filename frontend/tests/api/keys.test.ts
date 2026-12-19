import { describe, it, expect } from "vitest";
import { keys } from "../../src/api/keys";

// A read site's key must start with the family prefix invalidations use, or they silently miss.
describe("parameterised keys", () => {
  it("omitting the parameter yields the prefix of the parameterised key", () => {
    expect(keys.netWorth("1y").slice(0, 1)).toEqual(keys.netWorth());
    expect(keys.accountSeries("3mo").slice(0, 1)).toEqual(keys.accountSeries());
    expect(keys.transactions({ search: "x" }).slice(0, 1)).toEqual(keys.transactions());
    expect(keys.holdingPrices("h1", "1y").slice(0, 2)).toEqual(keys.holdingPrices("h1"));
    expect(keys.budgetTrend("2026-09").slice(0, 1)).toEqual(keys.budgetTrend());
  });
});
