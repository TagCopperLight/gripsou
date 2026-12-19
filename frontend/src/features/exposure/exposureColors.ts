import type { TFunction } from "i18next";

import { ACCOUNT_PALETTE } from "../../lib/palette";
import { shade } from "../../lib/color";
import { localizeCountry, localizeSector } from "../../lib/composition-i18n";
import { OTHER, STOCKS, type RegionSlice, type Slice } from "../../lib/exposure";
import type { Sector } from "../../api/wire";

const STRIPES = { light: "#5d5955", dark: "#2e2b28" };
const OTHER_COLOR = STRIPES.light;

export type DonutItem = {
  key: string;
  label: string;
  /** Null: no slice, no % (an overdrawn account). */
  share: number | null;
  color: string;
  other?: boolean;
  value?: number | string;
  fxMissing?: boolean;
  children?: DonutItem[];
};

// Past the palette's end, a darker pass keeps neighbours from sharing a colour.
const colorAt = (i: number) => {
  const base = ACCOUNT_PALETTE[i % ACCOUNT_PALETTE.length];
  return i < ACCOUNT_PALETTE.length ? base : shade(base, 1, 2, 0.3);
};

function flatItems<K extends string>(slices: Slice<K>[], label: (s: Slice<K>) => string): DonutItem[] {
  return slices.map((s, i) => ({
    key: s.key,
    label: label(s),
    share: s.share,
    color: s.key === OTHER ? OTHER_COLOR : colorAt(i),
    other: s.key === OTHER,
  }));
}

export function sectorItems(slices: Slice<Sector | typeof OTHER>[], t: TFunction): DonutItem[] {
  return flatItems(slices, (s) => (s.key === OTHER ? t("investments.exposure.other") : localizeSector(s.key, t)));
}

export function indexItems(slices: Slice[], t: TFunction): DonutItem[] {
  return flatItems(slices, (s) =>
    s.key === OTHER || s.key === STOCKS ? t(`investments.exposure.${s.key}`) : s.key,
  );
}

export function regionItems(regions: RegionSlice[], t: TFunction, lang: string): DonutItem[] {
  return regions.map((r, i) => {
    const color = r.key === OTHER ? OTHER_COLOR : colorAt(i);
    return {
      key: r.key,
      label: t(`investments.regions.${r.key}`),
      share: r.share,
      color,
      other: r.key === OTHER,
      children: r.countries.map((c, j) => ({
        key: c.key,
        label: c.key === OTHER ? t("investments.exposure.other") : localizeCountry(c.key, lang),
        share: c.share,
        // A region's own leftover keeps the family's shades: stripes mark leftovers of the whole breakdown only.
        color: shade(color, j, r.countries.length),
      })),
    };
  });
}

export const STRIPE_CSS = `repeating-linear-gradient(45deg, ${STRIPES.light} 0 2px, ${STRIPES.dark} 2px 4px)`;

let pattern: HTMLCanvasElement | null = null;

/** A 6px tile repeats seamlessly at 45°, drawn at the screen's pixel density. */
export function stripePattern() {
  let tile = pattern;
  if (!tile) {
    const dpr = window.devicePixelRatio || 1;
    const size = 6;
    tile = document.createElement("canvas");
    tile.width = tile.height = size * dpr;
    const ctx = tile.getContext("2d");
    if (ctx) {
      const c = STRIPES;
      ctx.scale(dpr, dpr);
      ctx.fillStyle = c.dark;
      ctx.fillRect(0, 0, size, size);
      ctx.strokeStyle = c.light;
      ctx.lineWidth = size / Math.SQRT2 / 2;
      for (const k of [0, size, size * 2]) {
        ctx.beginPath();
        ctx.moveTo(k - size - 1, -1);
        ctx.lineTo(k + 1, size + 1);
        ctx.stroke();
      }
    }
    pattern = tile;
  }
  const dpr = window.devicePixelRatio || 1;
  return { image: tile, repeat: "repeat" as const, scaleX: 1 / dpr, scaleY: 1 / dpr };
}
