// Client for /api/admin/* (and the public tag list the editor suggests from).

import type { TagCount } from "../game/api";

export interface AdminQuestion {
  id: string;
  source: string | null;
  question: string;
  answer: string;
  /** Sorted, as stored. */
  tags: string[];
}

export interface QuestionInput {
  source: string;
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

/** The admin list's filters; an empty one matches everything. */
export interface QuestionFilter {
  q: string;
  source: string;
  tag: string;
}

/** Query parameters for the filters that are set. */
function filterParams(filter: QuestionFilter): URLSearchParams {
  const params = new URLSearchParams();
  if (filter.q) params.set("q", filter.q);
  if (filter.source) params.set("source", filter.source);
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

export const listSources = () => api<string[]>("GET", "/api/admin/sources");
/** Tags in use, sorted. */
export const listTags = () => api<TagCount[]>("GET", "/api/tags").then((tags) => tags.map((t) => t.tag));
export const createQuestion = (input: QuestionInput) => api<AdminQuestion>("POST", "/api/admin/questions", input);
export const updateQuestion = (id: string, input: QuestionInput) => api<AdminQuestion>("PUT", questionPath(id), input);
export const deleteQuestion = (id: string) => api<null>("DELETE", questionPath(id));
