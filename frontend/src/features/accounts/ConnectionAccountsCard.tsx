import { useState } from "react";
import { useTranslation } from "react-i18next";

import { Surface } from "../../ui/Surface";
import { ExcludedFootnote, FxAsterisk } from "../../ui/FxNote";
import { useConnections } from "../../api/connections";
import { useFxExcludedCount } from "../../api/holdings";
import { AlertDot } from "../connections/AlertDot";
import { Money } from "../../ui/Money";
import { MaskedMoney } from "../../ui/MaskedMoney";
import { MoneyHint } from "../../ui/MoneyHint";
import { usePrefs } from "../../auth/context";
import { HoldingBadge } from "../../ui/HoldingBadge";
import { EditAccountModal } from "./EditAccountModal";
import { formatShare } from "../../lib/distribution";
import { connectionAlert, flattenConnections } from "../../lib/connectionState";
import { accountTypeLabel, type ConnectionGroup } from "../../lib/accounts";
import type { Account } from "../../api/wire";

type ConnectionAccountsCardProps = {
  group: ConnectionGroup;
  shares: ReadonlyMap<string, number | null>;
  tagCh: number;
  masked: boolean;
  onHover?: (accountId: string | null) => void;
  className?: string;
};

export function ConnectionAccountsCard({ group, shares, tagCh, masked, onHover, className = "" }: ConnectionAccountsCardProps) {
  const { t } = useTranslation();
  const readerCurrency = usePrefs().currency;
  const [editing, setEditing] = useState<Account | null>(null);
  const name = group.sourceName;
  const connections = useConnections();
  const conn = flattenConnections(connections.data ?? []).find((c) => c.id === group.connectionId);
  const hasFxMissing = group.accounts.some((a) => a.fxMissing);
  const excluded = useFxExcludedCount(hasFxMissing ? new Set(group.accounts.map((a) => a.id)) : undefined, hasFxMissing);

  return (
    <Surface className={`p-4 pb-3.5 md:p-5 md:pb-4.5 ${className}`}>
      <div className="flex items-center gap-2.5 pb-[9.5px]">
        <span className="relative shrink-0">
          <HoldingBadge
            logo={group.sourceLogo}
            ticker={name}
            className="size-6 rounded-md text-[10px]"
          />
          <AlertDot alert={conn ? connectionAlert(conn) : null} className="ring-surface" />
        </span>
        <h2 className="text-fg font-semibold text-sm truncate">{name}</h2>
        <MaskedMoney masked={masked} value={group.total} className="ml-auto text-fg font-semibold text-sm whitespace-nowrap" />
      </div>

      {/* Pulled out by the rows' own padding so the hover fill spans the line. */}
      <ul className="-mx-2">
        {group.accounts.map((a) => {
          const share = shares.get(a.id) ?? null;
          const native = a.currency !== readerCurrency && a.valueNative !== null && !a.fxMissing ? a.valueNative : null;
          return (
            <li key={a.id} className="border-t border-surface-2 first:border-t-0">
              <button
                type="button"
                onClick={() => setEditing(a)}
                onMouseEnter={() => onHover?.(a.id)}
                onMouseLeave={() => onHover?.(null)}
                className="grid w-full cursor-pointer grid-cols-[1fr_auto_auto] sm:grid-cols-[1fr_auto_auto_auto] items-center gap-3 rounded-lg py-2.5 pr-2 pl-5 text-left transition-colors duration-140 hover:bg-surface-2 md:grid-cols-[1fr_auto_11rem_8rem]"
              >
                <span className="flex min-w-0 items-baseline gap-2.5 self-baseline">
                  <span className="size-2.5 shrink-0 self-center rounded-[3px]" style={{ background: a.color }} />
                  <span className="truncate text-fg text-[13px]">{a.name}</span>
                </span>
                <span className="hidden box-content pr-1 text-[11px] sm:block" style={{ width: `calc(${tagCh}ch + 1rem)` }}>
                  <span className="rounded-md px-2 py-0.5 bg-surface-3 text-fg-faint whitespace-nowrap">
                    {accountTypeLabel(t, a.typeKey)}
                  </span>
                </span>
                {/* Text cells share a baseline: centring texts of different fonts leaves them a pixel apart. */}
                <span className="flex items-baseline gap-3 self-baseline">
                  {share !== null && (
                    <>
                      <span className="hidden h-1 flex-1 self-center overflow-hidden rounded-full bg-surface-3 md:block">
                        <span className="block h-full" style={{ width: `${share * 100}%`, background: a.color }} />
                      </span>
                      <span className="ml-auto w-12 text-right font-mono text-fg-faint text-[13px]">{formatShare(share, 1)}</span>
                    </>
                  )}
                </span>
                <span className="relative self-baseline text-right whitespace-nowrap max-md:min-w-24">
                  {masked ? (
                    <MaskedMoney masked value={native ?? a.value} currency={native !== null ? a.currency : undefined} className="text-fg text-[13px] whitespace-nowrap" />
                  ) : native !== null ? (
                    <MoneyHint currency={a.currency} converted={a.value}>
                      <Money value={native} currency={a.currency} className="text-fg text-[13px] whitespace-nowrap" />
                    </MoneyHint>
                  ) : (
                    <Money value={a.value} className={`${Number(a.value) < 0 ? "text-red" : "text-fg"} text-[13px] whitespace-nowrap`} />
                  )}
                  {a.fxMissing && <FxAsterisk />}
                </span>
              </button>
            </li>
          );
        })}
      </ul>
      {group.accounts.some((a) => a.fxMissing) && <ExcludedFootnote count={excluded} className="mt-2 px-0.5" />}

      {editing && <EditAccountModal account={editing} onClose={() => setEditing(null)} />}
    </Surface>
  );
}
