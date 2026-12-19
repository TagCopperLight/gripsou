import { useRef, useState } from "react";
import { isCurrencyRefused, useAuth } from "./context";

export type CurrencyPick = { code: string; state: "fetching" | "refused" } | null;

export function useCurrencyChange() {
  const { prefs, updatePrefs } = useAuth();
  const [pick, setPick] = useState<CurrencyPick>(null);
  const latest = useRef<string | null>(null);

  const change = (code: string) => {
    latest.current = code;
    setPick({ code, state: "fetching" });
    updatePrefs({ currency: code }).then(
      () => latest.current === code && setPick(null),
      (err: unknown) =>
        latest.current === code && setPick(isCurrencyRefused(err) ? { code, state: "refused" } : null),
    );
  };

  return {
    value: pick?.state === "fetching" ? pick.code : prefs.currency,
    pick,
    change,
  };
}
