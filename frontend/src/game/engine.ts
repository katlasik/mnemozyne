// The game loop, independent of React: it publishes immutable `GameState` snapshots (rendered by
// GamePage via useSyncExternalStore) and drives the fast-changing visuals — the mic level and the
// timer bar — through `GameView` callbacks so they don't re-render the page 300× a second.
//
// Pausing while a question is read out or recorded aborts it (it restarts on resume); pausing while
// an answer is being judged lets the verdict through and stops before the next question.

import { speechT } from "../i18n";
import { fetchQuestions, submitAnswer, type PublicQuestion } from "./api";
import { Mic } from "./mic";
import { Speech } from "./speech";

export const ROUND_SIZE = 40;
export const ANSWER_MS = 3000;
const RECORD_TAIL_MS = 400;
const AFTER_VERDICT_MS = 600;

export type Screen = "start" | "game" | "end";
export type Status = "listening" | "checking" | "paused" | null;
export type Verdict = { kind: "good" } | { kind: "bad"; expected: string } | { kind: "error" } | null;
export type GameError = "microphone" | "unsupported" | "loadQuestions" | null;

export interface WrongAnswer {
  question: string;
  given: string;
  expected: string;
}

export interface GameState {
  screen: Screen;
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
  "speechSynthesis" in window &&
  !!navigator.mediaDevices &&
  "AudioWorkletNode" in window;

const sleep = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));

export class Game {
  private state: GameState;
  private readonly listeners = new Set<() => void>();
  private readonly speech: Speech | null;
  private readonly mic: Mic;

  private stopped = false;
  private onAbort: () => void = () => {};
  private abortSignal = this.newAbortSignal();
  private onResume: (() => void) | null = null;

  constructor(private readonly view: GameView) {
    const supported = browserSupported();
    this.state = {
      screen: "start",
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
    };
    this.speech = supported ? new Speech(() => this.state.paused || this.stopped) : null;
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

  togglePause() {
    this.setPaused(!this.state.paused);
  }

  private setPaused(paused: boolean) {
    if (!this.state.playing || this.state.paused === paused) return;
    if (paused) {
      this.set({ paused, status: "paused" });
      this.speech?.stop();
      this.onAbort();
    } else {
      this.abortSignal = this.newAbortSignal();
      this.set({ paused, status: null });
      this.onResume?.();
    }
  }

  private waitIfPaused() {
    return this.state.paused ? new Promise<void>((r) => (this.onResume = r)) : Promise.resolve();
  }

  /** Ends any running game (e.g. the page is left) and releases the microphone. */
  stop() {
    if (this.state.playing) {
      this.stopped = true;
      this.onAbort();
      this.onResume?.();
    }
    this.speech?.stop();
    this.mic.close();
  }

  // --- game ---

  /** Must be called directly from the click handler (unlocks audio playback). */
  async start() {
    if (!this.speech || this.state.starting || this.state.playing) return;
    const speech = this.speech;
    speech.unlock();
    this.stopped = false;
    this.abortSignal = this.newAbortSignal(); // a previous stop() resolved the old one
    this.set({ starting: true, error: null });

    try {
      await this.mic.open();
    } catch (e) {
      console.error(e);
      this.set({ starting: false, error: "microphone" });
      return;
    }

    let questions: PublicQuestion[];
    try {
      questions = await fetchQuestions();
    } catch (e) {
      console.error(e);
      this.set({ starting: false, error: "loadQuestions" });
      return;
    }

    this.set({
      screen: "game",
      questions,
      index: 0,
      score: 0,
      wrong: [],
      playing: true,
      paused: false,
      starting: false,
    });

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
    void speech.speak(speechT("gameOver", { score: this.state.score, total: questions.length }));
  }

  private async playQuestion(speech: Speech, q: PublicQuestion) {
    const next = this.state.questions[this.state.index + 1];
    this.set({ transcript: undefined, verdict: null, status: this.state.paused ? "paused" : null });
    this.view.timerReset();

    speech.prefetch(next?.question);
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

    this.set({ status: "checking" });
    let result;
    try {
      result = await submitAnswer(q.id, audio);
    } catch (e) {
      console.error(e);
      this.set({ status: this.state.paused ? "paused" : null, verdict: { kind: "error" } });
      await speech.speak(speechT("judgeFailed"));
      await sleep(AFTER_VERDICT_MS);
      return;
    }
    this.set({ status: this.state.paused ? "paused" : null, transcript: result.transcript });

    if (result.correct) {
      this.set({ score: this.state.score + 1, verdict: { kind: "good" } });
      await speech.playGood();
    } else {
      this.set({
        wrong: [...this.state.wrong, { question: q.question, given: result.transcript, expected: result.expected }],
        verdict: { kind: "bad", expected: result.expected },
      });
      const answerSpeech = speech.fetch(result.expected); // synthesize while the horn plays
      await speech.playBad();
      await answerSpeech;
      await speech.speak(result.expected);
    }
    await sleep(AFTER_VERDICT_MS);
  }

  playAgain() {
    this.set({ screen: "start" });
    return this.start();
  }
}
