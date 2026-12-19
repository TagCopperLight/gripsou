import type { TFunction } from "i18next";

import { ApiError } from "../api/client";

export function throttleMinutes(err: unknown): number | null {
  return err instanceof ApiError && err.status === 429
    ? Math.max(1, Math.ceil((err.retryAfter ?? 60) / 60))
    : null;
}

export function throttledError(t: TFunction, err: unknown): string | null {
  const minutes = throttleMinutes(err);
  return minutes === null ? null : t("auth.tooManyAttempts", { count: minutes });
}

export function passwordError(t: TFunction, err: unknown, wrongKey = "twoFactor.wrongPassword"): string | null {
  return throttledError(t, err) ?? (err instanceof ApiError && err.status === 400 ? t(wrongKey) : null);
}
