// The loop of the multiplayer buzzer game (ADR 0051, 0054, 0055, 0057, 0058), independent of React like `Game`: it reads
// the rules and the questions, opens the buzzers, records and judges the answers with the normal mode's speech,
// microphone and judge, listens to whom a chooser names, and feeds the events to the state machine in `multiplayer.ts`.
// Nothing is saved: the answers are judged without a game.

import type { TFunction } from "i18next";

import { speechT } from "../i18n";
import {
  choosePlayer,
  fetchExpected,
  fetchQuestions,
  prepareSpeech,
  submitAnswer,
  type ChoicePlayer,
  type GameSettings,
  type PublicQuestion,
} from "./api";
import {
  AFTER_VERDICT_MS,
  ANSWER_MS,
  browserSupported,
  explainAnswers,
  firstLines,
  RECORD_TAIL_MS,
  rulesRead,
  sayCorrection,
  sleep,
  waitUntilPrepared,
  withExplanations,
  type GameError,
  type GameView,
  type Verdict,
} from "./engine";
import { heardSpeech, Mic } from "./mic";
import {
  BUZZER_MS,
  isOut,
  newGame,
  playerNumber,
  POINTS_RIGHT,
  POINTS_SELF_CHOSEN,
  RIGHT_TO_CHOOSE,
  START_CHANCES,
  step,
  winners,
  type MultiplayerEvent,
  type MultiplayerState,
} from "./multiplayer";
import { loadVolume, Speech } from "./speech";

/** How long the host listens for a choice before saying how to choose (ADR 0054). */
export const CHOICE_INSTRUCTION_MS = 10_000;
/** The longest one spoken choice is recorded for, once the host has said how to choose. */
export const CHOICE_RECORD_MS = 5000;

export type MultiplayerScreen = "setup" | "game" | "end";

/** A question of the game, as the end screen lists it. */
export interface PlayedQuestion {
  questionId: string;
  question: string;
  /** Empty when the judge failed and nobody learned the answer. */
  expected: string;
  /** Who answered it; null: nobody pressed. */
  player: number | null;
  /** null: nobody answered, or the answer couldn't be judged. */
  correct: boolean | null;
  /** What the server heard. */
  given?: string;
  /** The sentence with the correct answer, replaced after the game by why the answer is wrong (ADR 0049). */
  explanation?: string;
  article?: string;
}

export interface MultiplayerGameState {
  screen: MultiplayerScreen;
  /** Of the game being played (or last played); "play again" repeats them. */
  names: string[];
  settings: GameSettings;
  game: MultiplayerState | null;
  questions: PublicQuestion[];
  played: PlayedQuestion[];
  /** The answer is being recorded or judged, or a spoken choice is being understood. */
  status: "listening" | "checking" | null;
  /** What the server heard of the last spoken choice, until the choice is made; null when nothing came back. */
  heard: string | null;
  verdict: Verdict;
  error: GameError;
  starting: boolean;
  /** After Start, while the first questions are being prepared: how far they are, 0–100. */
  preparing: number | null;
  /**
   * The rules popup shown before the first question; null: not shown. `countdown`: ms until it closes by itself,
   * null while that isn't known yet (the reading hasn't started).
   */
  rules: { countdown: number | null } | null;
}

/** The rules the host reads aloud before the first question (ADR 0058). */
export function multiplayerRulesSpeech(): string {
  return [
    speechT("multiplayer.rules.keys", { count: START_CHANCES }),
    speechT("multiplayer.rules.buzzers"),
    speechT("multiplayer.rules.points", { count: POINTS_RIGHT }),
    speechT("multiplayer.rules.choose", { count: RIGHT_TO_CHOOSE }),
    speechT("multiplayer.rules.how"),
    speechT("multiplayer.rules.self", { count: POINTS_SELF_CHOSEN }),
    speechT("multiplayer.rules.end"),
  ].join(" ");
}

/** The bullet points of the rules popup, translated with `t`. */
export function multiplayerRulesItems(t: TFunction): string[] {
  return [
    t("game.multiplayer.rules.keys", { count: START_CHANCES }),
    t("game.multiplayer.rules.buzzers"),
    t("game.multiplayer.rules.points", { points: POINTS_RIGHT }),
    t("game.multiplayer.rules.choose", { count: RIGHT_TO_CHOOSE }),
    t("game.multiplayer.rules.self", { points: POINTS_SELF_CHOSEN }),
    t("game.multiplayer.rules.end"),
  ];
}

