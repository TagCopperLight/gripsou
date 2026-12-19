import { useTranslation } from "react-i18next";

import { ConfirmDialog } from "../../ui/ConfirmDialog";

type BreakPairModalProps = {
  count: number;
  busy?: boolean;
  onConfirm: () => void;
  onClose: () => void;
};

export function BreakPairModal({ count, busy = false, onConfirm, onClose }: BreakPairModalProps) {
  const { t } = useTranslation();

  return (
    <ConfirmDialog
      tone="warning"
      title={t("budget.transactions.breakPair.title")}
      body={t("budget.transactions.breakPair.body", { count })}
      confirmLabel={t("budget.transactions.breakPair.confirm")}
      busyLabel={t("common.busy.saving")}
      busy={busy}
      onConfirm={onConfirm}
      onClose={onClose}
    />
  );
}
