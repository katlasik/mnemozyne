// The game loop, independent of React: it publishes immutable `GameState` snapshots (rendered by
// GamePage via useSyncExternalStore) and drives the fast-changing visuals — the mic level and the
// timer bar — through `GameView` callbacks so they don't re-render the page 300× a second.
//
// Pausing while the rules or a question are read out, or an answer is recorded, aborts it (it restarts on resume);
// pausing while an answer is being judged lets the verdict through and stops before the next question.

import { speechT } from "../i18n";
import {
  createGame,
  fetchExplanations,
  fetchQuestions,
  fetchReady,
  finishGame,
  prepareSpeech,
  sendReport,
  submitAnswer,
  type AnswerResult,
  type Explanation,
  type GameSettings,
  type PublicQuestion,
  type RoundReady,
  type WrongAnswerToExplain,
} from "./api";
import { Mic, WHISPER_RATE } from "./mic";
import { clampVolume, loadVolume, saveVolume, Speech } from "./speech";

/** The quick games offered on the start screen; they use all questions. */
export const QUICK_GAME_SIZES = [10, 20, 30] as const;
/** The settings before the first game: the smallest quick game, all questions. */
const DEFAULT_SETTINGS: GameSettings = { count: QUICK_GAME_SIZES[0], tags: [] };
/**
 * The round picked as soon as the start screen opens: big enough for every quick game, which plays its first
 * questions. The server prepares a round's spoken texts when it is picked, so they are ready when the game starts.
 */
export const QUICK_ROUND: GameSettings = { count: Math.max(...QUICK_GAME_SIZES), tags: [] };
export const ANSWER_MS = 3000;
/** How long the rules are shown before the first question when they can't be read aloud (unless closed earlier). */
export const RULES_MS = 5000;
/** How many questions are synthesized while the rules are read; each takes the server a second or two. */
export const PREFETCH_AT_START = 2;
/** A game starts once this many of its first questions are prepared on the server; the rest are prepared meanwhile
 * (ADR 0025). */
export const READY_TO_START = 1;
/** How often the server is asked how far the round is prepared while the game waits for it. */
const READY_POLL_MS = 2000;
export const RECORD_TAIL_MS = 400;
export const AFTER_VERDICT_MS = 600;
/** How often the summary asks for the explanations of wrong answers that aren't ready yet, and for how long. */
const EXPLAIN_POLL_MS = 5000;
const EXPLAIN_GIVE_UP_MS = 5 * 60_000;

export type Screen = "start" | "game" | "end";
export type Status = "listening" | "checking" | "paused" | null;
export type Verdict =
  | { kind: "good" }
  | { kind: "bad"; expected: string; explanation?: string }
  | { kind: "error" }
  | null;
export type GameError = "microphone" | "unsupported" | "loadQuestions" | null;

export interface WrongAnswer {
  questionId: string;
  question: string;
  given: string;
  expected: string;
  /** The sentence with the correct answer, replaced after the game by why `given` is wrong (ADR 0049). */
  explanation?: string;
  /** A Polish Wikipedia article title to learn more; comes with the explanation written after the game. */
  article?: string;
}

/** `wrong` with the explanations `found` for its answers at `indices` (in the same order); null leaves one as it is. */
export function withExplanations<T extends Pick<WrongAnswer, "explanation" | "article">>(
  wrong: readonly T[],
  indices: readonly number[],
  found: readonly (Explanation | null)[],
): T[] {
  const updated = [...wrong];
  indices.forEach((i, k) => {
    const explained = found[k];
    if (explained) updated[i] = { ...updated[i], explanation: explained.explanation, article: explained.article };
  });
  return updated;
}

/**
 * The current question and, once recorded, the answer to it, kept to report it (and, in debug mode, to play it
 * back). It switches to the next question as soon as that one starts, so a report is about what is on screen.
 */
