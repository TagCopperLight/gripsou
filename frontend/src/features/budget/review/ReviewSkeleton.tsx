import { useState } from "react";
import { useTranslation } from "react-i18next";

import { Surface } from "../../../ui/Surface";
import { Bone, Skeleton, TextBone } from "../../../ui/Skeleton";
import { AMOUNT_COL, AVATAR_COL, CHIP_COL, GUESS_GROUP, CONFIDENCE_COL, REVIEW_ROW, TEXT_COL } from "./reviewColumns";
import { boneWidths } from "../../../ui/boneWidths";

export function ReviewSkeleton({ queued: queuedNow }: { queued?: number }) {
  const { t } = useTranslation();
  const [queued] = useState(queuedNow);
  const button = "h-9.5 w-20 shrink-0 rounded-xl max-md:h-7 max-md:w-16 max-md:rounded-lg";
  if (queued === 0) {
    return (
      <Surface className="h-55">
        <Skeleton className="flex h-full flex-col items-center justify-center gap-2.5">
          <Bone className="size-10 rounded-xl" />
          <div className="flex flex-col items-center gap-0.5">
            <TextBone text="text-sm" className="w-24" />
            <TextBone text="text-xs" className="w-56" />
          </div>
          <Bone className="mt-1 h-7 w-32 rounded-lg" />
        </Skeleton>
      </Surface>
    );
  }
  const widths = boneWidths(queued ?? 4);
  return (
    <div className="flex flex-col gap-4">
      <div className="flex items-center gap-3 max-md:justify-center">
        <Skeleton>
          <TextBone text="text-sm" className="w-30" />
        </Skeleton>
        <div className="h-1.5 w-1/2 rounded-full bg-surface-2" />
      </div>
      <Surface className="p-6 max-md:p-4">
        <h2 className="mb-4 text-lg font-semibold text-fg">{t("budget.review.title")}</h2>
        <Skeleton className="flex flex-col gap-2">
          {widths.map((w) => (
            <div key={w} className={REVIEW_ROW}>
              <Bone className={`size-8 shrink-0 rounded-lg ${AVATAR_COL}`} />
              <div className={TEXT_COL}>
                <TextBone text="text-sm" style={{ width: `${w}%` }} />
                <TextBone text="text-xs" style={{ width: `${w * 0.6}%` }} />
              </div>
              <span className={`${AMOUNT_COL} flex justify-end`}>
                <TextBone text="text-sm" className="w-18" />
              </span>
              <span className={GUESS_GROUP}>
                <span className={CHIP_COL}>
                  <Bone className="h-6 w-28 rounded-xl max-md:h-4 max-md:w-20" />
                </span>
                <span className={`${CONFIDENCE_COL} flex justify-end`}>
                  <TextBone text="text-sm" className="w-8" />
                </span>
              </span>
              <Bone className={button} />
              <Bone className={button} />
            </div>
          ))}
        </Skeleton>
      </Surface>
    </div>
  );
}
