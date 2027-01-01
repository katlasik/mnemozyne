export interface PublicQuestion {
  id: string;
  question: string;
}

export interface AnswerResult {
  transcript: string;
  correct: boolean;
  expected: string;
  /** Why the answer is wrong; only on wrong answers, and absent if the judge could not explain. */
  explanation?: string;
}

/** What a game plays: how many questions, from which tags (none: all questions). */
export interface GameSettings {
  count: number;
  tags: string[];
  /** Most of the round from the questions the player last answered wrong (ADR 0048); needs a login. */
  mistakes?: boolean;
}

export function questionsUrl({ count, tags, mistakes }: GameSettings): string {
  const params = new URLSearchParams({ count: String(count) });
  if (tags.length > 0) params.set("tags", tags.join(","));
  if (mistakes) params.set("mistakes", "true");
  return `/api/questions?${params}`;
}

export function mistakesUrl(tags: readonly string[]): string {
  if (tags.length === 0) return "/api/questions/mistakes";
  return `/api/questions/mistakes?${new URLSearchParams({ tags: tags.join(",") })}`;
}

/** How many questions with `tags` (none: all) the logged-in player last answered wrong. */
export async function fetchMistakes(tags: readonly string[], signal?: AbortSignal): Promise<number> {
  const res = await fetch(mistakesUrl(tags), { signal });
  if (!res.ok) throw new Error(`mistakes failed: ${res.status}`);
  const { count }: { count: number } = await res.json();
  return count;
}

export async function fetchQuestions(settings: GameSettings): Promise<PublicQuestion[]> {
  const res = await fetch(questionsUrl(settings));
  if (!res.ok) throw new Error(`questions failed: ${res.status}`);
  return res.json();
}

export function readyUrl(ids: readonly string[]): string {
  return `/api/questions/ready?${new URLSearchParams({ ids: ids.join(",") })}`;
}

/** How far the server has prepared the spoken texts of a round's questions. */
export interface RoundReady {
  /** How many of the questions, from the first, are prepared. */
  ready: number;
  /** How far all of them are, 0–100. */
  percent: number;
}

/** Asks the server to prepare the spoken forms of `texts` now, so their first `/api/tts` says them right (ADR 0052). */
export async function prepareSpeech(texts: readonly string[]): Promise<void> {
  const res = await fetch("/api/speech/prepare", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ texts }),
  });
  if (!res.ok) throw new Error(`speech prepare failed: ${res.status}`);
}

/** How far the questions `ids` are prepared on the server. */
export async function fetchReady(ids: readonly string[]): Promise<RoundReady> {
  const res = await fetch(readyUrl(ids));
  if (!res.ok) throw new Error(`ready failed: ${res.status}`);
  return res.json();
}

/** A tag in use, with how many questions carry it. */
export interface TagCount {
  tag: string;
  count: number;
}

/** Tags in use, sorted by tag. */
export async function fetchTags(signal?: AbortSignal): Promise<TagCount[]> {
  const res = await fetch("/api/tags", { signal });
  if (!res.ok) throw new Error(`tags failed: ${res.status}`);
  return res.json();
}

/** Which services a game needs are up (`GET /api/status`). */
export interface ServiceStatus {
  /** The language model is loaded (it judges the answers and prepares the text for speech). */
  llm: boolean;
  /** The speech synthesizer answers. */
  speech: boolean;
}

export async function fetchStatus(signal?: AbortSignal): Promise<ServiceStatus> {
  const res = await fetch("/api/status", { signal });
  if (!res.ok) throw new Error(`status failed: ${res.status}`);
  return res.json();
}

/** "Something went wrong" with an answer; the server saves it to its database. */
export interface AnswerReport {
  question_id: string;
  transcript?: string;
  /** null: not judged yet, or judging failed. */
  correct: boolean | null;
  explanation?: string;
  note: string;
  /** The recording as sent to /api/answer: mono f32 PCM at 16 kHz; empty when not answered yet. */
  audio: number[];
}

