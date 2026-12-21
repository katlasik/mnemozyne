// Client for /api/admin/*, behind the questions page. Changes and the LLM tools need a logged-in user (401).

export interface AdminQuestion {
  id: string;
  question: string;
  answer: string;
  /** Sorted, as stored. */
  tags: string[];
}

export interface QuestionInput {
  question: string;
  answer: string;
  /** The whole set: saving replaces the question's tags. */
  tags: string[];
}

export interface Page {
  items: AdminQuestion[];
  total: number;
}

export class ApiError extends Error {
  constructor(
    message: string,
    readonly status: number,
  ) {
    super(message);
  }
}

async function api<T>(method: string, path: string, body?: unknown, signal?: AbortSignal): Promise<T> {
  const res = await fetch(path, {
    method,
    headers: body ? { "Content-Type": "application/json" } : {},
    body: body ? JSON.stringify(body) : undefined,
    signal,
  });
  if (res.status === 204) return null as T;
  const data = await res.json().catch(() => ({}));
  if (!res.ok) throw new ApiError(data.error || `HTTP ${res.status}`, res.status);
  return data as T;
}

const questionPath = (id: string) => `/api/admin/questions/${encodeURIComponent(id)}`;

/** The question list's filters; an empty one matches everything. */
export interface QuestionFilter {
  q: string;
  tag: string;
}

/** Query parameters for the filters that are set. */
function filterParams(filter: QuestionFilter): URLSearchParams {
  const params = new URLSearchParams();
  if (filter.q) params.set("q", filter.q);
  if (filter.tag) params.set("tag", filter.tag);
  return params;
}

export const listQuestions = (filter: QuestionFilter & { page: number; perPage: number }, signal?: AbortSignal) => {
  const params = filterParams(filter);
  params.set("page", String(filter.page));
  params.set("per_page", String(filter.perPage));
  return api<Page>("GET", `/api/admin/questions?${params}`, undefined, signal);
};

/** Download URL of every question matching `filter`, as a questions.jsonl file. */
export function exportUrl(filter: QuestionFilter): string {
  const params = filterParams(filter).toString();
  return params ? `/api/admin/questions/export?${params}` : "/api/admin/questions/export";
}

/** What an import did; `updated`: lines with the id of an existing question, `skipped`: lines with a taken text. */
export interface ImportReport {
  added: number;
  updated: number;
  skipped: number;
}

/** A line the server refused, numbered from 1; `error` as in its 400 messages (`invalid json`, `invalid answer`, …). */
export interface BadLine {
  line: number;
  error: string;
}

/** An import refused because of bad lines; nothing was imported. `lines`: the first of them, `total`: how many. */
export class ImportRefused extends Error {
  constructor(
    readonly lines: BadLine[],
    readonly total: number,
  ) {
    super("invalid lines");
  }
}

/** Sends a `questions.jsonl` file as it is; throws `ImportRefused` when any line is bad. */
export async function importQuestions(file: string): Promise<ImportReport> {
  const res = await fetch("/api/admin/questions/import", {
    method: "POST",
    headers: { "Content-Type": "application/x-ndjson" },
    body: file,
  });
  const data = await res.json().catch(() => ({}));
  if (res.status === 400 && Array.isArray(data.lines)) throw new ImportRefused(data.lines, data.bad_lines);
  if (!res.ok) throw new ApiError(data.error || `HTTP ${res.status}`, res.status);
  return data as ImportReport;
}

export const createQuestion =(input: QuestionInput) => api<AdminQuestion>("POST", "/api/admin/questions", input);
export const updateQuestion = (id: string, input: QuestionInput) => api<AdminQuestion>("PUT", questionPath(id), input);
export const deleteQuestion = (id: string) => api<null>("DELETE", questionPath(id));

/** A tag, used or not, with how many questions have it. */
export interface TagInfo {
  name: string;
  description: string | null;
  count: number;
}

export interface TagInput {
  name: string;
  /** Blank: none. */
  description: string;
}

const tagPath = (name: string) => `/api/admin/tags/${encodeURIComponent(name)}`;

/** Every tag, sorted by name. */
export const listTags = (signal?: AbortSignal) => api<TagInfo[]>("GET", "/api/admin/tags", undefined, signal);
export const createTag = (input: TagInput) => api<TagInfo>("POST", "/api/admin/tags", input);
/** Renames the tag on every question that has it. */
export const updateTag = (name: string, input: TagInput) => api<TagInfo>("PUT", tagPath(name), input);
export const deleteTag = (name: string) => api<null>("DELETE", tagPath(name));

/** The question as it stands in the form, for the LLM tools. */
export interface Draft {
  question: string;
  answer: string;
  tags?: string[];
}

/** Existing tags the LLM chose, and possibly one new tag. */
export interface TagSuggestion {
  tags: string[];
  new_tag: string | null;
}

export interface CheckReport {
  ok: boolean;
  problems: string[];
  suggested_question: string | null;
  suggested_answer: string | null;
}

export interface Rephrasing {
  question: string;
  answer: string;
}

export const suggestTags = (draft: Draft) => api<TagSuggestion>("POST", "/api/admin/questions/autotag", draft);
export const checkQuestion = (draft: Draft) => api<CheckReport>("POST", "/api/admin/questions/check", draft);
export const rephraseQuestion = (draft: Draft) =>
  api<{ options: Rephrasing[] }>("POST", "/api/admin/questions/rephrase", draft).then((r) => r.options);

export type JobState = "idle" | "running" | "stopping" | "stopped" | "finished" | "failed";

/** Progress of the server's auto-tagging of untagged questions. */
export interface JobStatus {
  state: JobState;
  done: number;
  total: number;
  /** Questions that got at least one tag. */
  tagged: number;
  failed: number;
}

const JOB_PATH = "/api/admin/autotag-job";

export const jobStatus = (signal?: AbortSignal) => api<JobStatus>("GET", JOB_PATH, undefined, signal);
export const startJob = () => api<JobStatus>("POST", JOB_PATH);
export const stopJob = () => api<JobStatus>("DELETE", JOB_PATH);
