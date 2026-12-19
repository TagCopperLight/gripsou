import { useRef, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { X } from "lucide-react";

import { LoadingFrame } from "./LoadingFrame";
import { Modal } from "./Modal";
import { PHONE_SHEET } from "./sheet";

type DialogProps = {
  title: string;
  /** Shown when it differs from the accessible name, e.g. a live preview that must not rename the dialog. */
  heading?: ReactNode;
  subtitle?: ReactNode;
  onClose: () => void;
  children?: ReactNode;
  footer?: ReactNode;
  icon?: ReactNode;
  busy?: boolean;
  size?: DialogSize;
  aside?: ReactNode;
};

type DialogSize = "default" | "medium" | "large" | "wide";

const WIDTHS: Record<DialogSize, string> = {
  default: "w-120",
  medium: "w-132",
  large: "w-160",
  wide: "w-170",
};

/** Behaviour (focus trap, Escape, `busy`) is [`Modal`](./Modal.tsx)'s. While `busy`, every control is off too. */
export function Dialog({
  title, heading, subtitle, onClose, children, footer, icon, busy = false, size = "default", aside,
}: DialogProps) {
  const { t } = useTranslation();
  const body = useRef<HTMLDivElement>(null);
  const actions = useRef<HTMLDivElement>(null);

  return (
    <Modal
      label={title}
      onClose={onClose}
      busy={busy}
      focusWithin={[body, actions]}
      className={`relative ${WIDTHS[size]} max-w-[90vw] max-h-[90vh] bg-surface rounded-3xl flex flex-col ${PHONE_SHEET}`}
    >
      <div className="flex shrink-0 items-center justify-between px-6 pt-6 pb-2 max-md:px-5 max-md:pt-5">
        <div className="flex flex-col gap-1">
          <h2 className="flex items-center gap-2.5 text-xl font-semibold text-fg">
            {icon}
            {heading ?? title}
          </h2>
          {subtitle && <p className="text-sm font-medium text-fg-faint">{subtitle}</p>}
        </div>
        <div className="flex items-center gap-3">
          {aside}
          <button
            type="button"
            onClick={onClose}
            disabled={busy}
            aria-label={t("common.close")}
            className="p-1.5 rounded-lg text-fg-faint hover:bg-surface-2 hover:text-fg transition-colors duration-140 cursor-pointer"
          >
            <X className="size-5" />
          </button>
        </div>
      </div>
      <div ref={body} className="min-h-0 flex-1 overflow-y-auto px-6 py-4 max-md:px-5">
        <LoadingFrame loading={busy}>{children}</LoadingFrame>
      </div>
      {footer && (
        <div ref={actions} className="flex shrink-0 items-center justify-end gap-2 px-6 pb-6 pt-2 max-md:px-5 max-md:pb-5">
          <LoadingFrame loading={busy}>{footer}</LoadingFrame>
        </div>
      )}
    </Modal>
  );
}
