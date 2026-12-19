/** A problem as a dot on the top-right corner of what it marks (the wrapper must be `relative`). */
export function AlertDot({ alert, className = "" }: { alert: "error" | "warning" | null; className?: string }) {
  if (!alert) return null;
  return (
    <span
      data-testid={alert === "error" ? "connection-error-dot" : "connection-warning-dot"}
      className={`absolute -top-0.5 -right-0.5 size-2.5 rounded-full ring-2 transition-colors duration-140 ${alert === "error" ? "bg-red" : "bg-amber"} ${className}`}
    />
  );
}
