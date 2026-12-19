import { useTranslation } from "react-i18next";

import { Dialog } from "../../../ui/Dialog";
import { CopyField } from "../../../ui/CopyField";
import type { Provider } from "../../../api/wire";
import { KeyFieldList } from "./KeyFields";
import { AiModelField } from "./AiModelField";
import { useSaveKey } from "./useSaveKey";

/** A provider's keys, and what else it is set up with: a bank's return address, a categoriser's model. Each field saves on its own. */
export function ProviderModal({ provider, onClose }: { provider: Provider; onClose: () => void }) {
  const { t } = useTranslation();
  const save = useSaveKey()(provider.key);
  return (
    <Dialog title={provider.displayName} onClose={onClose} size="medium">
      <div className="flex flex-col gap-5">
        <KeyFieldList fields={provider.fields} save={save} />
        {provider.returnAddress && (
          <CopyField value={provider.returnAddress} label={t("welcome.server.copyAddress")} />
        )}
        {provider.kind === "categorize" && provider.inUse && <AiModelField />}
      </div>
    </Dialog>
  );
}
