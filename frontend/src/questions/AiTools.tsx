// The question form's LLM tools: suggest tags, check the question, rephrase it for speech. Their results only fill
// in the form; nothing is saved until the form is.

import { useState } from "react";
import { useTranslation } from "react-i18next";

import { applyCheck, applyRephrasing, checkSuggestion, pendingTags } from "./aiReplies";
import {
  ApiError,
  checkQuestion,
  rephraseQuestion,
  suggestTags,
  type CheckReport,
  type QuestionInput,
  type Rephrasing,
  type TagSuggestion,
} from "./api";

type Tool = "autotag" | "check" | "rephrase";

type Result =
  | { tool: "autotag"; suggestion: TagSuggestion }
  | { tool: "check"; report: CheckReport }
  | { tool: "rephrase"; options: Rephrasing[] };

const TOOLS: Tool[] = ["autotag", "check", "rephrase"];
const CHECKED_FIELDS = ["question", "answer"] as const;

export function AiTools({
  input,
  onChange,
}: {
  input: QuestionInput;
  onChange: (update: (prev: QuestionInput) => QuestionInput) => void;
}) {
  const { t } = useTranslation();
  const [busy, setBusy] = useState<Tool | null>(null);
  const [result, setResult] = useState<Result | null>(null);
  const [rejected, setRejected] = useState<string[]>([]);
  const [error, setError] = useState<"questions.ai.unavailable" | "questions.ai.failed" | null>(null);

  async function run(tool: Tool) {
    setBusy(tool);
    setError(null);
    setResult(null);
    setRejected([]);
    const draft = { question: input.question, answer: input.answer, tags: input.tags };
    try {
      if (tool === "autotag") setResult({ tool, suggestion: await suggestTags(draft) });
      if (tool === "check") setResult({ tool, report: await checkQuestion(draft) });
      if (tool === "rephrase") setResult({ tool, options: await rephraseQuestion(draft) });
    } catch (err) {
      setError(err instanceof ApiError && err.status === 503 ? "questions.ai.unavailable" : "questions.ai.failed");
    } finally {
      setBusy(null);
    }
  }

  const blank = !input.question.trim() || !input.answer.trim();

  return (
    <div className="ai-tools">
      <div className="buttons">
        {TOOLS.map((tool) => (
          <button
            key={tool}
            className="secondary"
            type="button"
            disabled={busy !== null || blank}
            onClick={() => void run(tool)}
          >
            {busy === tool ? t("questions.ai.working") : t(`questions.ai.${tool}`)}
          </button>
        ))}
      </div>
      {error && <p className="error">{t(error)}</p>}
      {result && (
        <div className="ai-result">
          {result.tool === "autotag" && (
            <TagSuggestions
              pending={pendingTags(input.tags, result.suggestion).filter((s) => !rejected.includes(s.tag))}
              onAccept={(tag) => onChange((prev) => ({ ...prev, tags: [...prev.tags, tag] }))}
              onReject={(tag) => setRejected((r) => [...r, tag])}
            />
          )}
          {result.tool === "check" && (
            <CheckResult
              report={result.report}
              input={input}
              onApply={(field) => onChange((prev) => applyCheck(prev, result.report, field))}
            />
          )}
          {result.tool === "rephrase" && (
            <ol className="ai-options">
              {result.options.map((option, i) => (
                <li key={i}>
                  <span>
                    {option.question} <span className="muted">— {option.answer}</span>
                  </span>
                  <button
                    className="secondary"
                    type="button"
                    disabled={option.question === input.question && option.answer === input.answer}
                    onClick={() => onChange((prev) => applyRephrasing(prev, option))}
                  >
                    {t("questions.ai.use")}
                  </button>
                </li>
              ))}
            </ol>
          )}
          <button className="secondary close" type="button" onClick={() => setResult(null)}>
            {t("questions.ai.close")}
          </button>
        </div>
      )}
    </div>
  );
}

function TagSuggestions({
  pending,
  onAccept,
  onReject,
}: {
  pending: ReturnType<typeof pendingTags>;
  onAccept: (tag: string) => void;
  onReject: (tag: string) => void;
}) {
  const { t } = useTranslation();
  if (pending.length === 0) return <p className="muted">{t("questions.ai.noTags")}</p>;
  return (
    <div className="ai-tags">
      <span>{t("questions.ai.suggestedTags")}</span>
      {pending.map(({ tag, isNew }) => (
        <span key={tag} className={isNew ? "tag new-tag" : "tag"}>
          {isNew && <em>{t("questions.ai.newTag")}</em>}
          {tag}
          <button type="button" aria-label={t("questions.ai.acceptTag", { tag })} onClick={() => onAccept(tag)}>
            +
          </button>
          <button type="button" aria-label={t("questions.ai.rejectTag", { tag })} onClick={() => onReject(tag)}>
            ×
          </button>
        </span>
      ))}
    </div>
  );
}

function CheckResult({
  report,
  input,
  onApply,
}: {
  report: CheckReport;
  input: QuestionInput;
  onApply: (field: "question" | "answer") => void;
}) {
  const { t } = useTranslation();
  if (report.ok && report.problems.length === 0) return <p className="good">{t("questions.ai.checkOk")}</p>;
  return (
    <>
      <ul className="ai-problems">
        {report.problems.map((problem, i) => (
          <li key={i}>{problem}</li>
        ))}
      </ul>
      {CHECKED_FIELDS.map((field) => {
        const suggested = checkSuggestion(report, field);
        if (suggested === null) return null;
        return (
          <p key={field} className="ai-fix">
            <span>
              {t(`questions.ai.suggested.${field}`)} <strong>{suggested}</strong>
            </span>
            <button
              className="secondary"
              type="button"
              disabled={input[field] === suggested}
              onClick={() => onApply(field)}
            >
              {t("questions.ai.apply")}
            </button>
          </p>
        );
      })}
    </>
  );
}