export interface LastAnswer {
  questionId: string;
  question: string;
  /** Empty until the answer has been recorded. */
  audio: Float32Array<ArrayBuffer>;
  /** undefined: the answer has not been (or could not be) judged. */
  transcript?: string;
  /** null: not judged yet, or judging failed. */
  correct: boolean | null;
  explanation?: string;
}

/** A question that is being read out or waits for its answer: nothing recorded or judged yet. */
export const unansweredQuestion = (q: PublicQuestion): LastAnswer => ({
  questionId: q.id,
  question: q.question,
  audio: new Float32Array(0),
  correct: null,
});

export type ReportStatus = "sending" | "sent" | "failed" | null;

/**
 * The report state when question `q` starts being read out: reports are about it from now on. A new
 * question starts with no report status; a question replayed after a pause keeps it (e.g. "sent").
 */
export function questionStarted(
  q: PublicQuestion,
  current: { lastAnswer: LastAnswer | null; reportStatus: ReportStatus },
): { lastAnswer: LastAnswer; reportStatus: ReportStatus } {
  const sameQuestion = current.lastAnswer?.questionId === q.id;
  return { lastAnswer: unansweredQuestion(q), reportStatus: sameQuestion ? current.reportStatus : null };
}

const DEBUG_KEY = "mnemozyne.debug";

/** Debug mode exists only on the Vite dev server; it is remembered between visits. */
export function loadDebug(
  storage: Pick<Storage, "getItem"> | undefined = globalThis.localStorage,
  dev: boolean = import.meta.env.DEV,
): boolean {
  try {
    return dev && storage?.getItem(DEBUG_KEY) === "1";
  } catch {
    return false; // storage blocked (e.g. private mode)
  }
}

export function saveDebug(
  debug: boolean,
  storage: Pick<Storage, "setItem" | "removeItem"> | undefined = globalThis.localStorage,
) {
  try {
    if (debug) storage?.setItem(DEBUG_KEY, "1");
    else storage?.removeItem(DEBUG_KEY);
  } catch {
    // storage blocked: the setting just isn't remembered
  }
}

export interface GameState {
  screen: Screen;
  /** Of the game being played (or last played); "play again" repeats them. */
  settings: GameSettings;
  questions: PublicQuestion[];
  index: number;
  score: number;
  wrong: WrongAnswer[];
  playing: boolean;
  paused: boolean;
  status: Status;
  /** Mic level indicator lit (recording). */
  listening: boolean;
  /** undefined: nothing yet; "": the player said nothing. */
  transcript: string | undefined;
  verdict: Verdict;
  error: GameError;
  starting: boolean;
  /** After Start, while the first questions are being prepared: how far they are, 0–100. */
  preparing: number | null;
  /** Voice and tone volume, 0..1; remembered between visits. */
  volume: number;
  /** Dev only: shows what Whisper heard and keeps the question readable while paused. */
  debug: boolean;
  lastAnswer: LastAnswer | null;
  /** Of the report about `lastAnswer`. */
  reportStatus: ReportStatus;
  /** The rules popup shown before the first question; null: not shown. */
  rules: RulesShown | null;
  /** The answered questions of this game, in question order. */
  answers: AnswerRecord[];
  /** Index in `answers` of the past question shown instead of the current one (the game is paused). */
  reviewing: number | null;
}

/** The rules popup while it is shown. */
export interface RulesShown {
  saved: boolean;
  /** How long until the popup closes by itself, in ms, from when this was set; null: not known yet. */
  countdown: number | null;
}

/** One answered question. */
export interface AnswerRecord {
  question: string;
  /** null: the server could not judge the answer. */
  result: AnswerResult | null;
}

export type DotState = "good" | "bad" | "unjudged" | "current" | "upcoming";

/** How the progress dot of question `i` looks; an answered question wins over the current one. */
export function dotState(i: number, answers: readonly AnswerRecord[], current: number): DotState {
  const answer = answers[i];
  if (answer) return answer.result === null ? "unjudged" : answer.result.correct ? "good" : "bad";
  return i === current ? "current" : "upcoming";
}

