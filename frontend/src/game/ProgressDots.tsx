// One numbered scoreboard light per question; a judged one shows ✓ or ✗. An answered one opens its review
// (the game pauses meanwhile).

import { useTranslation } from "react-i18next";

import { withoutHints } from "../hints";
import { dotState, type AnswerRecord, type DotState } from "./engine";

/** The light of a judged question shows its mark instead of its number (the aria-label says it in words). */
const DOT_MARKS: Partial<Record<DotState, string>> = { good: "✓", bad: "✗" };

interface Props {
  total: number;
  answers: readonly AnswerRecord[];
  current: number;
  /** Index of the reviewed question, if any. */
  reviewing: number | null;
  onReview: (index: number) => void;
}

export function ProgressDots({ total, answers, current, reviewing, onReview }: Props) {
  const { t } = useTranslation();
  return (
    <nav className="dots" aria-label={t("game.dots.label")}>
      {Array.from({ length: total }, (_, i) => {
        const state = dotState(i, answers, current);
        const answered = i < answers.length;
        return (
          <button
            key={i}
            type="button"
            className={`dot ${state}${reviewing === i ? " reviewing" : ""}`}
            aria-label={t(`game.dots.${state}`, { number: i + 1 })}
            aria-current={state === "current" ? "step" : undefined}
            disabled={!answered}
            onClick={() => onReview(i)}
          >
            {DOT_MARKS[state] ?? i + 1}
          </button>
        );
      })}
    </nav>
  );
}

/** A past question, shown instead of the current one; it can be read again but not answered again. */
export function AnswerReview({
  index,
  answer,
  onReread,
  onResume,
}: {
  index: number;
  answer: AnswerRecord;
  onReread: () => void;
  onResume: () => void;
}) {
  const { t } = useTranslation();
  const { result } = answer;
  return (
    <div className="review">
      <div className="progress">{t("game.review.heading", { number: index + 1 })}</div>
      <h2 className="review-question">{withoutHints(answer.question)}</h2>
      {result ? (
        <>
          <p className={`verdict ${result.correct ? "good" : "bad"}`}>
            {t(result.correct ? "game.review.good" : "game.review.bad")}
          </p>
          <p>{t("game.review.heard", { answer: result.transcript || t("game.nothingHeard") })}</p>
          <p>{t("game.correctAnswer", { answer: withoutHints(result.expected) })}</p>
          {result.explanation && <p className="muted">{withoutHints(result.explanation)}</p>}
        </>
      ) : (
        <p className="verdict bad">{t("game.review.unjudged")}</p>
      )}
      <div className="game-modes">
        <button className="secondary" type="button" onClick={onReread}>
          {t("game.review.reread")}
        </button>
        <button className="primary" type="button" onClick={onResume}>
          {t("game.review.resume")}
        </button>
      </div>
    </div>
  );
}
