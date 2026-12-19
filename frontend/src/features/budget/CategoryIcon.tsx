import type { CSSProperties } from "react";

import { FilledDot } from "./FilledDot";
import { BUDGET_ICONS } from "./budgetIcons";

type CategoryIconProps = {
  icon: string | null;
  className?: string;
  style?: CSSProperties;
};

export function CategoryIcon({ icon, className, style }: CategoryIconProps) {
  const Icon = (icon && BUDGET_ICONS[icon]) || FilledDot;
  return <Icon className={className} style={style} />;
}
