// Client for /api/admin/*.

export interface AdminQuestion {
  id: string;
  source: string | null;
  question: string;
  answer: string;
}

export interface QuestionInput {
  source: string;
  question: string;
  answer: string;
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

export const listQuestions = (
  filter: { q: string; source: string; page: number; perPage: number },
  signal?: AbortSignal,
) => {
  const params = new URLSearchParams({ page: String(filter.page), per_page: String(filter.perPage) });
  if (filter.q) params.set("q", filter.q);
  if (filter.source) params.set("source", filter.source);
  return api<Page>("GET", `/api/admin/questions?${params}`, undefined, signal);
};

export const listSources = () => api<string[]>("GET", "/api/admin/sources");
export const createQuestion = (input: QuestionInput) => api<AdminQuestion>("POST", "/api/admin/questions", input);
export const updateQuestion = (id: string, input: QuestionInput) => api<AdminQuestion>("PUT", questionPath(id), input);
export const deleteQuestion = (id: string) => api<null>("DELETE", questionPath(id));
