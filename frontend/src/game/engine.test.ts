import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import i18n from "../i18n";
import {
  ANSWER_MS,
  dotState,
  firstLines,
  fixedLines,
  loadDebug,
  PREFETCH_AT_START,
  QUICK_GAME_SIZES,
  QUICK_ROUND,
  questionStarted,
  questionsToPrepare,
  READY_TO_START,
  rereadLines,
  roundCovers,
  rulesItems,
  rulesRead,
  RULES_MS,
  rulesSpeech,
  saveDebug,
  unansweredQuestion,
  withExplanations,
  type AnswerRecord,
  type WrongAnswer,
} from "./engine";

describe("rulesSpeech", () => {
  it("says the question count, the answer time, the sounds and, when the game is saved, that it is", () => {
    expect(rulesSpeech(10, true)).toBe(
      "Runda ma 10 pytań. Odpowiadaj na głos, kiedy przeczytam pytanie. Masz na to 3 sekundy. "
        + "Wesoły sygnał znaczy, że odpowiedź jest dobra, a klakson, że zła. Wynik zapiszę w Twoim profilu.",
    );
    expect(rulesSpeech(22, false)).toBe(
      "Runda ma 22 pytania. Odpowiadaj na głos, kiedy przeczytam pytanie. Masz na to 3 sekundy. "
        + "Wesoły sygnał znaczy, że odpowiedź jest dobra, a klakson, że zła.",
    );
  });
});

describe("fixedLines", () => {
  it("has the rules of every quick game, saved and not, and no line twice", () => {
    const lines = fixedLines();
    for (const n of QUICK_GAME_SIZES) {
      expect(lines).toContain(rulesSpeech(n, true));
      expect(lines).toContain(rulesSpeech(n, false));
    }
    expect(new Set(lines).size).toBe(lines.length);
  });
});

describe("rulesRead", () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  /** A reading that ends with `spoken` when `finish` is called. */
  function reading() {
    let finish: (spoken: boolean) => void = () => {};
    const speak = () => new Promise<boolean>((resolve) => (finish = resolve));
    return { speak, finish: (spoken: boolean) => finish(spoken) };
  }
  const never = new Promise<void>(() => {});

  it("waits for the reading to end, however long it takes", async () => {
    const { speak, finish } = reading();
    let done = false;
    void rulesRead(speak, never, () => {}).then(() => (done = true));
    await vi.advanceTimersByTimeAsync(RULES_MS * 3);
    expect(done).toBe(false);
    finish(true);
    await vi.advanceTimersByTimeAsync(0);
    expect(done).toBe(true);
  });

  it("ends at once when the player starts the game", async () => {
    const { speak } = reading();
    let start: () => void = () => {};
    const closed = new Promise<void>((resolve) => (start = resolve));
    let done = false;
    void rulesRead(speak, closed, () => {}).then(() => (done = true));
    await vi.advanceTimersByTimeAsync(1000);
    start();
    await vi.advanceTimersByTimeAsync(0);
    expect(done).toBe(true);
  });

  it("falls back to RULES_MS from when the rules were shown when they can't be read", async () => {
    const { speak, finish } = reading();
    const onFallback = vi.fn();
    let done = false;
    void rulesRead(speak, never, onFallback).then(() => (done = true));
    await vi.advanceTimersByTimeAsync(1000);
    finish(false);
    await vi.advanceTimersByTimeAsync(0);
    expect(onFallback).toHaveBeenCalledWith(RULES_MS - 1000);
    await vi.advanceTimersByTimeAsync(RULES_MS - 1001);
    expect(done).toBe(false);
    await vi.advanceTimersByTimeAsync(1);
    expect(done).toBe(true);
  });

  it("ends at once when the reading failed after RULES_MS", async () => {
    const { speak, finish } = reading();
    const onFallback = vi.fn();
    let done = false;
    void rulesRead(speak, never, onFallback).then(() => (done = true));
    await vi.advanceTimersByTimeAsync(RULES_MS + 1000);
    finish(false);
    await vi.advanceTimersByTimeAsync(0);
    expect(onFallback).toHaveBeenCalledWith(0);
    expect(done).toBe(true);
  });
});

describe("rulesItems", () => {
  const texts = (questions: number, saved: boolean) =>
    rulesItems(questions, saved).map((item) => i18n.t(item.key, item.values));

  it("lists the question count, the answer time and how to answer", () => {
    expect(texts(10, true).slice(0, 3)).toEqual([
      "10 pytań",
      `Na odpowiedź masz ${ANSWER_MS / 1000} s`,
      "Odpowiadaj na głos po przeczytaniu pytania",
    ]);
    expect(texts(22, true)[0]).toBe("22 pytania");
    expect(texts(1, true)[0]).toBe("1 pytanie");
  });

  it("says that the game is saved only when it is", () => {
    expect(texts(10, true)[3]).toBe("Wynik zapisze się w Twoim profilu");
    expect(texts(10, false)).toHaveLength(3);
  });
});

describe("progress dots", () => {
  const judged = (correct: boolean): AnswerRecord => ({
    question: "Stolica Francji?",
    result: { transcript: "Paryż", correct, expected: "Paryż" },
  });
  const answers = [judged(true), judged(false), { question: "Q3?", result: null }];

  it("show each answered question's verdict, then the current one, then the upcoming ones", () => {
    expect([0, 1, 2, 3, 4].map((i) => dotState(i, answers, 3))).toEqual([
      "good",
      "bad",
      "unjudged",
      "current",
      "upcoming",
    ]);
  });

  it("show the verdict, not 'current', while the current question's verdict plays", () => {
    expect(dotState(2, answers, 2)).toBe("unjudged");
  });

  it("read again the question and the expected answer, or only the question if it was not judged", () => {
    expect(rereadLines(judged(false))).toEqual(["Stolica Francji?", "Paryż"]);
    expect(rereadLines({ question: "Q3?", result: null })).toEqual(["Q3?"]);
  });
});

