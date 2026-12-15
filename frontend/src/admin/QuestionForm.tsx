import { useState, type FormEvent } from "react";
import { useTranslation } from "react-i18next";

import { AiTools } from "./AiTools";
import { ApiError, type QuestionInput } from "./api";
import { MAX_TAG_CHARS, TagInput } from "./TagInput";

export const SOURCE_LIST_ID = "source-list";

type ErrorKey =
  | "admin.errors.duplicate"
  | "admin.errors.emptyQuestion"
  | "admin.errors.emptyAnswer"
  | "admin.errors.invalidTag"
  | "admin.errors.notFound"
  | "admin.errors.saveFailed";

/** The server's 400 messages, naming the field it refused. */
const INVALID_FIELD_KEYS = new Map<string, ErrorKey>([
  ["invalid question", "admin.errors.emptyQuestion"],
  ["invalid answer", "admin.errors.emptyAnswer"],
  ["invalid tags", "admin.errors.invalidTag"],
]);

/** Maps an API failure to a message key (+ the raw message for the generic case). */
export function saveErrorKey(err: unknown): { key: ErrorKey; message: string } {
  const message = err instanceof Error ? err.message : String(err);
  if (err instanceof ApiError) {
    if (err.status === 409) return { key: "admin.errors.duplicate", message };
    const invalidKey = err.status === 400 ? INVALID_FIELD_KEYS.get(message) : undefined;
    if (invalidKey) return { key: invalidKey, message };
    if (err.status === 404) return { key: "admin.errors.notFound", message };
  }
  return { key: "admin.errors.saveFailed", message };
}

type TextField = "source" | "question" | "answer";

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
    placeholder: t(`admin.form.${name}`),
    "aria-label": t(`admin.form.${name}`),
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
      <input {...field("source")} list={SOURCE_LIST_ID} />
      <textarea {...field("question")} rows={2} required autoFocus />
      <textarea {...field("answer")} rows={2} required />
      <div className="buttons">
        <button className="primary" type="submit" disabled={saving}>
          {t("admin.form.save")}
        </button>
        <button className="secondary" type="button" onClick={onCancel}>
          {t("admin.form.cancel")}
        </button>
      </div>
      <TagInput tags={input.tags} onChange={(tags) => setInput((prev) => ({ ...prev, tags }))} />
      <AiTools input={input} onChange={setInput} />
      {error && <p className="error">{t(error.key, { message: error.message, max: MAX_TAG_CHARS })}</p>}
    </form>
  );
}
