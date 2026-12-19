import { useTranslation } from "react-i18next";

import { SettingsSurface } from "../../../ui/SettingsSurface";
import { SettingRow } from "../../../ui/SettingRow";
import { Skeleton, TextBone } from "../../../ui/Skeleton";
import { ProvidersSurface } from "./ProvidersSurface";
import { AiServerSurface } from "./AiServerSurface";
import { AiCostSurface } from "./AiCostSurface";
import { useHealth } from "../../../api/health";

export function SettingsServer() {
  const { t } = useTranslation();
  const health = useHealth();

  return (
    <div className="flex flex-col gap-4 pb-8">
      <SettingsSurface className="md:mt-13" title={t("settings.server.about")}>
        <SettingRow label={t("settings.server.version")}>
          {/* select-all so it is one click to paste into a bug report */}
          {health.isPending ? (
            <Skeleton>
              <TextBone text="text-sm" className="w-12" />
            </Skeleton>
          ) : (
            <span className="block select-all text-sm text-fg-faint">{health.data?.version ?? "—"}</span>
          )}
        </SettingRow>
      </SettingsSurface>
      <ProvidersSurface />
      <AiServerSurface />
      <AiCostSurface />
    </div>
  );
}
