import { useSyncExternalStore } from "react";

const PHONE_QUERY = "(max-width: 47.99rem)";

export function isPhone(): boolean {
  return window.matchMedia(PHONE_QUERY).matches;
}

function subscribe(onChange: () => void) {
  const query = window.matchMedia(PHONE_QUERY);
  query.addEventListener("change", onChange);
  return () => query.removeEventListener("change", onChange);
}

export function usePhone(): boolean {
  return useSyncExternalStore(subscribe, isPhone);
}
