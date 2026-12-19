import { useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { useErrorToast } from "../../../lib/errorToasts";

import { Select } from "../../../ui/Select";
import { CardError } from "../../../ui/CardError";
import { Bone, Skeleton } from "../../../ui/Skeleton";
import { TextInput } from "../../../ui/TextInput";
import {
  useBudgetAiModels,
  useBudgetAiSettings,
  useSetBudgetAiSettings,
} from "../../../api/budget";

/** The model of the categoriser switched on under Providers: picked from its list, or typed when that list can't be had. */
const FIELD = "flex flex-wrap items-center gap-3 text-sm text-fg max-md:w-full";

export function AiModelField() {
  const { t } = useTranslation();
  const query = useBudgetAiSettings();
  const settings = query.data;
  const save = useSetBudgetAiSettings();
  const models = useBudgetAiModels(settings?.provider ?? null);
  const modelId = useId();
  // Draft tied to the server value it started from: once a save moves the server value, the draft is spent.
  const [draft, setDraft] = useState<{ base: string | null; value: string } | null>(null);

  useErrorToast(save.isError && t("settings.server.budgetAiSaveError"));

  if (query.isError) {
    return <CardError onRetry={() => void query.refetch()} className="h-24" />;
  }
  if (!settings) {
    return (
      <div className={FIELD}>
        <span>{t("settings.server.budgetAiModel")}</span>
        <Skeleton>
          <Bone className="h-9.5 w-72 rounded-xl" />
        </Skeleton>
      </div>
    );
  }
  if (!settings.provider) {
    return <p className="text-sm text-fg-dim">{t("settings.server.budgetAiNone")}</p>;
  }
  const typed = draft && draft.base === settings.model ? draft.value : null;
  const shownModel = typed ?? settings.model ?? settings.defaultModel ?? "";

  const commitModel = () => {
    if (typed === null) return;
    // Blank means the provider's default, which the server stores as no model.
    const next = typed.trim() || null;
    if (next === settings.model) {
      setDraft(null);
      return;
    }
    save.mutate({ model: next });
  };

  return (
    <div className={FIELD}>
      <label htmlFor={modelId} onClick={(e) => e.preventDefault()}>{t("settings.server.budgetAiModel")}</label>
      {models.isError || models.data?.length === 0 ? (
        <TextInput
          id={modelId}
          className="max-w-72 font-mono max-md:min-w-0 max-md:flex-1"
          value={shownModel}
          onChange={(e) => setDraft({ base: settings.model, value: e.target.value })}
          onBlur={commitModel}
          onKeyDown={(e) => {
            if (e.key === "Enter") e.currentTarget.blur();
          }}
        />
      ) : (
        <Select
          id={modelId}
          className="w-72 font-mono max-md:w-auto max-md:min-w-0 max-md:flex-1"
          value={shownModel}
          disabled={!models.data}
          onChange={(m) => {
            if (m !== shownModel) save.mutate({ model: m });
          }}
          // The saved model stays listed even when the provider doesn't offer it, so the control never shows a blank.
          options={[...new Set([shownModel, ...(models.data ?? [])])]
            .filter(Boolean)
            .sort()
            .map((m) => ({ value: m, label: m }))}
        />
      )}
      {models.isError && (
        <p className="w-full text-xs text-fg-faint">{t("settings.server.budgetAiModelsError")}</p>
      )}
    </div>
  );
}
