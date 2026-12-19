import { createContext, useContext } from "react";
import { ApiError } from "../api/client";
import type { MfaRequired, SessionUser } from "../api/wire";
import type { SecondFactor } from "../api/auth";
import { getPrefs } from "../lib/prefs";
import type { PrefsPatch } from "../lib/prefsPatch";
import type { UserPrefs } from "../api/wire";

export type AuthValue = {
  isAuthenticated: boolean;
  user: SessionUser | null;
  isBootstrapping: boolean;
  prefs: UserPrefs;
  login: (email: string, password: string, remember: boolean) => Promise<MfaRequired | null>;
  loginWithPasskey: (remember: boolean) => Promise<void>;
  verifyLogin: (
    challenge: string,
    code: SecondFactor,
    remember: boolean,
  ) => Promise<void>;
  adoptSession: (token: string, user: SessionUser) => void;
  logout: () => Promise<void>;
  updateUser: (user: SessionUser) => void;
  updatePrefs: (patch: PrefsPatch) => Promise<void>;
};

export const AuthContext = createContext<AuthValue | null>(null);

export function useAuth(): AuthValue {
  const ctx = useContext(AuthContext);
  if (!ctx) throw new Error("useAuth must be used within an AuthProvider");
  return ctx;
}

export function usePrefs(): UserPrefs {
  return useContext(AuthContext)?.prefs ?? getPrefs();
}

export function isCurrencyRefused(err: unknown): boolean {
  return err instanceof ApiError && err.status === 502;
}
