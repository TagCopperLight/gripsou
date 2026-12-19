import { PHONE_HIDDEN, type Track } from "../../../ui/gridTable";

const TRACKS = {
  transaction: { min: "220px", max: "3fr", phone: { min: "0px", max: "1fr" } },
  date: { min: "111px", phone: null },
  account: { min: "110px", max: "180px", phone: null },
  category: { min: "110px", max: "170px", phone: null },
  tags: { min: "80px", max: "2fr", phone: null },
  checked: { min: "52px", phone: null },
  amount: { min: "7rem", max: "max-content", phone: { min: "max-content" } },
} satisfies Record<string, Track>;

export function gridTracks(showChecked: boolean): Track[] {
  return [
    TRACKS.transaction,
    TRACKS.date,
    TRACKS.account,
    TRACKS.category,
    TRACKS.tags,
    ...(showChecked ? [TRACKS.checked] : []),
    TRACKS.amount,
  ];
}

export const COL_PAD = {
  transaction: "pl-3 pr-4 max-md:pr-3",
  date: `pr-4 ${PHONE_HIDDEN}`,
  account: `pr-4 ${PHONE_HIDDEN}`,
  category: `pr-4 ${PHONE_HIDDEN}`,
  tags: `pr-4 ${PHONE_HIDDEN}`,
  checked: `pl-1 pr-4 ${PHONE_HIDDEN}`,
  amount: "pr-3",
};
