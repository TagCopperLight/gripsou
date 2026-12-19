import { useState } from "react";
import { useTranslation } from "react-i18next";
import { SlidersHorizontal } from "lucide-react";

import { SettingsSurface } from "../../../ui/SettingsSurface";
import { Toggle } from "../../../ui/Toggle";
import { AlertDot } from "../../../ui/AlertDot";
import { IconButton } from "../../../ui/IconButton";
import { CardError } from "../../../ui/CardError";
import { Bone, Skeleton, TextBone } from "../../../ui/Skeleton";
import { HEAD_TEXT } from "../../../ui/gridTable";
import { boneWidths } from "../../../ui/boneWidths";
import { useProviders, useSetProviderEnabled } from "../../../api/admin";
import type { Provider } from "../../../api/wire";
import { groupByKind } from "../../../lib/providers";
import { useErrorToast } from "../../../lib/errorToasts";
import { ProviderModal } from "./ProviderModal";

const GROUPS = "flex flex-col gap-6";
const ROWS = "flex flex-col gap-2";
// As tall as the set-up button, so every row's switch lines up with its name, button or not.
const ROW = "flex h-8 items-center justify-between gap-4";
const HEADING = `mb-2 uppercase ${HEAD_TEXT}`;

/** Every provider, grouped by what it brings in, each with its switch. Its keys open in a modal. */
export function ProvidersSurface() {
  const { t } = useTranslation();
  const query = useProviders();
  const setEnabled = useSetProviderEnabled();
  const [open, setOpen] = useState<string | null>(null);
  useErrorToast(setEnabled.isError && t("settings.server.providers.switchError"));
  const opened = query.data?.find((p) => p.key === open);

  return (
    <SettingsSurface title={t("settings.server.providers.title")}>
      {query.isError ? (
        <CardError onRetry={() => void query.refetch()} className="h-64" />
      ) : query.isPending ? (
        <Skeleton className={GROUPS}>
          {boneWidths(3).map((w) => (
            <div key={w}>
              <TextBone text={HEADING} className="w-28" />
              <div className="flex items-center justify-between gap-6">
                <TextBone text="text-sm" style={{ width: `${w / 3}%` }} />
                <Bone className="h-6 w-11 rounded-full" />
              </div>
            </div>
          ))}
        </Skeleton>
      ) : (
        <div className={GROUPS}>
          {groupByKind(query.data).map(({ kind, providers }) => (
            <section key={kind} aria-label={t(`settings.server.providers.kinds.${kind}`)}>
              <h3 className={HEADING}>{t(`settings.server.providers.kinds.${kind}`)}</h3>
              <div className={ROWS}>
                {providers.map((p) => (
                  <ProviderRow
                    key={p.key}
                    provider={p}
                    busy={setEnabled.isPending && setEnabled.variables?.key === p.key}
                    onSwitch={(enabled) => setEnabled.mutate({ key: p.key, enabled })}
                    onConfigure={() => setOpen(p.key)}
                  />
                ))}
              </div>
            </section>
          ))}
        </div>
      )}
      {opened && <ProviderModal provider={opened} onClose={() => setOpen(null)} />}
    </SettingsSurface>
  );
}

function ProviderRow({ provider, busy, onSwitch, onConfigure }: {
  provider: Provider;
  busy: boolean;
  onSwitch: (enabled: boolean) => void;
  onConfigure: () => void;
}) {
  const { t } = useTranslation();
  // On but useless until its keys are set: the button that leads to them carries the warning.
  const needsKeys = provider.enabled && !provider.ready;
  return (
    <div className={ROW}>
      <span className="min-w-0 truncate text-sm font-medium text-fg">{provider.displayName}</span>
      <div className="flex shrink-0 items-center gap-2">
        {provider.fields.length > 0 && (
          <IconButton
            onClick={onConfigure}
            aria-label={t("settings.server.providers.configure", { name: provider.displayName })}
            title={needsKeys ? t("settings.server.providers.needsKeys") : undefined}
            className={`relative ${needsKeys ? "text-amber" : ""}`}
          >
            <SlidersHorizontal className="size-4" />
            <AlertDot alert={needsKeys ? "warning" : null} className="top-1! right-1! size-2! ring-surface" />
          </IconButton>
        )}
        <Toggle
          aria-label={provider.displayName}
          checked={provider.enabled}
          disabled={busy}
          onChange={onSwitch}
          onClassName={needsKeys ? "bg-amber" : undefined}
        />
      </div>
    </div>
  );
}