/** What "read again" says in a review: the question, then the expected answer if the answer was judged. */
export function rereadLines({ question, result }: AnswerRecord): string[] {
  return result ? [question, result.expected] : [question];
}

/**
 * A round picked for `ahead` can be played with `settings`: the same tags, both from the player's mistakes or
 * neither, and at least as many questions.
 */
export function roundCovers(ahead: GameSettings, settings: GameSettings): boolean {
  const sorted = (tags: string[]) => [...tags].sort().join("\n");
  return ahead.count >= settings.count && sorted(ahead.tags) === sorted(settings.tags)
    && !!ahead.mistakes === !!settings.mistakes;
}

/** The questions a game of `questions` waits for before it starts: the first READY_TO_START, or all in a short one. */
export function questionsToPrepare<T>(questions: readonly T[]): T[] {
  return questions.slice(0, READY_TO_START);
}

/** The texts to synthesize before the game starts: the first questions, in the order they are read. */
export function firstLines(questions: readonly PublicQuestion[]): string[] {
  return questions.slice(0, PREFETCH_AT_START).map((q) => q.question);
}

/** The rules read aloud before the first question of a game of `questions` questions. */
export function rulesSpeech(questions: number, saved: boolean): string {
  return [
    speechT("rules.questions", { count: questions }),
    speechT("rules.answer", { count: ANSWER_MS / 1000 }),
    speechT("rules.sounds"),
    speechT(saved ? "rules.saved" : "rules.notSaved"),
  ].join(" ");
}

/**
 * The fixed lines a game says, whose spoken forms the server prepares when the start screen opens (ADR 0052): the
 * rules of every quick game and "could not judge". The game summary's line has the score in it, too many variants.
 */
export function fixedLines(): string[] {
  const rules = QUICK_GAME_SIZES.flatMap((n) => [rulesSpeech(n, true), rulesSpeech(n, false)]);
  return [...rules, speechT("judgeFailed")];
}

/**
 * Waits until the rules are over: when `speak` (reading them aloud) ends, or `fallbackMs` after they were shown when
 * they couldn't be read (Piper failed or isn't running); `onFallback` then gets the time left. `closed` (the player
 * started the game) ends the wait at once.
 */
export async function rulesRead(
  speak: () => Promise<boolean>,
  closed: Promise<void>,
  onFallback: (ms: number) => void,
  fallbackMs = RULES_MS,
): Promise<void> {
  const shownAt = Date.now();
  const read = speak().then(async (spoken) => {
    if (spoken) return;
    const left = Math.max(0, fallbackMs - (Date.now() - shownAt));
    onFallback(left);
    await sleep(left);
  });
  await Promise.race([read, closed]);
}

export interface RuleItem {
  key:
    | "game.questionCount"
    | "game.rules.answerTime"
    | "game.rules.speakAfterQuestion"
    | "game.rules.saved"
    | "game.rules.notSaved";
  values: Record<string, number>;
}

/** The bullet points of the rules popup for a game of `questions` questions. */
export function rulesItems(questions: number, saved: boolean): RuleItem[] {
  return [
    { key: "game.questionCount", values: { count: questions } },
    { key: "game.rules.answerTime", values: { seconds: ANSWER_MS / 1000 } },
    { key: "game.rules.speakAfterQuestion", values: {} },
    { key: saved ? "game.rules.saved" : "game.rules.notSaved", values: {} },
  ];
}

export interface GameView {
  level(level: number): void;
  timerStart(ms: number): void;
  /** Freezes the bar where it is (recording ended early). */
  timerStop(): void;
  timerReset(): void;
}

/** Thrown inside a question when it was interrupted by a pause or by stop(). */
const ABORTED = Symbol("aborted");

export const browserSupported = () =>
  typeof window !== "undefined" &&
  "AudioContext" in window &&
  !!navigator.mediaDevices &&
  "AudioWorkletNode" in window;

export const sleep = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));

/**
 * Waits until the round's first questions are prepared on the server, reporting how far they are (null: done). False:
 * the game was `stopped` meanwhile. If the server can't say, the game starts anyway: its questions are then spoken as
 * written.
 */
