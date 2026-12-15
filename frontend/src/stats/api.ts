// Client for the statistics: the player's own (`GET /api/stats`) and the public ranking (`GET /api/ranking`).

import { HttpError } from "../account/api";

/** Answers to one tag; `tag` null: questions without a tag (or since deleted). */
export interface TagStat {
  tag: string | null;
  answered: number;
  correct: number;
}

export interface Summary {
  games_finished: number;
  /** Games not played to the end. */
  games_interrupted: number;
  answered: number;
  correct: number;
  /** Correct answers per finished game; null before the first finished game. */
  average_score: number | null;
  best_game: { started_at: string; correct: number; answered: number } | null;
}

export interface RecentGame {
  started_at: string;
  correct: number;
  answered: number;
}

/** A question the player answered; the text is the newest answer's copy. */
export interface PlayerQuestion {
  question: string;
  expected: string;
  /** What was heard the last time. */
  last_transcript: string;
  last_correct: boolean;
  answered: number;
  wrong: number;
  last_answered_at: string;
}

export interface PlayerStats {
  summary: Summary;
  /** Oldest first. */
  recent_games: RecentGame[];
  /** Tags with fewer answers are not ranked. */
  min_tag_answers: number;
  tags: TagStat[];
  /** Wrong answers that make a question hard. */
  hard_min_wrong: number;
  /** Wrong answers first, then the most recent. */
  hard_questions: PlayerQuestion[];
  /** Answers, all correct, that make a question mastered. */
  mastered_min_answers: number;
  mastered_questions: PlayerQuestion[];
}

export type Period = "week" | "all";

export interface RankedPlayer {
  /** Equal results share a rank. */
  rank: number;
  name: string;
  answered: number;
  correct: number;
  games: number;
  /** The logged-in player's own row. */
  me: boolean;
}

export interface GlobalQuestion {
  question: string;
  expected: string;
  answered: number;
  correct: number;
  /** Different players who answered it. */
  players: number;
}

export interface Ranking {
  period: Period;
  /** Answers in the period needed to be ranked. */
  min_answers: number;
  players: RankedPlayer[];
  /** null when logged out. `missing`: answers still needed to be ranked. */
  me: { answered: number; missing: number } | null;
  /** Answers a question or tag needs to be listed. */
  min_question_answers: number;
  /** Hardest first. */
  hardest_questions: GlobalQuestion[];
  /** Easiest first. */
  easiest_questions: GlobalQuestion[];
  /** Hardest first. */
  tags: TagStat[];
}

async function getJson<T>(path: string, signal?: AbortSignal): Promise<T> {
  let res: Response;
  try {
    res = await fetch(path, { signal });
  } catch (e) {
    if (signal?.aborted) throw e;
    throw new HttpError(0);
  }
  if (!res.ok) throw new HttpError(res.status);
  return res.json();
}

export const fetchStats = (signal?: AbortSignal) => getJson<PlayerStats>("/api/stats", signal);
export const fetchRanking = (period: Period, signal?: AbortSignal) =>
  getJson<Ranking>(`/api/ranking?period=${encodeURIComponent(period)}`, signal);
