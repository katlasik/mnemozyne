// "Importuj": loads a questions.jsonl file (the export's format) and reports what the server did with it.

import { useRef, useState, type ChangeEvent } from "react";
import { useTranslation } from "react-i18next";

import { ImportRefused, importQuestions, type BadLine, type ImportReport } from "./api";

type LineErrorKey =
  | "questions.import.lineErrors.json"
  | "questions.import.lineErrors.question"
  | "questions.import.lineErrors.answer"
  | "questions.import.lineErrors.tags"
  | "questions.import.lineErrors.id"
  | "questions.import.lineErrors.other";

/** The server's reasons for refusing a line. */
const LINE_ERROR_KEYS = new Map<string, LineErrorKey>([
  ["invalid json", "questions.import.lineErrors.json"],
  ["invalid question", "questions.import.lineErrors.question"],
  ["invalid answer", "questions.import.lineErrors.answer"],
  ["invalid tags", "questions.import.lineErrors.tags"],
  ["invalid id", "questions.import.lineErrors.id"],
]);

export const lineErrorKey = (line: BadLine): LineErrorKey =>
  LINE_ERROR_KEYS.get(line.error) ?? "questions.import.lineErrors.other";

type Outcome =
  | { kind: "done"; report: ImportReport }
  | { kind: "refused"; lines: BadLine[]; total: number }
  | { kind: "failed"; message: string };

/** The import button with its result; `onImported` runs after questions were saved. */
export function ImportButton({ onImported }: { onImported: () => void }) {
  const { t } = useTranslation();
  const fileInput = useRef<HTMLInputElement>(null);
  const [busy, setBusy] = useState(false);
  const [outcome, setOutcome] = useState<Outcome | null>(null);

  async function load(e: ChangeEvent<HTMLInputElement>) {
    const file = e.target.files?.[0];
    e.target.value = ""; // the same file can be picked again
    if (!file) return;
    setBusy(true);
    setOutcome(null);
    try {
      const report = await importQuestions(await file.text());
      setOutcome({ kind: "done", report });
      onImported();
    } catch (err) {
      if (err instanceof ImportRefused) setOutcome({ kind: "refused", lines: err.lines, total: err.total });
      else setOutcome({ kind: "failed", message: err instanceof Error ? err.message : String(err) });
    } finally {
      setBusy(false);
    }
  }

  return (
    <>
      <input ref={fileInput} type="file" accept=".jsonl,.json,.ndjson,.txt" hidden onChange={(e) => void load(e)} />
      <button className="secondary" type="button" disabled={busy} onClick={() => fileInput.current?.click()}>
        {busy ? t("questions.import.working") : t("questions.import.button")}
      </button>
      {outcome && (
        <div className="import-result">
          {outcome.kind === "done" && (
            <p className="done">
              {t("questions.import.done", {
                added: outcome.report.added,
                updated: outcome.report.updated,
                skipped: outcome.report.skipped,
              })}
            </p>
          )}
          {outcome.kind === "refused" && (
            <>
              <p className="warning">{t("questions.import.refused", { total: outcome.total })}</p>
              <ul>
                {outcome.lines.map((line) => (
                  <li key={line.line}>{t(lineErrorKey(line), { line: line.line })}</li>
                ))}
              </ul>
            </>
          )}
          {outcome.kind === "failed" && (
            <p className="warning">{t("questions.import.failed", { message: outcome.message })}</p>
          )}
          <button className="secondary" type="button" onClick={() => setOutcome(null)}>
            {t("questions.import.close")}
          </button>
        </div>
      )}
    </>
  );
}