export async function waitUntilPrepared(
  questions: readonly PublicQuestion[],
  stopped: () => boolean,
  progress: (percent: number | null) => void,
): Promise<boolean> {
  const ids = questionsToPrepare(questions).map((q) => q.id);
  for (;;) {
    let { ready, percent }: RoundReady = { ready: ids.length, percent: 100 };
    try {
      ({ ready, percent } = await fetchReady(ids));
    } catch (e) {
      console.error(e);
    }
    if (stopped() || ready >= ids.length) {
      progress(null);
      return !stopped();
    }
    progress(percent);
    await sleep(READY_POLL_MS);
  }
}

/**
 * Asks the server why each of the `answers` was wrong until every one is explained, `cancelled()` (a new game started)
 * or `EXPLAIN_GIVE_UP_MS` pass (ADR 0049). `apply` gets the explanations `found` for the answers at `indices`, null for
 * one not ready yet. The summary shows the sentence with the correct answer meanwhile, and keeps it for an answer the
 * server can't explain.
 */
export async function explainAnswers(
  answers: readonly WrongAnswerToExplain[],
  gameId: number | null,
  cancelled: () => boolean,
  apply: (indices: number[], found: (Explanation | null)[]) => void,
) {
  const giveUpAt = Date.now() + EXPLAIN_GIVE_UP_MS;
  let missing = answers.map((_, i) => i);
  while (missing.length > 0) {
    let found: (Explanation | null)[] = [];
    try {
      found = await fetchExplanations(missing.map((i) => answers[i]), gameId);
    } catch (e) {
      console.error(e); // all of them are asked for again after EXPLAIN_POLL_MS
    }
    if (cancelled()) return;
    apply(missing, found);
    missing = missing.filter((_, k) => !found[k]);
    if (missing.length === 0 || Date.now() + EXPLAIN_POLL_MS > giveUpAt) return;
    await sleep(EXPLAIN_POLL_MS);
    if (cancelled()) return;
  }
}

/** After a wrong answer: the horn, then the correct answer. */
export async function sayCorrection(
  speech: Speech,
  { expected, explanation }: Pick<AnswerResult, "expected" | "explanation">,
) {
  // the explanation is a full sentence that already contains the correct answer, so say only one
  const correction = explanation || expected;
  const correctionSpeech = speech.fetch(correction); // synthesize while the horn plays
  await speech.playBad();
  await correctionSpeech;
  await speech.speak(correction);
}

export class Game {
  private state: GameState;
  private readonly listeners = new Set<() => void>();
  private readonly speech: Speech | null;
  private readonly mic: Mic;

  private stopped = false;
  private onAbort: () => void = () => {};
  private abortSignal = this.newAbortSignal();
  private onResume: (() => void) | null = null;
  /** Closes the rules popup and lets the first question start; null when the popup is not shown. */
  private closeRules: (() => void) | null = null;
  /** Counts the times the rules were shown, so the countdown of an earlier showing (cut short by a pause) is dropped. */
  private rulesShown = 0;
  /** Counts "read again" clicks, so that a newer one cuts an older one short. */
  private rereads = 0;
  /** The saved game the answers go to; null: the player is logged out or saving failed. */
  private gameId: number | null = null;
  /** Counts the games started, so the explanations of an earlier game's wrong answers stop being asked for. */
  private games = 0;
  /** The next round, picked before the player starts it (`pickAhead`). */
  private nextRound: { settings: GameSettings; questions: Promise<PublicQuestion[]> } | null = null;

  constructor(private readonly view: GameView) {
    const supported = browserSupported();
    this.state = {
      screen: "start",
      settings: DEFAULT_SETTINGS,
      questions: [],
      index: 0,
      score: 0,
      wrong: [],
      playing: false,
      paused: false,
      status: null,
      listening: false,
      transcript: undefined,
      verdict: null,
      error: supported ? null : "unsupported",
      starting: false,
      preparing: null,
      volume: loadVolume(),
      debug: loadDebug(),
      lastAnswer: null,
      reportStatus: null,
      rules: null,
      answers: [],
      reviewing: null,
    };
    this.speech = supported ? new Speech(() => this.state.paused || this.stopped, this.state.volume) : null;
    this.mic = new Mic((level) => this.view.level(level));
  }

