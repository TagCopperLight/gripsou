import type { ReactNode } from "react";

import { Money } from "./Money";
import { usePrefs } from "../auth/context";

type MoneyHintProps = {
  currency: string;
  converted: string | number | null | undefined;
  readerCurrency?: string;
  signed?: boolean;
  side?: "left" | "right";
  children: ReactNode;
};

/** CSS-only hover bubble (no state), so a long list pays no re-render. */
export function MoneyHint(props: MoneyHintProps) {
  if (props.readerCurrency !== undefined) {
    return renderMoneyHint(props, props.readerCurrency);
  }
  return <MoneyHintWithPrefs {...props} />;
}

function MoneyHintWithPrefs(props: MoneyHintProps) {
  return renderMoneyHint(props, usePrefs().currency);
}

function renderMoneyHint(
  { currency, converted, signed = false, side = "left", children }: MoneyHintProps,
  reader: string,
) {
  if (converted == null || currency === reader) return children;
  return (
    <span className="group/hint relative cursor-pointer">
      {children}
      <span
        role="tooltip"
        className={`pointer-events-none absolute top-1/2 z-10 hidden h-6 -translate-y-1/2 items-center justify-center whitespace-nowrap rounded-[6px] bg-surface-3 px-2.25 font-mono text-xs font-normal text-fg group-hover/hint:flex ${
          side === "left" ? "right-full mr-2.5" : "left-full ml-2.5"
        }`}
      >
        <Money value={converted} signed={signed} />
      </span>
    </span>
  );
}
