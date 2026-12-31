import { useState, type FormEvent } from "react";
import { useTranslation } from "react-i18next";

import { AiTools } from "./AiTools";
import { ApiError, type QuestionInput } from "./api";
import { MAX_TAG_CHARS, TagInput } from "./TagInput";

type ErrorKey =
  | "questions.errors.duplicate"
  | "questions.errors.emptyQuestion"
  | "questions.errors.emptyAnswer"
  | "questions.errors.invalidTag"
  | "questions.errors.notFound"
  | "questions.errors.saveFailed";

/** The server's 400 messages, naming the field it refused. */
const INVALID_FIELD_KEYS = new Map<string, ErrorKey>([
  ["invalid question", "questions.errors.emptyQuestion"],
  ["invalid answer", "questions.errors.emptyAnswer"],
  ["invalid tags", "questions.errors.invalidTag"],
]);

/** Maps an API failure to a message key (+ the raw message for the generic case). */
export function saveErrorKey(err: unknown): { key: ErrorKey; message: string } {
  const message = err instanceof Error ? err.message : String(err);
  if (err instanceof ApiError) {
    if (err.status === 409) return { key: "questions.errors.duplicate", message };
    const invalidKey = err.status === 400 ? INVALID_FIELD_KEYS.get(message) : undefined;
    if (invalidKey) return { key: invalidKey, message };
    if (err.status === 404) return { key: "questions.errors.notFound", message };
  }
  return { key: "questions.errors.saveFailed", message };
}

type TextField = "question" | "answer";

/** Add/edit form. `onSave` may throw an API error, which is shown under the form. */
export function QuestionForm({
  initial,
  onSave,
  onCancel,
  className = "",
}: {
  initial: QuestionInput;
  onSave: (input: QuestionInput) => Promise<void>;
  onCancel: () => void;
  className?: string;
}) {
  const { t } = useTranslation();
  const [input, setInput] = useState(initial);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<ReturnType<typeof saveErrorKey> | null>(null);

  const field = (name: TextField) => ({
    value: input[name],
    placeholder: t(`questions.form.${name}`),
    "aria-label": t(`questions.form.${name}`),
    onChange: (e: { target: { value: string } }) => setInput((prev) => ({ ...prev, [name]: e.target.value })),
  });

  async function submit(e: FormEvent) {
    e.preventDefault();
    setSaving(true);
    try {
      await onSave(input);
    } catch (err) {
      setError(saveErrorKey(err));
    } finally {
      setSaving(false);
    }
  }

  return (
    <form
      className={`edit-form ${className}`}
      onSubmit={submit}
      onKeyDown={(e) => {
        if (e.key === "Escape") onCancel();
      }}
    >
      <textarea {...field("question")} rows={2} required autoFocus />
      <textarea {...field("answer")} rows={2} required />
      <div className="buttons">
        <button className="primary" type="submit" disabled={saving}>
          {t("questions.form.save")}
        </button>
        <button className="secondary" type="button" onClick={onCancel}>
          {t("questions.form.cancel")}
        </button>
      </div>
      <p className="muted pronunciation-hint">{t("questions.form.pronunciationHint")}</p>
      <TagInput tags={input.tags} onChange={(tags) => setInput((prev) => ({ ...prev, tags }))} />
      <AiTools input={input} onChange={setInput} />
      {error && <p className="error">{t(error.key, { message: error.message, max: MAX_TAG_CHARS })}</p>}
    </form>
  );
}
