import type { ReactNode } from "react";
import { Trans, useTranslation } from "react-i18next";

import { CopyField } from "../../ui/CopyField";
import { Tag } from "../../ui/Tag";
import { Toggle } from "../../ui/Toggle";
import { useSetProviderEnabled } from "../../api/admin";
import type { Provider, ProviderKind } from "../../api/wire";
import { KeyFieldList } from "../settings/server/KeyFields";
import { AiModelField } from "../settings/server/AiModelField";
import { useSaveKey } from "../settings/server/useSaveKey";
import { groupState, KEY_GUIDES, realtimeField, type GroupState, type ServerPart } from "./serverSetup";

/** The providers of `kind` that have keys to set: the others need nothing here. */
export function ServerScreen({
  kind,
  part,
  providers,
}: {
  kind: ProviderKind;
  part: ServerPart;
  providers: Provider[];
}) {
  const { t } = useTranslation();
  const members = providers.filter((p) => p.kind === kind && p.fields.length > 0);
  if (part === "realtime") {
    return members.map((k) => <ProviderRealtime key={k.key} provider={k} />);
  }
  const named = members.length > 1;
  return (
    <>
      <p className="text-sm leading-relaxed text-fg-dim">{t(`welcome.server.${kind}.what`)}</p>
      {members.map((p) => <ProviderKeys key={p.key} provider={p} named={named} />)}
      {kind === "categorize" && groupState(kind, providers) === "ready" && <AiModelField />}
    </>
  );
}

const TAGS: Record<GroupState, { tone: "green" | "neutral"; label: string }> = {
  ready: { tone: "green", label: "welcome.server.state.ready" },
  notSetUp: { tone: "neutral", label: "welcome.server.state.notSetUp" },
  off: { tone: "neutral", label: "welcome.server.state.off" },
};

export function ServerTag({ state }: { state: GroupState }) {
  const { t } = useTranslation();
  return <Tag tone={TAGS[state].tone}>{t(TAGS[state].label)}</Tag>;
}

function ProviderKeys({ provider, named }: { provider: Provider; named: boolean }) {
  const { t } = useTranslation();
  const setEnabled = useSetProviderEnabled();
  const save = useSaveKey()(provider.key);
  const guide = KEY_GUIDES[provider.key];
  const realtime = realtimeField(provider);
  return (
    <div className="flex flex-col gap-4">
      {named && <span className="text-sm font-medium text-fg">{provider.displayName}</span>}
      <div className="flex items-center justify-between gap-4 rounded-xl bg-surface-2 px-4 py-3">
        <span className="text-sm font-medium text-fg">{t(`welcome.server.use.${provider.kind}`, { name: provider.displayName })}</span>
        <Toggle
          aria-label={t(`welcome.server.use.${provider.kind}`, { name: provider.displayName })}
          checked={provider.enabled}
          disabled={setEnabled.isPending}
          offClassName="bg-surface-3"
          onChange={(enabled) => setEnabled.mutate({ key: provider.key, enabled })}
        />
      </div>
      {guide && (
        <div className="flex flex-col gap-3">
          <ol className="flex list-decimal flex-col gap-1.5 pl-5 text-sm leading-relaxed text-fg-dim marker:text-fg-faint">
            {guide.steps.map((step) => (
              <li key={step}>
                <Trans i18nKey={step} components={{ a: <GuideLink href={guide.link} /> }} />
              </li>
            ))}
          </ol>
          {provider.returnAddress && (
            <CopyField value={provider.returnAddress} label={t("welcome.server.copyAddress")} />
          )}
        </div>
      )}
      <KeyFieldList fields={provider.fields.filter((f) => f !== realtime)} save={save} />
    </div>
  );
}

function ProviderRealtime({ provider }: { provider: Provider }) {
  const save = useSaveKey()(provider.key);
  const guide = KEY_GUIDES[provider.key]?.realtime;
  const field = realtimeField(provider);
  if (!guide || !field) return null;
  return (
    <div className="flex flex-col gap-4">
      <p className="text-sm leading-relaxed text-fg-dim">
        <Trans i18nKey={guide.body} components={{ a: <GuideLink href={guide.link} /> }} />
      </p>
      <KeyFieldList fields={[field]} save={save} />
    </div>
  );
}

function GuideLink({ href, children }: { href?: string; children?: ReactNode }) {
  return (
    <a href={href} target="_blank" rel="noreferrer" className="font-medium text-green transition-colors duration-140 hover:text-green-light">
      {children}
    </a>
  );
}
