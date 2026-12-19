import { useTranslation } from "react-i18next";

import { SettingsSurface } from "../../../ui/SettingsSurface";
import { AiModelField } from "./AiModelField";

export function AiServerSurface() {
  const { t } = useTranslation();
  return (
    <SettingsSurface title={t("settings.server.budgetAi")} hint={t("settings.server.budgetAiHint")}>
      <AiModelField />
    </SettingsSurface>
  );
}