describe("questionStarted", () => {
  const first = { id: "q1", question: "Pierwsze?" };
  const second = { id: "q2", question: "Drugie?" };

  it("points reports at the question being read out, before it is answered", () => {
    const answered = { ...unansweredQuestion(first), audio: new Float32Array(16), correct: true, transcript: "tak" };
    const { lastAnswer } = questionStarted(second, { lastAnswer: answered, reportStatus: null });
    expect(lastAnswer).toEqual({ questionId: "q2", question: "Drugie?", audio: new Float32Array(0), correct: null });
  });

  it("starts a new question with no report status", () => {
    const state = { lastAnswer: unansweredQuestion(first), reportStatus: "sent" as const };
    expect(questionStarted(second, state).reportStatus).toBeNull();
  });

  it("keeps the report status when a question is replayed after a pause", () => {
    const state = { lastAnswer: unansweredQuestion(first), reportStatus: "sent" as const };
    expect(questionStarted(first, state).reportStatus).toBe("sent");
  });

  it("works for the first question of a game", () => {
    expect(questionStarted(first, { lastAnswer: null, reportStatus: null }).lastAnswer.questionId).toBe("q1");
  });
});

describe("questionsToPrepare", () => {
  it("waits for the first questions, or all of a shorter game", () => {
    const ids = ["a", "b", "c", "d", "e"];
    expect(questionsToPrepare(ids)).toEqual(ids.slice(0, READY_TO_START));
    expect(questionsToPrepare(ids.slice(0, 1))).toEqual(["a"]);
    expect(questionsToPrepare([])).toEqual([]);
  });
});

describe("firstLines", () => {
  const questions = ["A?", "B?", "C?", "D?"].map((question, i) => ({ id: `q${i}`, question }));

  it("gives the first questions in the order they are read", () => {
    expect(firstLines(questions)).toEqual(["A?", "B?", "C?", "D?"].slice(0, PREFETCH_AT_START));
    expect(firstLines(questions)[0]).toBe("A?");
  });

  it("copes with a game shorter than the prefetch", () => {
    expect(firstLines(questions.slice(0, 1))).toEqual(["A?"]);
    expect(firstLines([])).toEqual([]);
  });
});

describe("roundCovers", () => {
  it("lets every quick game play the round picked when the page opens", () => {
    for (const count of QUICK_GAME_SIZES) expect(roundCovers(QUICK_ROUND, { count, tags: [] })).toBe(true);
  });

  it("needs the same tags in any order and at least as many questions", () => {
    const ahead = { count: 10, tags: ["sport", "historia"] };
    expect(roundCovers(ahead, { count: 10, tags: ["historia", "sport"] })).toBe(true);
    expect(roundCovers(ahead, { count: 11, tags: ["historia", "sport"] })).toBe(false);
    expect(roundCovers(ahead, { count: 5, tags: ["sport"] })).toBe(false);
    expect(roundCovers(ahead, { count: 5, tags: [] })).toBe(false);
  });

  it("never lets a random round stand in for one from the player's mistakes, or the other way round", () => {
    expect(roundCovers(QUICK_ROUND, { count: 5, tags: [], mistakes: true })).toBe(false);
    expect(roundCovers({ count: 10, tags: [], mistakes: true }, { count: 5, tags: [] })).toBe(false);
    expect(roundCovers({ count: 10, tags: [], mistakes: true }, { count: 5, tags: [], mistakes: true })).toBe(true);
  });
});

function memoryStorage() {
  const items = new Map<string, string>();
  return {
    getItem: (k: string) => items.get(k) ?? null,
    setItem: (k: string, v: string) => void items.set(k, v),
    removeItem: (k: string) => void items.delete(k),
  };
}

describe("debug mode setting", () => {
  it("is remembered between visits on the dev server", () => {
    const storage = memoryStorage();
    expect(loadDebug(storage, true)).toBe(false);
    saveDebug(true, storage);
    expect(loadDebug(storage, true)).toBe(true);
    saveDebug(false, storage);
    expect(loadDebug(storage, true)).toBe(false);
  });

  it("is always off outside the dev server", () => {
    const storage = memoryStorage();
    saveDebug(true, storage);
    expect(loadDebug(storage, false)).toBe(false);
  });

  it("is off when storage is blocked", () => {
    const blocked = {
      getItem: (): string | null => {
        throw new Error("blocked");
      },
    };
    expect(loadDebug(blocked, true)).toBe(false);
  });
});

describe("withExplanations", () => {
  const wrong = (questionId: string): WrongAnswer => ({
    questionId,
    question: `${questionId}?`,
    given: "x",
    expected: "y",
    explanation: "Poprawna to y.",
  });

  it("replaces the explanations found and keeps the rest", () => {
    const before = [wrong("a"), wrong("b"), wrong("c")];
    const found = [{ explanation: "x to nie y.", article: "Y" }, null];
    const after = withExplanations(before, [0, 2], found);
    expect(after.map((w) => [w.explanation, w.article])).toEqual([
      ["x to nie y.", "Y"],
      ["Poprawna to y.", undefined],
      ["Poprawna to y.", undefined],
    ]);
    expect(before[0].article).toBeUndefined();
  });

  it("leaves every answer as it is when the server answered nothing", () => {
    const before = [wrong("a")];
    expect(withExplanations(before, [0], [])).toEqual(before);
  });
});