/** The winners' names: one, or all the names of a shared win. */
export function winnerNames(state: MultiplayerState): string[] {
  return winners(state.players).map((i) => state.players[i].name);
}

/** Every player of `game`, for `/api/choose`. */
export function choicePlayers(game: MultiplayerState): ChoicePlayer[] {
  return game.players.map((p, i) => ({ number: playerNumber(i), name: p.name, out: isOut(p) }));
}

/**
 * How `chooser` can choose: with exactly two players left, "the opponent" too. When choosing has just `switched` on
 * from the buzzers, it also says the rule, that now whoever answers right chooses (ADR 0055).
 */
export function chooseInstruction(game: MultiplayerState, chooser: number, switched: boolean): string {
  const name = game.players[chooser].name;
  const opponent = game.players.filter((p) => !isOut(p)).length === 2;
  if (switched) {
    return speechT(opponent ? "multiplayer.chooseSwitchedOpponent" : "multiplayer.chooseSwitched", { name });
  }
  return speechT(opponent ? "multiplayer.chooseOpponent" : "multiplayer.choose", { name });
}

export class MultiplayerGame {
  private state: MultiplayerGameState;
  private readonly listeners = new Set<() => void>();
  private readonly speech: Speech | null;
  private readonly mic: Mic;
  private stopped = false;
  private onStop: () => void = () => {};
  private stopSignal = this.newStopSignal();
  /** Resolves the wait for a buzzer press; null when nobody is waited for. */
  private pressed: (() => void) | null = null;
  /** Closes the rules popup and lets the first question start; null when the popup is not shown. */
  private closeRules: (() => void) | null = null;
  /** Counts the games started, so the explanations of an earlier game's wrong answers stop being asked for. */
  private games = 0;

  constructor(private readonly view: GameView) {
    const supported = browserSupported();
    this.state = {
      screen: "setup",
      names: [],
      settings: { count: 0, tags: [] },
      game: null,
      questions: [],
      played: [],
      status: null,
      heard: null,
      verdict: null,
      error: supported ? null : "unsupported",
      starting: false,
      preparing: null,
      rules: null,
    };
    this.speech = supported ? new Speech(() => this.stopped, loadVolume()) : null;
    this.mic = new Mic(() => {});
  }

