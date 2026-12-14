import { useState, type FormEvent } from "react";
import { useTranslation } from "react-i18next";

import { ApiError, type QuestionInput } from "./api";

export const SOURCE_LIST_ID = "source-list";

type ErrorKey =
  | "admin.errors.duplicate"
  | "admin.errors.emptyQuestion"
  | "admin.errors.emptyAnswer"
  | "admin.errors.notFound"
  | "admin.errors.saveFailed";

/** Maps an API failure to a message key (+ the raw message for the generic case). */
export function saveErrorKey(err: unknown): { key: ErrorKey; message: string } {
  const message = err instanceof Error ? err.message : String(err);
  if (err instanceof ApiError) {
    if (err.status === 409) return { key: "admin.errors.duplicate", message };
    if (err.status === 400)
      return { key: message.startsWith("question") ? "admin.errors.emptyQuestion" : "admin.errors.emptyAnswer", message };
    if (err.status === 404) return { key: "admin.errors.notFound", message };
  }
  return { key: "admin.errors.saveFailed", message };
}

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

  const field = (name: keyof QuestionInput) => ({
    value: input[name],
    placeholder: t(`admin.form.${name}`),
    "aria-label": t(`admin.form.${name}`),
    onChange: (e: { target: { value: string } }) => setInput({ ...input, [name]: e.target.value }),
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
      {error && <p className="error">{t(error.key, { message: error.message })}</p>}
    </form>
  );
}