export async function sendReport(report: AnswerReport): Promise<void> {
  const res = await fetch("/api/reports", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(report),
  });
  if (!res.ok) throw new Error(`report failed: ${res.status}`);
}

/** Starts a saved game for the logged-in player; returns its id. */
export async function createGame(): Promise<number> {
  const res = await fetch("/api/games", { method: "POST" });
  if (!res.ok) throw new Error(`create game failed: ${res.status}`);
  const { id } = await res.json();
  return id;
}

export async function finishGame(gameId: number): Promise<void> {
  const res = await fetch(`/api/games/${encodeURIComponent(gameId)}/finish`, { method: "POST" });
  if (!res.ok) throw new Error(`finish game failed: ${res.status}`);
}

/** With a game id the server also saves the answer in that game. */
export function answerUrl(questionId: string, gameId: number | null): string {
  const path = `/api/answer/${encodeURIComponent(questionId)}`;
  return gameId === null ? path : `${path}?${new URLSearchParams({ game: String(gameId) })}`;
}

/** `audio`: mono f32 PCM at 16 kHz. `gameId`: the saved game this answer belongs to, if any. */
export async function submitAnswer(
  id: string,
  audio: Float32Array<ArrayBuffer>,
  gameId: number | null,
): Promise<AnswerResult> {
  const res = await fetch(answerUrl(id, gameId), {
    method: "POST",
    headers: { "Content-Type": "application/octet-stream" },
    body: audio,
  });
  if (!res.ok) throw new Error(`answer failed: ${res.status}`);
  return res.json();
}

/** A player as `/api/choose` gets them: every player of the game, those who are out too. */
export interface ChoicePlayer {
  /** The number on the player's tile. */
  number: number;
  name: string;
  out: boolean;
}

export interface ChoiceResult {
  /** What the server heard. */
  transcript: string;
  /** The number of the player the chooser named, out or not; null when it was unclear. */
  player: number | null;
}

/**
 * Whom the multiplayer chooser named in `audio` (mono f32 PCM at 16 kHz): the server hears it and the language model
 * tells which of `players` it names (ADR 0054).
 */
export async function choosePlayer(
  audio: Float32Array<ArrayBuffer>,
  chooser: number,
  players: readonly ChoicePlayer[],
): Promise<ChoiceResult> {
  const res = await fetch("/api/choose", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ audio: Array.from(audio), chooser, players }),
  });
  if (!res.ok) throw new Error(`choose failed: ${res.status}`);
  return res.json();
}

/** The correct answer to question `id`, for when nobody answered it: the judge is asked about an empty answer. */
export async function fetchExpected(id: string): Promise<string> {
  const res = await fetch("/api/judge", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ id, answer: "" }),
  });
  if (!res.ok) throw new Error(`judge failed: ${res.status}`);
  const verdict: Omit<AnswerResult, "transcript"> = await res.json();
  return verdict.expected;
}

/** A finished game's wrong answer, whose explanation the summary asks for. */
export interface WrongAnswerToExplain {
  question_id: string;
  /** What the server heard, as `submitAnswer` returned it. */
  transcript: string;
}

/** Why an answer was wrong, written by the language model after the game (ADR 0049). */
export interface Explanation {
  explanation: string;
  /** The title of a Polish Wikipedia article about the subject, as the model wrote it; may be empty. */
  article: string;
}

/**
 * The explanations of `answers`, in their order; null for one that isn't ready yet (ask again later) or can't be
 * had. With a game id the server also saves them in that game.
 */
export async function fetchExplanations(
  answers: readonly WrongAnswerToExplain[],
  gameId: number | null,
): Promise<(Explanation | null)[]> {
  const res = await fetch("/api/explanations", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ game: gameId, answers }),
  });
  if (!res.ok) throw new Error(`explanations failed: ${res.status}`);
  return res.json();
}
