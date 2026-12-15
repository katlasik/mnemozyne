import { describe, expect, it } from "vitest";

import { applyCheck, applyRephrasing, pendingTags } from "./aiReplies";
import type { CheckReport, QuestionInput } from "./api";

const input: QuestionInput = { source: "s1", question: "Stolica Australi?", answer: "Sydney", tags: ["geografia"] };

const report = (question: string | null, answer: string | null): CheckReport => ({
  ok: false,
  problems: ["Błąd."],
  suggested_question: question,
  suggested_answer: answer,
});

describe("pendingTags", () => {
  it("offers the suggested tags the question does not have yet, the new one last", () => {
    expect(pendingTags(["geografia"], { tags: ["geografia", "historia"], new_tag: "astronomia" })).toEqual([
      { tag: "historia", isNew: false },
      { tag: "astronomia", isNew: true },
    ]);
  });

  it("offers nothing when everything is already there", () => {
    expect(pendingTags(["sport"], { tags: ["sport"], new_tag: null })).toEqual([]);
    expect(pendingTags(["kino"], { tags: [], new_tag: "kino" })).toEqual([]);
  });

  it("offers a tag only once and compares names exactly", () => {
    expect(pendingTags(["Sport"], { tags: ["sport", "sport"], new_tag: "sport" })).toEqual([
      { tag: "sport", isNew: false },
    ]);
  });
});

describe("applyCheck", () => {
  it("fills in only the chosen field", () => {
    const r = report("Stolica Australii?", "Canberra");
    expect(applyCheck(input, r, "question")).toEqual({ ...input, question: "Stolica Australii?" });
    expect(applyCheck(input, r, "answer")).toEqual({ ...input, answer: "Canberra" });
  });

  it("leaves the form as it is when there is no suggestion", () => {
    expect(applyCheck(input, report(null, null), "question")).toBe(input);
  });
});

describe("applyRephrasing", () => {
  it("replaces the question and answer and keeps the source and tags", () => {
    expect(applyRephrasing(input, { question: "Które miasto jest stolicą Australii?", answer: "Canberra" })).toEqual({
      source: "s1",
      question: "Które miasto jest stolicą Australii?",
      answer: "Canberra",
      tags: ["geografia"],
    });
  });
});
