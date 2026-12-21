// Tag screen: every tag with its question count. A logged-in user can also add, rename (on every question), describe
// and delete tags, and tag every untagged question with the LLM in a server-side job.

import { useCallback, useEffect, useState, type FormEvent } from "react";
import { useTranslation } from "react-i18next";
import { Link } from "react-router-dom";

import { useSession } from "../account/session";
import { Header } from "../Header";
import {
  ApiError,
  createTag,
  deleteTag,
  jobStatus,
  listTags,
  startJob,
  stopJob,
  updateTag,
  type JobState,
  type JobStatus,
  type TagInfo,
  type TagInput,
} from "./api";
import { MAX_TAG_CHARS } from "./TagInput";

/** The server's limit on a description. */
export const MAX_DESCRIPTION_CHARS = 200;
/** How often the job's progress is fetched while it runs. */
const JOB_POLL_MS = 3000;

type TagErrorKey =
  | "tags.errors.duplicate"
  | "tags.errors.invalidName"
  | "tags.errors.longDescription"
  | "tags.errors.notFound"
  | "tags.errors.failed";

/** Maps a failed tag save or delete to a message key (+ the raw message for the generic case). */
export function tagErrorKey(err: unknown): { key: TagErrorKey; message: string } {
  const message = err instanceof Error ? err.message : String(err);
  if (err instanceof ApiError) {
    if (err.status === 409) return { key: "tags.errors.duplicate", message };
    if (err.status === 404) return { key: "tags.errors.notFound", message };
    if (err.status === 400 && message === "invalid name") return { key: "tags.errors.invalidName", message };
    if (err.status === 400 && message === "invalid description") return { key: "tags.errors.longDescription", message };
  }
  return { key: "tags.errors.failed", message };
}

/** While running or stopping, the job is still working and its progress is polled. */
export const jobActive = (state: JobState) => state === "running" || state === "stopping";

/** Share of the job done, 0–100. */
export const jobPercent = ({ done, total }: JobStatus) => (total > 0 ? Math.round((100 * done) / total) : 0);

const EMPTY_TAG: TagInput = { name: "", description: "" };

export function TagsPage() {
  const { t } = useTranslation();
  const [tags, setTags] = useState<TagInfo[] | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [reloads, setReloads] = useState(0);
  const reload = useCallback(() => setReloads((n) => n + 1), []);
  const canEdit = !!useSession().user;

  useEffect(() => {
    const abort = new AbortController();
    listTags(abort.signal)
      .then((all) => {
        setTags(all);
        setLoadError(null);
      })
      .catch((err) => {
        if (!abort.signal.aborted) setLoadError(err.message);
      });
    return () => abort.abort();
  }, [reloads]);

  return (
    <main className="questions-page tags-page">
      <Header back>{tags && <div className="score">{t("tags.total", { count: tags.length })}</div>}</Header>

      <div className="toolbar">
        <Link className="secondary" to="/questions">
          {t("tags.backToQuestions")}
        </Link>
      </div>

      {canEdit && <NewTagForm onCreated={reload} />}

      <div className="screen table-wrap">
        <table>
          <thead>
            <tr>
              <th>{t("tags.columns.name")}</th>
              <th>{t("tags.columns.description")}</th>
              <th>{t("tags.columns.count")}</th>
              <th />
            </tr>
          </thead>
          <tbody>
            {tags?.map((tag) => (
              <TagRow key={tag.name} tag={tag} canEdit={canEdit} onChanged={reload} />
            ))}
          </tbody>
        </table>
        {tags && tags.length === 0 && <p className="muted">{t("tags.empty")}</p>}
        {loadError && <p className="warning">{t("tags.loadError", { message: loadError })}</p>}
      </div>

      {canEdit && <AutotagJob hasTags={(tags?.length ?? 0) > 0} onProgress={reload} />}
    </main>
  );
}

/** Name and description inputs, shared by the add form and the edit row. */
function TagFields({ value, onChange }: { value: TagInput; onChange: (value: TagInput) => void }) {
  const { t } = useTranslation();
  return (
    <>
      <input
        value={value.name}
        placeholder={t("tags.form.name")}
        aria-label={t("tags.form.name")}
        maxLength={MAX_TAG_CHARS}
        required
        onChange={(e) => onChange({ ...value, name: e.target.value })}
      />
      <input
        value={value.description}
        placeholder={t("tags.form.description")}
        aria-label={t("tags.form.description")}
        maxLength={MAX_DESCRIPTION_CHARS}
        onChange={(e) => onChange({ ...value, description: e.target.value })}
      />
    </>
  );
}

function NewTagForm({ onCreated }: { onCreated: () => void }) {
  const { t } = useTranslation();
  const [input, setInput] = useState(EMPTY_TAG);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<ReturnType<typeof tagErrorKey> | null>(null);

  async function submit(e: FormEvent) {
    e.preventDefault();
    setSaving(true);
    try {
      await createTag(input);
      setInput(EMPTY_TAG);
      setError(null);
      onCreated();
    } catch (err) {
      setError(tagErrorKey(err));
    } finally {
      setSaving(false);
    }
  }

  return (
    <form className="screen tag-form" onSubmit={submit}>
      <TagFields value={input} onChange={setInput} />
      <button className="primary" type="submit" disabled={saving}>
        {t("tags.add")}
      </button>
      <p className="muted hint">{t("tags.descriptionHint")}</p>
      {error && <p className="error">{t(error.key, { message: error.message, max: MAX_TAG_CHARS })}</p>}
    </form>
  );
}

