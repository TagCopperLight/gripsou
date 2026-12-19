import type { ReactNode } from "react";

export function LoadingFrame({ loading, className, children }: {
  loading: boolean;
  className?: string;
  children: ReactNode;
}) {
  return (
    <fieldset role="none" disabled={loading} className="contents">
      {className === undefined ? children : <div className={className}>{children}</div>}
    </fieldset>
  );
}
