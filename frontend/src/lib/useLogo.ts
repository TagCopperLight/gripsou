import { useState } from "react";
import { logoUrl } from "./logo";

const failedLogoUrls = new Set<string>();

export function useLogo(logo: string | null | undefined) {
  const url = logoUrl(logo);
  const [failed, setFailed] = useState<string | null>(null);
  const shown = url !== null && url !== failed && !failedLogoUrls.has(url) ? url : null;
  const onError = () => {
    if (shown === null) return;
    failedLogoUrls.add(shown);
    setFailed(shown);
  };
  return { url: shown, onError };
}
