// Questions page: browse, search, filter and export questions; a logged-in user can also add, edit, tag and
// delete them.

import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { Link } from "react-router-dom";

import { useSession } from "../account/session";
import { Header } from "../Header";
import {
  ApiError,
  createQuestion,
  deleteQuestion,
  exportUrl,
  listQuestions,
  listTags,
  updateQuestion,
  type AdminQuestion,
  type Page,
} from "./api";
import { ImportButton } from "./ImportButton";
import { Pager } from "./Pager";
import { QuestionForm } from "./QuestionForm";
import { TAG_LIST_ID } from "./TagInput";

const PER_PAGE = 50;
const SEARCH_DEBOUNCE_MS = 300;
/** Of the question table; an edited row spans them all. */
const COLUMNS = 4;

function useDebounced<T>(value: T, ms: number): T {
  const [debounced, setDebounced] = useState(value);
  useEffect(() => {
    const timer = setTimeout(() => setDebounced(value), ms);
    return () => clearTimeout(timer);
  }, [value, ms]);
  return debounced;
}

export function QuestionsPage() {
  const { t } = useTranslation();
  const [search, setSearch] = useState("");
  const q = useDebounced(search.trim(), SEARCH_DEBOUNCE_MS);
  const [tag, setTag] = useState("");
  const [page, setPage] = useState(1);
  const [data, setData] = useState<Page | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [reloads, setReloads] = useState(0);
  const [tags, setTags] = useState<string[]>([]);
  const [adding, setAdding] = useState(false);

  const reload = useCallback(() => setReloads((n) => n + 1), []);
  const canEdit = !!useSession().user;
  /** Tags offered by the filter and suggested in the form (every tag, also unused ones); they change when a question
   * is saved. */
  const reloadChoices = useCallback(() => {
    listTags()
      .then((all) => setTags(all.map((tag) => tag.name)))
      .catch(() => {}); // the filter just stays as it was
  }, []);

  useEffect(reloadChoices, [reloadChoices]);

  // a new search or filter starts from the first page
  useEffect(() => setPage(1), [q, tag]);

  useEffect(() => {
    const abort = new AbortController();
    listQuestions({ q, tag, page, perPage: PER_PAGE }, abort.signal)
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
  }, [q, tag, page, reloads]);

  const lastPage = data ? Math.max(1, Math.ceil(data.total / PER_PAGE)) : 1;

  return (
    <main className="questions-page">
      <Header back>
        {data && <div className="score">{t("questions.total", { count: data.total })}</div>}
      </Header>

      <div className="toolbar">
        <input
          type="search"
          placeholder={t("questions.search")}
          aria-label={t("questions.search")}
          autoComplete="off"
          value={search}
          onChange={(e) => setSearch(e.target.value)}
        />
        <select value={tags.includes(tag) ? tag : ""} onChange={(e) => setTag(e.target.value)}>
          <option value="">{t("questions.allTags")}</option>
          {tags.map((s) => (
            <option key={s} value={s}>
              {s}
            </option>
          ))}
        </select>
        <a className="secondary" href={exportUrl({ q, tag })} download>
          {t("questions.export")}
        </a>
        <Link className="secondary" to="/questions/tags">
          {t("questions.tagsLink")}
        </Link>
        {canEdit && (
          <ImportButton
            onImported={() => {
              reload();
              reloadChoices(); // imported lines may bring new tags
            }}
          />
        )}
        {canEdit && (
          <button className="primary" type="button" onClick={() => setAdding(true)}>
            {t("questions.add")}
          </button>
        )}
      </div>

      <datalist id={TAG_LIST_ID}>
        {tags.map((s) => (
          <option key={s} value={s} />
        ))}
      </datalist>

      {canEdit && adding && (
        <QuestionForm
          className="screen add-form"
          initial={{ question: "", answer: "", tags: tag ? [tag] : [] }}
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
              <th>{t("questions.columns.question")}</th>
              <th>{t("questions.columns.answer")}</th>
              <th>{t("questions.columns.tags")}</th>
              <th />
            </tr>
          </thead>
          <tbody>
            {data?.items.map((item) => (
              <QuestionRow
                key={item.id}
                initial={item}
                canEdit={canEdit}
                onDeleted={() => {
                  reload();
                  reloadChoices(); // the last question with a tag may be gone
                }}
                onSaved={reloadChoices}
              />
            ))}
          </tbody>
        </table>
        {data && data.items.length === 0 && <p className="muted">{t("questions.empty")}</p>}
        {loadError && <p className="warning">{t("questions.loadError", { message: loadError })}</p>}
      </div>

      <Pager page={page} lastPage={lastPage} onChange={setPage} />
    </main>
  );
}

function QuestionRow({
  initial,
  canEdit,
  onDeleted,
  onSaved,
}: {
  initial: AdminQuestion;
  canEdit: boolean;
  onDeleted: () => void;
  onSaved: () => void;
}) {
  const { t } = useTranslation();
  const [q, setQ] = useState(initial);
  const [editing, setEditing] = useState(false);

  useEffect(() => setQ(initial), [initial]);

  async function remove() {
    if (!confirm(t("questions.confirmDelete", { question: q.question }))) return;
    try {
      await deleteQuestion(q.id);
    } catch (err) {
      if (!(err instanceof ApiError && err.status === 404)) {
        alert(t("questions.deleteFailed", { message: err instanceof Error ? err.message : String(err) }));
        return;
      }
    }
    onDeleted();
  }

  if (canEdit && editing) {
    return (
      <tr>
        <td colSpan={COLUMNS}>
          <QuestionForm
            initial={{ question: q.question, answer: q.answer, tags: q.tags }}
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
      <td title={t("questions.idTooltip", { id: q.id })}>{q.question}</td>
      <td>{q.answer}</td>
      <td className="tags">
        {q.tags.map((tag) => (
          <span key={tag} className="tag">
            {tag}
          </span>
        ))}
      </td>
      <td className="actions">
        {canEdit && (
          <>
            <button className="secondary" type="button" onClick={() => setEditing(true)}>
              {t("questions.edit")}
            </button>
            <button className="secondary danger" type="button" onClick={() => void remove()}>
              {t("questions.delete")}
            </button>
          </>
        )}
      </td>
    </tr>
  );
}
