import { useState } from "react";
import { colorForString } from "../lib/palette";
import { logoUrl } from "../lib/logo";

type Props = {
  logo: string | null;
  ticker: string;
  fallbackText?: string;
  color?: string | null;
  className?: string;
};

// Brandfetch answers 404 for an unknown brand; remembering failed URLs avoids retrying them across mounts.
const failedLogoUrls = new Set<string>();

export function HoldingBadge({ logo, ticker, fallbackText, color, className = "" }: Props) {
  const url = logoUrl(logo);
  const [failed, setFailed] = useState<string | null>(null);
  const shown = url !== null && url !== failed && !failedLogoUrls.has(url) ? url : null;
  return (
    <span
      className={`shrink-0 flex items-center justify-center overflow-hidden font-mono font-semibold text-fg ${className}`}
      style={shown ? undefined : { backgroundColor: color ?? colorForString(ticker) }}
    >
      {shown ? (
        <img
          src={shown}
          alt=""
          loading="lazy"
          decoding="async"
          className="size-full object-cover"
          onError={() => {
            failedLogoUrls.add(shown);
            setFailed(shown);
          }}
        />
      ) : (
        (fallbackText ?? ticker.slice(0, 2))
      )}
    </span>
  );
}
