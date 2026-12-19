import type { CSSProperties, ReactNode } from "react";
import { useTranslation } from "react-i18next";

import { boneWidths } from "./boneWidths";

export function Skeleton({ className = "", children }: { className?: string; children: ReactNode }) {
  const { t } = useTranslation();
  return (
    <div
      role="status"
      aria-busy
      aria-label={t("common.loading")}
      data-testid="skeleton"
      className={`motion-safe:animate-pulse ${className}`}
    >
      {children}
    </div>
  );
}

export function Bone({ className = "", style }: { className?: string; style?: CSSProperties }) {
  return <span aria-hidden className={`bone block ${className}`} style={style} />;
}

export function TextBone({ text, className = "", style }: { text: string; className?: string; style?: CSSProperties }) {
  return (
    <span className={`flex h-lh items-center ${text}`}>
      <Bone className={`h-[0.7em] ${className}`} style={style} />
    </span>
  );
}

export function ChartBone({ className = "", style }: { className?: string; style?: CSSProperties }) {
  return (
    <Skeleton className={className}>
      <Bone className="h-full w-full rounded-xl" style={style} />
    </Skeleton>
  );
}

export function BoneRows({ rows, className = "", children }: {
  rows: number;
  className?: string;
  children: (width: number) => ReactNode;
}) {
  return boneWidths(rows).map((w, i) => (
    <tr key={i} role="row" aria-hidden data-testid="skeleton-row" className={`motion-safe:animate-pulse ${className}`}>
      {children(w)}
    </tr>
  ));
}
