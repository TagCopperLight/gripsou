import { useState } from "react";

import { TOTP_DIGITS } from "../api/wire";
import { codeDigits } from "../lib/mfa";

type CodeInputProps = {
  value: string;
  onChange: (digits: string) => void;
  ariaLabel: string;
  autoFocus?: boolean;
  invalid?: boolean;
};

export function CodeInput({ value, onChange, ariaLabel, autoFocus, invalid = false }: CodeInputProps) {
  const [focused, setFocused] = useState(false);
  const active = Math.min(value.length, TOTP_DIGITS - 1);

  return (
    <div className="relative">
      <div className="flex justify-between gap-2" aria-hidden="true">
        {Array.from({ length: TOTP_DIGITS }, (_, i) => (
          <span
            key={i}
            className={`flex h-14 flex-1 items-center justify-center rounded-xl bg-surface-2 font-mono text-2xl text-fg transition-shadow duration-140 ${
              invalid ? "ring-1 ring-inset ring-red" : focused && i === active ? "ring-1 ring-inset ring-green" : ""
            }`}
          >
            {value[i] ?? ""}
          </span>
        ))}
      </div>
      <input
        aria-label={ariaLabel}
        aria-invalid={invalid || undefined}
        inputMode="numeric"
        autoComplete="one-time-code"
        autoFocus={autoFocus}
        value={value}
        onChange={(e) => onChange(codeDigits(e.target.value))}
        onPaste={(e) => {
          const pasted = codeDigits(e.clipboardData.getData("text"));
          if (pasted.length === TOTP_DIGITS) {
            e.preventDefault();
            onChange(pasted);
          }
        }}
        onFocus={() => setFocused(true)}
        onBlur={() => setFocused(false)}
        onSelect={(e) => {
          const el = e.currentTarget;
          if (el.selectionStart !== el.value.length) el.setSelectionRange(el.value.length, el.value.length);
        }}
        className="absolute inset-0 h-full w-full cursor-text opacity-0"
      />
    </div>
  );
}