  subscribe = (listener: () => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  getSnapshot = () => this.state;

  private set(patch: Partial<MultiplayerGameState>) {
    this.state = { ...this.state, ...patch };
    this.listeners.forEach((l) => l());
  }

  private newStopSignal() {
    return new Promise<void>((r) => (this.onStop = r));
  }

  private dispatch(event: MultiplayerEvent) {
    const game = this.state.game;
    if (game) this.set({ game: step(game, event) });
  }

  /** A player's buzzer key or tile; ignored when it doesn't count now. */
  press(player: number) {
    const game = this.state.game;
    if (!game) return;
    const next = step(game, { kind: "press", player });
    if (next === game) return;
    this.set({ game: next });
    this.pressed?.();
  }

  /** Waits for a press that counts, or until `ms` pass; true when someone pressed. */
  private waitForPress(ms: number): Promise<boolean> {
    return new Promise((resolve) => {
      const timer = setTimeout(() => done(false), ms);
      const done = (pressed: boolean) => {
        clearTimeout(timer);
        this.pressed = null;
        resolve(pressed);
      };
      this.pressed = () => done(true);
      void this.stopSignal.then(() => done(false));
    });
  }

  /** Closes the rules popup early and stops reading them; the first question follows. */
  dismissRules() {
    this.closeRules?.();
  }

  /** Shows the rules and reads them aloud until the reading ends, the players close them or the game is stopped. */
  private async showRules(speech: Speech, text: string) {
    const closed = new Promise<void>((resolve) => {
      this.closeRules = () => {
        speech.stop();
        resolve();
      };
    });
    const setCountdown = (countdown: number) => {
      if (this.state.rules) this.set({ rules: { countdown } });
    };
    this.set({ rules: { countdown: null } });
    await Promise.race([rulesRead(() => speech.speak(text, setCountdown), closed, setCountdown), this.stopSignal]);
    this.closeRules = null;
    this.set({ rules: null });
  }

  /** Has the server prepare the spoken form of the rules while the players are on the setup screen (ADR 0058). */
  prepareFixedLines() {
    prepareSpeech([multiplayerRulesSpeech()]).catch(console.error); // they are then prepared when first spoken
  }

  /** Ends any running game (e.g. the page is left) and releases the microphone. */
  stop() {
    this.stopped = true;
    this.onStop();
    this.speech?.stop();
    this.speech?.cancelFetches();
    this.mic.close();
  }

  /** Must be called directly from the click handler (unlocks audio playback). */
  async start(names: string[], settings: GameSettings) {
    if (!this.speech || this.state.starting || this.state.screen === "game") return;
    const speech = this.speech;
    speech.unlock();
    this.stopped = false;
    this.stopSignal = this.newStopSignal();
    this.set({ starting: true, error: null, names, settings });

    try {
      await this.mic.open();
    } catch (e) {
      console.error(e);
      this.set({ starting: false, error: "microphone" });
      return;
    }
    let questions: PublicQuestion[];
    try {
      questions = await fetchQuestions(settings);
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
    const rules = multiplayerRulesSpeech();
    // the first questions are synthesized while the rules are read
    speech.prefetch(rules, ...firstLines(questions));

    this.games++;
    this.set({
      screen: "game",
      game: newGame(names, questions.length),
      questions,
      played: [],
      verdict: null,
      status: null,
      heard: null,
      starting: false,
    });
    await this.showRules(speech, rules);
    while (!this.stopped && this.state.game && this.state.game.turn.kind !== "over") {
      await this.playTurn(speech);
    }
    if (this.stopped) return;
    this.set({ screen: "end" });
    void this.explainWrong();
    const best = winnerNames(this.state.game!);
    const line = best.length === 1
      ? speechT("multiplayer.winner", { name: best[0] })
      : speechT("multiplayer.tie", { names: best.join(", ") });
    void speech.speak(line);
  }

  /** One turn of the current question, from its reading until the game moves to another question or ends. */
  private async playTurn(speech: Speech) {
    const game = this.state.game!;
    const q = this.state.questions[game.question];
    const turn = game.turn;
    switch (turn.kind) {
      case "reading": {
        this.set({ verdict: null });
        this.view.timerReset();
        if (turn.switched) await speech.speak(speechT("multiplayer.buzzersAgain"));
        if (turn.assigned !== null) {
          await speech.speak(speechT("multiplayer.answers", { name: game.players[turn.assigned].name }));
        }
        speech.prefetch(q.question, this.state.questions[game.question + 1]?.question);
        await speech.speak(q.question);
        this.dispatch({ kind: "readingDone" });
        return;
      }
      case "buzzersOpen": {
        void speech.playBuzzersOpen();
        this.view.timerStart(BUZZER_MS);
        const pressed = await this.waitForPress(BUZZER_MS);
        if (this.stopped) return;
        if (pressed) {
          this.view.timerReset();
          const player = this.state.game!.turn;
          if (player.kind === "answering") {
            await speech.speak(speechT("multiplayer.answers", { name: game.players[player.player].name }));
          }
          return;
        }
        this.view.timerStop();
        this.dispatch({ kind: "timeout" });
        await this.revealUnanswered(speech, q);
        return;
      }
      case "answering":
        await this.answer(speech, q, turn.player);
        return;
      case "choosing":
        await this.listenForChoice(speech, turn.chooser, turn.switched);
        return;
      case "revealing":
        this.dispatch({ kind: "next" });
        return;
      case "over":
        return;
    }
  }

  /**
   * The chooser says who answers the next question (ADR 0054). When choosing has just `switched` on from the buzzers,
   * the rule is explained right away (ADR 0055). The microphone listens as soon as the verdict's sound or the host's last
   * line has left the speakers; otherwise the host says how to choose only after CHOICE_INSTRUCTION_MS without a choice,
   * and listens on. A choice the language model finds unclear, or of a player who is out, is answered with a short line,
   * and the host listens again once the line has left the speakers. The screen shows what was heard until the choice is
   * made (ADR 0057).
   */
  private async listenForChoice(speech: Speech, chooser: number, switched: boolean) {
    if (switched) await speech.speak(chooseInstruction(this.state.game!, chooser, true));
    await speech.settled();
    if (this.stopped) return;
    const instructAt = Date.now() + CHOICE_INSTRUCTION_MS;
    let instructed = switched;
    while (!this.stopped) {
      const untilInstruction = instructAt - Date.now();
      if (!instructed && untilInstruction <= 0) {
        await speech.speak(chooseInstruction(this.state.game!, chooser, false));
        await speech.settled();
        instructed = true;
        continue;
      }
      const ms = instructed ? CHOICE_RECORD_MS : untilInstruction;
      const audio = await this.mic.record(ms, RECORD_TAIL_MS, this.stopSignal);
      if (this.stopped) return;
      if (!heardSpeech(audio)) continue;
      const game = this.state.game!;
      this.set({ status: "checking" });
      let chosen: number | null = null;
      try {
        const result = await choosePlayer(audio, playerNumber(chooser), choicePlayers(game));
        chosen = result.player;
        this.set({ heard: result.transcript });
      } catch (e) {
        console.error(e);
        this.set({ heard: null });
      }
      this.set({ status: null });
      if (this.stopped) return;
      const player = game.players.findIndex((_, i) => playerNumber(i) === chosen);
      if (player >= 0 && !isOut(game.players[player])) {
        this.set({ heard: null });
        this.dispatch({ kind: "choose", player });
        return;
      }
      await speech.speak(
        player < 0
          ? speechT("multiplayer.unclear")
          : speechT("multiplayer.chosenOut", { name: game.players[player].name }),
      );
      await speech.settled();
    }
  }

  /** Nobody pressed: the host says so and gives the correct answer. */
  private async revealUnanswered(speech: Speech, q: PublicQuestion) {
    const expected = fetchExpected(q.id).catch((e) => {
      console.error(e);
      return "";
    });
    await speech.speak(speechT("multiplayer.nobody"));
    const answer = await expected;
    if (this.stopped) return;
    this.set({
      played: [
        ...this.state.played,
        { questionId: q.id, question: q.question, expected: answer, player: null, correct: null },
      ],
    });
    if (answer) await speech.speak(answer);
    await sleep(AFTER_VERDICT_MS);
  }

  /** `player` answers question `q`: recording, the judge, then the verdict. */
  private async answer(speech: Speech, q: PublicQuestion, player: number) {
    if (this.stopped) return; // the microphone is closed
    this.set({ status: "listening" });
    this.view.timerStart(ANSWER_MS);
    const audio = await this.mic.record(ANSWER_MS, RECORD_TAIL_MS, this.stopSignal);
    this.view.timerStop();
    if (this.stopped) return;
    this.set({ status: "checking" });
    let result;
    try {
      result = await submitAnswer(q.id, audio, null);
    } catch (e) {
      console.error(e);
      this.dispatch({ kind: "unjudged" });
      this.set({
        status: null,
        verdict: { kind: "error" },
        played: [...this.state.played, { questionId: q.id, question: q.question, expected: "", player, correct: null }],
      });
      await speech.speak(speechT("judgeFailed"));
      await sleep(AFTER_VERDICT_MS);
      return;
    }
    const { correct, expected, explanation, transcript } = result;
    this.dispatch({ kind: "verdict", correct });
    this.set({
      status: null,
      verdict: correct ? { kind: "good" } : { kind: "bad", expected, explanation },
      played: [
        ...this.state.played,
        { questionId: q.id, question: q.question, expected, player, correct, given: transcript, explanation },
      ],
    });
    if (correct) {
      await speech.playGood();
    } else {
      await sayCorrection(speech, result);
      const out = this.state.game!.players[player];
      if (out.chances <= 0) await speech.speak(speechT("multiplayer.out", { name: out.name }));
    }
    await sleep(AFTER_VERDICT_MS);
  }

  /** Asks the server why each wrong answer was wrong, until a new game starts (ADR 0049). */
  private explainWrong() {
    const game = this.games;
    const wrong = this.state.played.flatMap((p, i) => (p.correct === false ? [i] : []));
    const asked = wrong.map((i) => {
      const { questionId, given } = this.state.played[i];
      return { question_id: questionId, transcript: given ?? "" };
    });
    return explainAnswers(asked, null, () => this.games !== game, (indices, found) =>
      this.set({ played: withExplanations(this.state.played, indices.map((k) => wrong[k]), found) }),
    );
  }

  /** Back to the setup, where the players and settings can be changed. */
  backToSetup() {
    if (this.state.starting || this.state.screen === "game") return;
    this.set({ screen: "setup", error: null, game: null });
  }

  /** Plays a new game with the same players and settings. */
  playAgain() {
    this.set({ screen: "setup" });
    return this.start(this.state.names, this.state.settings);
  }
}
