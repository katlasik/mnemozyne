// Admin panel: browse, search, filter, add, edit, tag, delete and export questions.

import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { Link } from "react-router-dom";

import { Header } from "../Header";
import {
  ApiError,
  createQuestion,
  deleteQuestion,
  exportUrl,
  listQuestions,
  listSources,
  listTags,
  updateQuestion,
  type AdminQuestion,
  type Page,
} from "./api";
import { Pager } from "./Pager";
import { QuestionForm, SOURCE_LIST_ID } from "./QuestionForm";
import { TAG_LIST_ID } from "./TagInput";

const PER_PAGE = 50;
const SEARCH_DEBOUNCE_MS = 300;
/** Of the question table; an edited row spans them all. */
const COLUMNS = 5;

function useDebounced<T>(value: T, ms: number): T {
  const [debounced, setDebounced] = useState(value);
  useEffect(() => {
    const timer = setTimeout(() => setDebounced(value), ms);
    return () => clearTimeout(timer);
  }, [value, ms]);
  return debounced;
}

export function AdminPage() {
  const { t } = useTranslation();
  const [search, setSearch] = useState("");
  const q = useDebounced(search.trim(), SEARCH_DEBOUNCE_MS);
  const [source, setSource] = useState("");
  const [tag, setTag] = useState("");
  const [page, setPage] = useState(1);
  const [data, setData] = useState<Page | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [reloads, setReloads] = useState(0);
  const [sources, setSources] = useState<string[]>([]);
  const [tags, setTags] = useState<string[]>([]);
  const [adding, setAdding] = useState(false);

  const reload = useCallback(() => setReloads((n) => n + 1), []);
  /** Sources and tags offered by the filters and suggested in the form (every tag, also unused ones); they change when
   * a question is saved. */
  const reloadChoices = useCallback(() => {
    listSources()
      .then(setSources)
      .catch(() => {}); // the filter just stays as it was
    listTags()
      .then((all) => setTags(all.map((tag) => tag.name)))
      .catch(() => {});
  }, []);

  useEffect(reloadChoices, [reloadChoices]);

  // a new search or filter starts from the first page
  useEffect(() => setPage(1), [q, source, tag]);

  useEffect(() => {
    const abort = new AbortController();
    listQuestions({ q, source, tag, page, perPage: PER_PAGE }, abort.signal)
      .then((result) => {
        const lastPage = Math.max(1, Math.ceil(result.total / PER_PAGE));
        if (page > lastPage) return setPage(lastPage); // e.g. after deleting the last row of the last page
        setData(result);
        setLoadError(null);
      })
      .catch((err) => {
        if (!abort.signal.aborted) setLoadError(err.message);
      });
    return () => abort.abort();
  }, [q, source, tag, page, reloads]);

  const lastPage = data ? Math.max(1, Math.ceil(data.total / PER_PAGE)) : 1;

  return (
    <main className="admin">
      <Header back>
        {data && <div className="score">{t("admin.total", { count: data.total })}</div>}
      </Header>

      <div className="toolbar">
        <input
          type="search"
          placeholder={t("admin.search")}
          aria-label={t("admin.search")}
          autoComplete="off"
          value={search}
          onChange={(e) => setSearch(e.target.value)}
        />
        <select value={sources.includes(source) ? source : ""} onChange={(e) => setSource(e.target.value)}>
          <option value="">{t("admin.allSources")}</option>
          {sources.map((s) => (
            <option key={s} value={s}>
              {s}
            </option>
          ))}
        </select>
        <select value={tags.includes(tag) ? tag : ""} onChange={(e) => setTag(e.target.value)}>
          <option value="">{t("admin.allTags")}</option>
          {tags.map((s) => (
            <option key={s} value={s}>
              {s}
            </option>
          ))}
        </select>
        <a className="secondary" href={exportUrl({ q, source, tag })} download>
          {t("admin.export")}
        </a>
        <Link className="secondary" to="/admin/tags">
          {t("admin.tagsLink")}
        </Link>
        <button className="primary" type="button" onClick={() => setAdding(true)}>
          {t("admin.add")}
        </button>
      </div>

      <datalist id={SOURCE_LIST_ID}>
        {sources.map((s) => (
          <option key={s} value={s} />
        ))}
      </datalist>
      <datalist id={TAG_LIST_ID}>
        {tags.map((s) => (
          <option key={s} value={s} />
        ))}
      </datalist>

      {adding && (
        <QuestionForm
          className="screen add-form"
          initial={{ source, question: "", answer: "", tags: tag ? [tag] : [] }}
          onCancel={() => setAdding(false)}
          onSave={async (input) => {
            await createQuestion(input);
            setAdding(false);
            reloadChoices();
            reload();
          }}
        />
      )}

      <div className="screen table-wrap">
        <table>
          <thead>
            <tr>
              <th>{t("admin.columns.source")}</th>
              <th>{t("admin.columns.question")}</th>
              <th>{t("admin.columns.answer")}</th>
              <th>{t("admin.columns.tags")}</th>
              <th />
            </tr>
          </thead>
          <tbody>
            {data?.items.map((item) => (
              <QuestionRow
                key={item.id}
                initial={item}
                onDeleted={() => {
                  reload();
                  reloadChoices(); // the last question with a tag may be gone
                }}
                onSaved={reloadChoices}
              />
            ))}
          </tbody>
        </table>
        {data && data.items.length === 0 && <p className="muted">{t("admin.empty")}</p>}
        {loadError && <p className="warning">{t("admin.loadError", { message: loadError })}</p>}
      </div>

      <Pager page={page} lastPage={lastPage} onChange={setPage} />
    </main>
  );
}

function QuestionRow({
  initial,
  onDeleted,
  onSaved,
}: {
  initial: AdminQuestion;
  onDeleted: () => void;
  onSaved: () => void;
}) {
  const { t } = useTranslation();
  const [q, setQ] = useState(initial);
  const [editing, setEditing] = useState(false);

  useEffect(() => setQ(initial), [initial]);

  async function remove() {
    if (!confirm(t("admin.confirmDelete", { question: q.question }))) return;
    try {
      await deleteQuestion(q.id);
    } catch (err) {
      if (!(err instanceof ApiError && err.status === 404)) {
        alert(t("admin.deleteFailed", { message: err instanceof Error ? err.message : String(err) }));
        return;
      }
    }
    onDeleted();
  }

  if (editing) {
    return (
      <tr>
        <td colSpan={COLUMNS}>
          <QuestionForm
            initial={{ source: q.source ?? "", question: q.question, answer: q.answer, tags: q.tags }}
            onCancel={() => setEditing(false)}
            onSave={async (input) => {
              setQ(await updateQuestion(q.id, input));
              setEditing(false);
              onSaved();
            }}
          />
        </td>
      </tr>
    );
  }

  return (
    <tr>
      <td className="source">{q.source ?? ""}</td>
      <td title={t("admin.idTooltip", { id: q.id })}>{q.question}</td>
      <td>{q.answer}</td>
      <td className="tags">
        {q.tags.map((tag) => (
          <span key={tag} className="tag">
            {tag}
          </span>
        ))}
      </td>
      <td className="actions">
        <button className="secondary" type="button" onClick={() => setEditing(true)}>
          {t("admin.edit")}
        </button>
        <button className="secondary danger" type="button" onClick={() => void remove()}>
          {t("admin.delete")}
        </button>
      </td>
    </tr>
  );
}
