// Client for the ranking of questions by all players' answers (`GET /api/ranking`).

/** A ranked question: its text as stored (with pronunciation hints), the expected answer and all players' counts. */
export interface RankedQuestion {
  question: string;
  expected: string;
  answered: number;
  correct: number;
}

export interface Ranking {
  /** Questions with fewer answers are not ranked. */
  min_answers: number;
  /** Highest share of correct answers first. */
  easiest: RankedQuestion[];
  /** Lowest share of correct answers first; never a question that is among the easiest. */
  hardest: RankedQuestion[];
}

/** The ranking of questions with any of `tags`; all questions when none is given. */
export function rankingUrl(tags: string[]): string {
  return tags.length > 0 ? `/api/ranking?${new URLSearchParams({ tags: tags.join(",") })}` : "/api/ranking";
}

export async function fetchRanking(tags: string[], signal?: AbortSignal): Promise<Ranking> {
  const res = await fetch(rankingUrl(tags), { signal });
  if (!res.ok) throw new Error(`ranking failed: ${res.status}`);
  return res.json();
}
