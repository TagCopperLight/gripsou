import { describe, it, expect } from "vitest";

import { escapeHtml, timeTicks, tooltipRow } from "../../src/lib/chartTheme";

const day = (iso: string) => Date.parse(`${iso}T00:00:00Z`);

describe("escapeHtml", () => {
  it("escapes the five HTML-significant characters", () => {
    expect(escapeHtml(`<img src=x onerror=alert(1)>`)).toBe(
      "&lt;img src=x onerror=alert(1)&gt;",
    );
    expect(escapeHtml(`"quoted" & 'single'`)).toBe("&quot;quoted&quot; &amp; &#39;single&#39;");
  });
});

describe("tooltipRow", () => {
  it("escapes an attacker-controlled label instead of injecting it into the tooltip's HTML", () => {
    // ECharts renders a tooltip formatter's result as innerHTML, and category and tag names are user text.
    const row = tooltipRow("#e0605f", `<img src=x onerror=alert(1)>`, "12,00 €");
    expect(row).toContain("&lt;img");
    expect(row).not.toContain("<img");
  });
});

describe("timeTicks", () => {
  it("spans all series with evenly spaced UTC-midnight ticks including both endpoints", () => {
    const ticks = timeTicks(
      [
        { data: [[day("2026-06-07"), 100], [day("2026-12-06"), 200]] },
        { data: [[day("2026-07-01"), null], [day("2026-11-01"), 150]] },
      ],
      3,
    );
    expect(ticks).toEqual([day("2026-06-07"), day("2026-09-06"), day("2026-12-06")]);
  });

  it("drops duplicate days on short spans and handles single-point or empty series", () => {
    expect(timeTicks([{ data: [] }], 3)).toBeUndefined();
    expect(timeTicks([{ data: [[day("2026-12-06"), 100]] }], 3)).toEqual([day("2026-12-06")]);
    expect(
      timeTicks([{ data: [[day("2026-12-05"), 100], [day("2026-12-06"), 110]] }], 5),
    ).toEqual([day("2026-12-05"), day("2026-12-06")]);
  });
});
