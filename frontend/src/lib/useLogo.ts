import { useState } from "react";
import { logoUrl } from "./logo";

// Brandfetch answers 404 for an unknown brand; remembering failed URLs avoids retrying them across mounts.
const failedLogoUrls = new Set<string>();

/** The logo URL to show, or null once it failed to load; `onError` goes on the `<img>`. */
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
