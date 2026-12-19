import { colorForString } from "../lib/palette";
import { useLogo } from "../lib/useLogo";

type Props = {
  logo: string | null;
  ticker: string;
  fallbackText?: string;
  color?: string | null;
  className?: string;
};

export function HoldingBadge({ logo, ticker, fallbackText, color, className = "" }: Props) {
  const { url, onError } = useLogo(logo);
  return (
    <span
      className={`shrink-0 flex items-center justify-center overflow-hidden font-mono font-semibold text-fg ${className}`}
      style={url ? undefined : { backgroundColor: color ?? colorForString(ticker) }}
    >
      {url ? (
        <img
          src={url}
          alt=""
          loading="lazy"
          decoding="async"
          className="size-full object-cover"
          onError={onError}
        />
      ) : (
        (fallbackText ?? ticker.slice(0, 2))
      )}
    </span>
  );
}
