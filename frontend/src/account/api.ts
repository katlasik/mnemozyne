// Client for logging in and the player's profile. The token is an HttpOnly cookie the browser sends
// by itself; this code never sees it.

export interface User {
  /** The public player name. */
  name: string;
}

/** `GET /api/me`: the player's own account. */
export interface Account extends User {
  /** Private, never shown to other players. */
  email: string;
  /** Logs in with Google, so has no password to change. */
  google: boolean;
}

export interface Credentials {
  email: string;
  password: string;
}

export interface Registration extends Credentials {
  name: string;
}

/** `GET /api/auth/providers`: the other ways to log in that the server offers. */
export interface Providers {
  google: boolean;
}

export interface GameSummary {
  id: number;
  started_at: string;
  /** null: the game was not played to the end. */
  finished_at: string | null;
  correct: number;
  answered: number;
}

/** `GET /api/profile?page=`: the player's name and one page of their games. */
export interface Profile {
  name: string;
  /** This page's games, newest first. */
  games: GameSummary[];
  per_page: number;
  /** All the player's games, not only this page's. */
  game_count: number;
  /** Correct answers in all the player's games. */
  correct_total: number;
}

export interface GameAnswer {
  question: string;
  expected: string;
  transcript: string;
  correct: boolean;
  /** Why a wrong answer was wrong, written after the game (ADR 0049); null when it wasn't ready in time. */
  explanation: string | null;
  /** A Polish Wikipedia article title that goes with `explanation`. */
  article: string | null;
}

export interface GameDetails {
  id: number;
  started_at: string;
  finished_at: string | null;
  /** In answer order. */
  answers: GameAnswer[];
}

/**
 * A failed request, with its HTTP status (0: the server could not be reached) and the `error` code from
 * the response body when the server sent one (409: `email_taken` or `name_taken`; 401: `wrong_password`;
 * 403: `email_not_confirmed`; 400: `weak_password` or `invalid_code`).
 */
export class HttpError extends Error {
  constructor(
    readonly status: number,
    readonly code?: string,
  ) {
    super(`HTTP ${status}`);
  }
}

/** The `error` field of a JSON error body, if there is one. */
async function errorCode(res: Response): Promise<string | undefined> {
  try {
    const body: unknown = await res.json();
    if (body && typeof body === "object" && "error" in body && typeof body.error === "string") return body.error;
  } catch {
    // no JSON body
  }
  return undefined;
}

async function request<T>(method: string, path: string, body?: unknown, signal?: AbortSignal): Promise<T> {
  let res: Response;
  try {
    res = await fetch(path, {
      method,
      headers: body ? { "Content-Type": "application/json" } : {},
      body: body ? JSON.stringify(body) : undefined,
      signal,
    });
  } catch (e) {
    if (signal?.aborted) throw e;
    throw new HttpError(0);
  }
  if (!res.ok) throw new HttpError(res.status, await errorCode(res));
  if (res.status === 204) return null as T;
  return res.json();
}

/** The logged-in player, or null when logged out (401). */
export async function fetchMe(signal?: AbortSignal): Promise<Account | null> {
  try {
    return await request<Account>("GET", "/api/me", undefined, signal);
  } catch (e) {
    if (e instanceof HttpError && e.status === 401) return null;
    throw e;
  }
}

/** A full-page navigation, not a fetch: it sends the player to Google and comes back to the game, logged in. */
export const GOOGLE_LOGIN_URL = "/api/auth/google/start";
export const fetchProviders = (signal?: AbortSignal) =>
  request<Providers>("GET", "/api/auth/providers", undefined, signal);

export const login = (credentials: Credentials) => request<User>("POST", "/api/auth/login", credentials);
/** Creates an unconfirmed account and mails it a confirmation code; the player is not logged in yet. */
export const register = (registration: Registration) => request<null>("POST", "/api/auth/register", registration);
/** Confirms the address with the mailed code and logs the player in with their credentials. */
export const confirmEmail = (credentials: Credentials, code: string) =>
  request<User>("POST", "/api/auth/confirm", { ...credentials, code });
/** Mails a new confirmation code if the account waits for one (the account service limits how often). */
export const resendConfirmation = (email: string) =>
  request<null>("POST", "/api/auth/resend-confirmation", { email });
/** Mails a code that sets a new password, if the account exists (the account service limits how often). */
export const forgotPassword = (email: string) => request<null>("POST", "/api/auth/forgot-password", { email });
/** Sets a new password with the mailed code and logs the player in; a code works once. */
export const resetPassword = (email: string, code: string, password: string) =>
  request<User>("POST", "/api/auth/reset-password", { email, code, password });
export const logout = () => request<null>("POST", "/api/auth/logout");

export const renameAccount = (name: string) => request<User>("PATCH", "/api/account/name", { name });
export const changePassword = (current: string, newPassword: string) =>
  request<null>("POST", "/api/account/password", { current, new: newPassword });
/** Deletes the account with its games and logs out; `confirmName` is the player name typed again. */
export const deleteAccount = (confirmName: string) =>
  request<null>("DELETE", "/api/account", { confirm_name: confirmName });

/** `page` is 1-based. */
export const fetchProfile = (page: number, signal?: AbortSignal) =>
  request<Profile>("GET", `/api/profile?page=${encodeURIComponent(page)}`, undefined, signal);
export const fetchGame = (id: number) => request<GameDetails>("GET", `/api/games/${encodeURIComponent(id)}`);