  // --- external store ---

  subscribe = (listener: () => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  getSnapshot = () => this.state;

  private set(patch: Partial<GameState>) {
    this.state = { ...this.state, ...patch };
    this.listeners.forEach((l) => l());
  }

  // --- pause / abort ---

  private newAbortSignal() {
    return new Promise<void>((r) => (this.onAbort = r));
  }

  private get interrupted() {
    return this.state.paused || this.stopped;
  }

  private checkInterrupted() {
    if (this.interrupted) throw ABORTED;
  }

  setVolume(volume: number) {
    const v = clampVolume(volume);
    this.speech?.setVolume(v);
    saveVolume(v);
    this.set({ volume: v });
  }

  togglePause() {
    this.setPaused(!this.state.paused);
  }

  pause() {
    this.setPaused(true);
  }

  // --- debug tools and reports ---

  setDebug(debug: boolean) {
    saveDebug(debug);
    this.set({ debug });
  }

  playLastRecording() {
    const last = this.state.lastAnswer;
    if (last) void this.speech?.playRecording(last.audio, WHISPER_RATE);
  }

  /** Sends `note` about the last answer, with its recording, to the server. */
  async report(note: string) {
    const last = this.state.lastAnswer;
    if (!last || this.state.reportStatus === "sending") return;
    this.set({ reportStatus: "sending" });
    try {
      await sendReport({
        question_id: last.questionId,
        transcript: last.transcript,
        correct: last.correct,
        explanation: last.explanation,
        note,
        audio: Array.from(last.audio),
      });
      // the next question may have replaced lastAnswer meanwhile; its status starts fresh
      if (this.state.lastAnswer?.questionId === last.questionId) this.set({ reportStatus: "sent" });
    } catch (e) {
      console.error(e);
      if (this.state.lastAnswer?.questionId === last.questionId) this.set({ reportStatus: "failed" });
    }
  }

  private setPaused(paused: boolean) {
    if (!this.state.playing || this.state.paused === paused) return;
    if (paused) {
      this.set({ paused, status: "paused" });
      this.speech?.stop();
      this.onAbort();
    } else {
      this.abortSignal = this.newAbortSignal();
      this.speech?.stop(); // a review being read out
      this.set({ paused, status: null, reviewing: null });
      this.onResume?.();
    }
  }

  /** Closes the rules popup early and stops reading them; the first question follows. */
  dismissRules() {
    this.closeRules?.();
  }

  /**
   * Shows the rules and reads them aloud until the reading ends or the player closes them. A pause hides them, and
   * they are read again from the start after resume, like a question.
   */
  private async showRules(speech: Speech, text: string, saved: boolean) {
    for (;;) {
      await this.waitIfPaused();
      if (this.stopped) return;
      const shown = ++this.rulesShown;
      const setCountdown = (countdown: number) => {
        if (shown === this.rulesShown && this.state.rules) this.set({ rules: { saved, countdown } });
      };
      let dismissed = false;
      const closed = new Promise<void>((resolve) => {
        this.closeRules = () => {
          dismissed = true;
          speech.stop();
          resolve();
        };
      });
      this.set({ rules: { saved, countdown: null } });
      await Promise.race([rulesRead(() => speech.speak(text, setCountdown), closed, setCountdown), this.abortSignal]);
      this.closeRules = null;
      this.set({ rules: null });
      if (dismissed || !this.interrupted) return;
    }
  }

  /** Pauses the game and shows answered question `i` in place of the current one. It can't be answered again. */
  review(i: number) {
    if (!this.state.playing || i < 0 || i >= this.state.answers.length) return;
    this.setPaused(true);
    this.set({ reviewing: i });
  }

  /** Closes the review and resumes the game. */
  closeReview() {
    this.setPaused(false);
  }

  /** Reads the reviewed question and its expected answer aloud, although the game is paused. */
  async rereadReview() {
    const i = this.state.reviewing;
    const answer = i === null ? undefined : this.state.answers[i];
    if (!answer || !this.speech) return;
    const run = ++this.rereads;
    const cancelled = () => run !== this.rereads || this.state.reviewing !== i || this.stopped;
    for (const line of rereadLines(answer)) {
      await this.speech.speakOnRequest(line, cancelled);
      if (cancelled()) return;
    }
  }

  private waitIfPaused() {
    return this.state.paused ? new Promise<void>((r) => (this.onResume = r)) : Promise.resolve();
  }

  /** Ends any running game (e.g. the page is left) and releases the microphone. */
  stop() {
    this.stopped = true; // also ends waiting for the round (`waitUntilPrepared`)
    if (this.state.playing) {
      this.onAbort();
      this.onResume?.();
    }
    this.speech?.stop();
    this.speech?.cancelFetches();
    this.mic.close();
  }

  // --- game ---

  /** Has the server prepare the spoken forms of the game's fixed lines while the player is on the start screen. */
  prepareFixedLines() {
    prepareSpeech(fixedLines()).catch(console.error); // they are then prepared when first spoken
  }

  /**
   * Picks the next round for `settings` now, so the server prepares its spoken texts while the player is still on
   * the start or end screen. Does nothing when the round already picked can be played with `settings`.
   */
  pickAhead(settings: GameSettings) {
    if (this.nextRound && roundCovers(this.nextRound.settings, settings)) return;
    const questions = fetchQuestions(settings);
    questions.catch(console.error); // takeRound asks again
    this.nextRound = { settings, questions };
  }

  /** The round picked ahead when it can be played with `settings`, otherwise a new one. */
  private async takeRound(settings: GameSettings): Promise<PublicQuestion[]> {
    const ahead = this.nextRound;
    this.nextRound = null;
    if (ahead && roundCovers(ahead.settings, settings)) {
      try {
        return (await ahead.questions).slice(0, settings.count);
      } catch {
        // picking it failed: try once more
      }
    }
    return fetchQuestions(settings);
  }

  /**
   * Must be called directly from the click handler (unlocks audio playback). When `loggedIn`, the game
   * and its answers are saved; if that fails, it is played unsaved. With fewer questions available than
   * `settings.count`, it plays all of them.
   */
  async start(loggedIn: boolean, settings: GameSettings) {
    if (!this.speech || this.state.starting || this.state.playing) return;
    const speech = this.speech;
    speech.unlock();
    this.stopped = false;
    this.abortSignal = this.newAbortSignal(); // a previous stop() resolved the old one
    this.set({ starting: true, error: null, settings });

    try {
      await this.mic.open();
    } catch (e) {
      console.error(e);
      this.set({ starting: false, error: "microphone" });
      return;
    }

    let questions: PublicQuestion[];
    try {
      questions = await this.takeRound(settings);
      if (questions.length === 0) throw new Error("no questions match the settings");
    } catch (e) {
      console.error(e);
      this.set({ starting: false, error: "loadQuestions" });
      return;
    }
    const prepared = await waitUntilPrepared(questions, () => this.stopped, (preparing) => this.set({ preparing }));
    if (!prepared) {
      this.set({ starting: false });
      return;
    }

    this.gameId = null;
    this.games++;
    if (loggedIn) {
      try {
        this.gameId = await createGame();
      } catch (e) {
        console.error(e); // play it unsaved
      }
    }
    const saved = this.gameId !== null;
    const rules = rulesSpeech(questions.length, saved);
    // the first questions are synthesized while the rules are read
    speech.prefetch(rules, ...firstLines(questions));

    this.set({
      screen: "game",
      questions,
      index: 0,
      score: 0,
      wrong: [],
      answers: [],
      reviewing: null,
      playing: true,
      paused: false,
      starting: false,
    });
    await this.showRules(speech, rules, saved);

    while (this.state.index < questions.length) {
      await this.waitIfPaused();
      if (this.stopped) break;
      try {
        await this.playQuestion(speech, questions[this.state.index]);
        this.set({ index: this.state.index + 1 });
      } catch (e) {
        if (e !== ABORTED) throw e;
        this.view.timerReset(); // aborted mid-question: replay it after resume
      }
    }
    if (this.stopped) {
      this.set({ playing: false, paused: false, status: null, listening: false });
      return;
    }
    this.setPaused(false); // a pause during the last verdict shouldn't silence the results
    this.set({ playing: false, screen: "end" });
    this.pickAhead(settings); // for "play again"
    if (this.gameId !== null) finishGame(this.gameId).catch(console.error); // a stopped game stays unfinished
    void this.explainWrong(this.gameId);
    void speech.speak(speechT("gameOver", { score: this.state.score, total: questions.length }));
  }

  /** Asks the server why each wrong answer was wrong, until a new game starts (ADR 0049). */
  private explainWrong(gameId: number | null) {
    const game = this.games;
    const asked = this.state.wrong.map((w) => ({ question_id: w.questionId, transcript: w.given }));
    return explainAnswers(asked, gameId, () => this.games !== game, (indices, found) =>
      this.set({ wrong: withExplanations(this.state.wrong, indices, found) }),
    );
  }

  private async playQuestion(speech: Speech, q: PublicQuestion) {
    const next = this.state.questions[this.state.index + 1];
    this.set({ transcript: undefined, verdict: null, status: this.state.paused ? "paused" : null });
    this.view.timerReset();

    this.set(questionStarted(q, this.state));
    speech.prefetch(q.question, next?.question); // reuses what is already fetched; the next one waits for this one
    await speech.speak(q.question);
    this.checkInterrupted();

    this.set({ status: "listening", listening: true });
    let audio: Float32Array<ArrayBuffer>;
    try {
      this.view.timerStart(ANSWER_MS);
      audio = await this.mic.record(ANSWER_MS, RECORD_TAIL_MS, this.abortSignal);
      this.view.timerStop();
    } finally {
      this.set({ listening: false });
    }
    this.checkInterrupted(); // recording cut short — drop it

    const last: LastAnswer = { ...unansweredQuestion(q), audio };
    this.set({ status: "checking", lastAnswer: last });
    let result;
    try {
      result = await submitAnswer(q.id, audio, this.gameId);
    } catch (e) {
      console.error(e);
      this.set({
        status: this.state.paused ? "paused" : null,
        verdict: { kind: "error" },
        answers: [...this.state.answers, { question: q.question, result: null }],
      });
      await speech.speak(speechT("judgeFailed"));
      await sleep(AFTER_VERDICT_MS);
      return;
    }
    this.set({
      status: this.state.paused ? "paused" : null,
      transcript: result.transcript,
      lastAnswer: { ...last, transcript: result.transcript, correct: result.correct, explanation: result.explanation },
      answers: [...this.state.answers, { question: q.question, result }],
    });

    if (result.correct) {
      this.set({ score: this.state.score + 1, verdict: { kind: "good" } });
      await speech.playGood();
    } else {
      const { expected, explanation } = result;
      this.set({
        wrong: [
          ...this.state.wrong,
          { questionId: q.id, question: q.question, given: result.transcript, expected, explanation },
        ],
        verdict: { kind: "bad", expected, explanation },
      });
      await sayCorrection(speech, result);
    }
    await sleep(AFTER_VERDICT_MS);
  }

  /** Returns to the start screen, where another game can be chosen. */
  backToStart() {
    if (this.state.playing || this.state.starting) return;
    this.set({ screen: "start", error: null });
    this.pickAhead(QUICK_ROUND);
  }

  /** Plays a new game with the same settings. */
  playAgain(loggedIn: boolean) {
    this.set({ screen: "start" });
    return this.start(loggedIn, this.state.settings);
  }
}
