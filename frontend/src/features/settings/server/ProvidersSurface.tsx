import { useTranslation } from "react-i18next";

import { SettingsSurface } from "../../../ui/SettingsSurface";
import { SettingRow } from "../../../ui/SettingRow";
import { Toggle } from "../../../ui/Toggle";
import { Tag } from "../../../ui/Tag";
import { CardError } from "../../../ui/CardError";
import { Bone, Skeleton, TextBone } from "../../../ui/Skeleton";
import { HEAD_TEXT } from "../../../ui/gridTable";
import { boneWidths } from "../../../ui/boneWidths";
import { useProviders, useSetProviderEnabled } from "../../../api/admin";
import type { Provider } from "../../../api/wire";
import { groupByKind } from "../../../lib/providers";
import { useErrorToast } from "../../../lib/errorToasts";
import { KeyFieldList } from "./KeyFields";
import { useSaveKey, type SaveKey } from "./useSaveKey";

const GROUPS = "flex flex-col gap-6";
const ROWS = "flex flex-col divide-y divide-surface-2";
const ROW = "flex flex-col gap-4 py-4 first:pt-0 last:pb-0";
const HEADING = `mb-3 uppercase ${HEAD_TEXT}`;

/** Every provider, grouped by what it brings in, each with its switch and its keys. */
export function ProvidersSurface() {
  const { t } = useTranslation();
  const query = useProviders();
  const setEnabled = useSetProviderEnabled();
  const saveKey = useSaveKey();
  useErrorToast(setEnabled.isError && t("settings.server.providers.switchError"));

  return (
    <SettingsSurface title={t("settings.server.providers.title")} hint={t("settings.server.providers.hint")}>
      {query.isError ? (
        <CardError onRetry={() => void query.refetch()} className="h-64" />
      ) : query.isPending ? (
        <Skeleton className={GROUPS}>
          {boneWidths(3).map((w) => (
            <div key={w}>
              <TextBone text={HEADING} className="w-28" />
              <div className="flex items-center justify-between gap-6">
                <div className="flex flex-1 flex-col gap-1">
                  <TextBone text="text-sm" className="w-24" />
                  <TextBone text="text-xs" style={{ width: `${w}%` }} />
                </div>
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
              {providers.length > 1 && (
                <p className="-mt-2 mb-3 text-xs text-fg-faint">{t(`settings.server.providers.kindHints.${kind}`)}</p>
              )}
              <div className={ROWS}>
                {providers.map((p) => (
                  <ProviderRow
                    key={p.key}
                    provider={p}
                    save={saveKey(p.key)}
                    busy={setEnabled.isPending && setEnabled.variables?.key === p.key}
                    onSwitch={(enabled) => setEnabled.mutate({ key: p.key, enabled })}
                  />
                ))}
              </div>
            </section>
          ))}
        </div>
      )}
    </SettingsSurface>
  );
}

function ProviderRow({ provider, save, busy, onSwitch }: {
  provider: Provider;
  save: SaveKey;
  busy: boolean;
  onSwitch: (enabled: boolean) => void;
}) {
  const { t } = useTranslation();
  const label = (
    <span className="flex flex-wrap items-center gap-2">
      {provider.displayName}
      {provider.enabled && !provider.ready && <Tag tone="neutral">{t("settings.server.providers.needsKeys")}</Tag>}
    </span>
  );
  return (
    <div className={ROW}>
      <SettingRow label={label} hint={provider.description}>
        <Toggle aria-label={provider.displayName} checked={provider.enabled} disabled={busy} onChange={onSwitch} />
      </SettingRow>
      {provider.fields.length > 0 && <KeyFieldList fields={provider.fields} save={save} />}
    </div>
  );
}