function TagRow({ tag, canEdit, onChanged }: { tag: TagInfo; canEdit: boolean; onChanged: () => void }) {
  const { t } = useTranslation();
  const [editing, setEditing] = useState<TagInput | null>(null);
  const [error, setError] = useState<ReturnType<typeof tagErrorKey> | null>(null);

  async function save(e: FormEvent) {
    e.preventDefault();
    if (!editing) return;
    try {
      await updateTag(tag.name, editing);
      setEditing(null);
      setError(null);
      onChanged();
    } catch (err) {
      setError(tagErrorKey(err));
    }
  }

  async function remove() {
    if (!confirm(t("tags.confirmDelete", { name: tag.name, count: tag.count }))) return;
    try {
      await deleteTag(tag.name);
    } catch (err) {
      if (!(err instanceof ApiError && err.status === 404)) {
        setError(tagErrorKey(err));
        return;
      }
    }
    onChanged();
  }

  if (editing) {
    return (
      <tr>
        <td colSpan={4}>
          <form
            className="tag-form"
            onSubmit={save}
            onKeyDown={(e) => {
              if (e.key === "Escape") setEditing(null);
            }}
          >
            <TagFields value={editing} onChange={setEditing} />
            <div className="buttons">
              <button className="primary" type="submit">
                {t("tags.save")}
              </button>
              <button className="secondary" type="button" onClick={() => setEditing(null)}>
                {t("tags.cancel")}
              </button>
            </div>
            {editing.name.trim() !== tag.name && tag.count > 0 && (
              <p className="muted hint">{t("tags.renameNote", { count: tag.count })}</p>
            )}
            {error && <p className="error">{t(error.key, { message: error.message, max: MAX_TAG_CHARS })}</p>}
          </form>
        </td>
      </tr>
    );
  }

  return (
    <tr>
      <td>
        <span className="tag">{tag.name}</span>
      </td>
      <td>{tag.description ?? ""}</td>
      <td className="count">{tag.count}</td>
      <td className="actions">
        {canEdit && (
          <>
            <button
              className="secondary"
              type="button"
              onClick={() => setEditing({ name: tag.name, description: tag.description ?? "" })}
            >
              {t("tags.edit")}
            </button>
            <button className="secondary danger" type="button" onClick={() => void remove()}>
              {t("tags.delete")}
            </button>
          </>
        )}
        {error && <p className="error">{t(error.key, { message: error.message, max: MAX_TAG_CHARS })}</p>}
      </td>
    </tr>
  );
}

/** Start/stop of the server's auto-tagging of untagged questions, with its progress. */
function AutotagJob({ hasTags, onProgress }: { hasTags: boolean; onProgress: () => void }) {
  const { t } = useTranslation();
  const [status, setStatus] = useState<JobStatus | null>(null);
  const [error, setError] = useState(false);
  const active = status !== null && jobActive(status.state);

  // the first status, then every JOB_POLL_MS while the job works; the tag counts follow its progress
  useEffect(() => {
    const abort = new AbortController();
    const poll = () =>
      jobStatus(abort.signal)
        .then(setStatus)
        .catch(() => {}); // the last known status stays
    void poll();
    if (!active) return () => abort.abort();
    const timer = setInterval(() => {
      void poll();
      onProgress();
    }, JOB_POLL_MS);
    return () => {
      clearInterval(timer);
      abort.abort();
    };
  }, [active, onProgress]);

  async function act(action: () => Promise<JobStatus>) {
    setError(false);
    try {
      setStatus(await action());
    } catch {
      setError(true);
    }
  }

  return (
    <section className="screen autotag-job">
      <h3>{t("tags.job.heading")}</h3>
      <p className="muted">{t("tags.job.note")}</p>
      <div className="buttons">
        {active ? (
          <button
            className="secondary danger"
            type="button"
            disabled={status.state === "stopping"}
            onClick={() => void act(stopJob)}
          >
            {t("tags.job.stop")}
          </button>
        ) : (
          <button className="primary" type="button" disabled={!hasTags} onClick={() => void act(startJob)}>
            {t("tags.job.start")}
          </button>
        )}
        {!hasTags && <span className="muted">{t("tags.job.needsTags")}</span>}
      </div>
      {status && status.state !== "idle" && (
        <>
          <progress max={100} value={jobPercent(status)} />
          <p>
            {t(`tags.job.state.${status.state}`)}{" "}
            {t("tags.job.progress", {
              done: status.done,
              total: status.total,
              tagged: status.tagged,
              failed: status.failed,
            })}
          </p>
        </>
      )}
      {error && <p className="error">{t("tags.job.error")}</p>}
    </section>
  );
}
