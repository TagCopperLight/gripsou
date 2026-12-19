import type { AiStatus } from "../api/wire";

export function bannerVariant(s: AiStatus | undefined): "failed" | "review" | null {
  if (!s) return null;
  if (s.lastRun?.outcome === "error" && !s.running) return "failed";
  if (s.reviewCount > 0) return "review";
  return null;
}
