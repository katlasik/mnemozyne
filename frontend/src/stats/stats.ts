// Pure helpers for the statistics and ranking pages.

import type { Period } from "./api";

const LOCALE = "pl-PL";
/** Tags shown under "Najlepiej idzie" and under "Najsłabiej idzie". */
export const RANKED_TAGS = 5;
/** The chart never makes a bar wider than for this many games, so a few games don't give fat bars. */
const MIN_CHART_SLOTS = 10;
/** Share of a bar's slot left empty, split on both sides. */
const BAR_GAP = 0.3;

interface Counts {
  answered: number;
  correct: number;
}

/** Share of correct answers, 0 to 1; null when nothing was answered. */
export const share = ({ answered, correct }: Counts): number | null => (answered > 0 ? correct / answered : null);

/** "76%"; "–" when nothing was answered. */
export function formatPercent(counts: Counts): string {
  const s = share(counts);
  return s === null ? "–" : s.toLocaleString(LOCALE, { style: "percent", maximumFractionDigits: 0 });
}

export const formatNumber = (n: number) => n.toLocaleString(LOCALE, { maximumFractionDigits: 1 });

export const formatDate = (iso: string, timeZone?: string) =>
  new Date(iso).toLocaleDateString(LOCALE, { dateStyle: "medium", timeZone });

/** The ranking's `period` query parameter: all time unless it says the week. */
export const periodParam = (value: string | null): Period => (value === "week" ? "week" : "all");

/** Best share of correct answers first; ties by more answers. */
const byShare = (a: Counts, b: Counts) => (share(b) ?? 0) - (share(a) ?? 0) || b.answered - a.answered;

/**
 * The tags with at least `min` answers, split into the best (best first) and the worst (worst first), at most
 * `n` each and never the same tag in both: with fewer than `2n` ranked tags the better half are the best.
 */
export function splitTags<T extends Counts>(tags: T[], min: number, n = RANKED_TAGS): { best: T[]; worst: T[] } {
  const ranked = tags.filter((t) => t.answered >= min).sort(byShare);
  const bestCount = Math.min(n, Math.ceil(ranked.length / 2));
  return { best: ranked.slice(0, bestCount), worst: ranked.slice(bestCount).slice(-n).reverse() };
}

/** A bar of the recent-games chart; all values are percentages of the plot's width or height. */
export interface Bar {
  /** Left edge of the bar's slot (the hover target) and the slot's width. */
  slotX: number;
  slotWidth: number;
  /** Left edge and width of the drawn bar. */
  x: number;
  width: number;
  /** Top of the bar, from the top of the plot: 0 is 100% correct, 100 is none. */
  y: number;
}

/** Bars for the games, oldest on the left, on a fixed 0–100% scale. */
export function chartBars(games: Counts[]): Bar[] {
  const slotWidth = 100 / Math.max(games.length, MIN_CHART_SLOTS);
  const width = slotWidth * (1 - BAR_GAP);
  return games.map((g, i) => {
    const slotX = i * slotWidth;
    return { slotX, slotWidth, x: slotX + (slotWidth - width) / 2, width, y: 100 - (share(g) ?? 0) * 100 };
  });
}
