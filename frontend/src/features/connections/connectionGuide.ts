import type { LucideIcon } from "lucide-react";
import { KeyRound, Landmark } from "lucide-react";
import { POWENS_KEY } from "../../lib/powens";

export type GuidePoint = { icon: LucideIcon; title: string; body: string };

export const PROVIDER_GUIDE: Record<string, GuidePoint[]> = {
  [POWENS_KEY]: [
    { icon: Landmark, title: "powens.guide.psd2.title", body: "powens.guide.psd2.body" },
    { icon: KeyRound, title: "powens.guide.login.title", body: "powens.guide.login.body" },
  ],
};
