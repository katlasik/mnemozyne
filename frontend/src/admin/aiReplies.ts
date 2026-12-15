// What the LLM tools of the question form do with their replies. Nothing here is saved: it only changes the form.

import type { CheckReport, QuestionInput, Rephrasing, TagSuggestion } from "./api";

/** A tag the admin may add; `isNew` when it does not exist yet (saving the question creates it). */
export interface SuggestedTag {
  tag: string;
  isNew: boolean;
}

/** The suggested tags the question does not have yet: existing ones first, then the new one. */
export function pendingTags(current: string[], suggestion: TagSuggestion): SuggestedTag[] {
  const pending: SuggestedTag[] = suggestion.tags.map((tag) => ({ tag, isNew: false }));
  if (suggestion.new_tag) pending.push({ tag: suggestion.new_tag, isNew: true });
  return pending.filter((s, i) => !current.includes(s.tag) && pending.findIndex((p) => p.tag === s.tag) === i);
}

/** The check's suggested text for `field`, or null when it has none. */
export function checkSuggestion(report: CheckReport, field: "question" | "answer"): string | null {
  return field === "question" ? report.suggested_question : report.suggested_answer;
}

/** The form with the check's suggestion for `field` filled in. */
export function applyCheck(input: QuestionInput, report: CheckReport, field: "question" | "answer"): QuestionInput {
  const suggested = checkSuggestion(report, field);
  return suggested === null ? input : { ...input, [field]: suggested };
}

/** The form with a rephrased question and its answer; source and tags stay. */
export function applyRephrasing(input: QuestionInput, option: Rephrasing): QuestionInput {
  return { ...input, question: option.question, answer: option.answer };
}
