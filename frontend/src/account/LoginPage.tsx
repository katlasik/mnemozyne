// Log in with e-mail and password, or create an account (player name, e-mail, password) on the same page.
// When the server offers it, also "Sign in with Google": the server sends the browser to Google and back,
// to `/` when logged in, to `/login?google=signup` for a new player to pick a name, or to
// `/login?error=google` when it failed.

import { useEffect, useState, type FormEvent } from "react";
import { Trans, useTranslation } from "react-i18next";
import { useNavigate, useSearchParams } from "react-router-dom";

import { Header } from "../Header";
import {
  completeGoogleSignup,
  fetchAuthConfig,
  GOOGLE_LOGIN_URL,
  HttpError,
  login,
  register,
  type Registration,
} from "./api";
import { useSession } from "./session";

/** The server's limits on registration (it answers 400 when they are broken). */
export const MAX_NAME_CHARS = 50;
export const MIN_PASSWORD_CHARS = 6;
export const MAX_EMAIL_CHARS = 254;

/** `googleSignup`: back from Google as a new player, who picks a player name. */
export type Mode = "login" | "register" | "googleSignup";

export type ErrorKey =
  | "login.errors.wrongCredentials"
  | "login.errors.emailTaken"
  | "login.errors.nameTaken"
  | "login.errors.badEmail"
  | "login.errors.emptyName"
  | "login.errors.longName"
  | "login.errors.shortPassword"
  | "login.errors.failed"
  | "login.errors.google";

/** What the page shows first, from the query the server's Google redirect leaves. */
export function initialView(params: URLSearchParams): { mode: Mode; error: ErrorKey | null } {
  if (params.get("google") === "signup") return { mode: "googleSignup", error: null };
  return { mode: "login", error: params.get("error") === "google" ? "login.errors.google" : null };
}

/**
 * The server's format check of an e-mail (trimmed): at most `MAX_EMAIL_CHARS`, exactly one `@` with something
 * on both sides, and a dot after the `@`.
 */
export function plausibleEmail(email: string): boolean {
  const parts = email.split("@");
  return (
    [...email].length <= MAX_EMAIL_CHARS &&
    parts.length === 2 &&
    parts[0] !== "" &&
    parts[1] !== "" &&
    parts[1].includes(".")
  );
}

/** The message for a 400 about the player name, if the name is what breaks the limits. */
export function nameErrorKey(name: string): ErrorKey | null {
  const trimmed = name.trim();
  if (!trimmed) return "login.errors.emptyName";
  if ([...trimmed].length > MAX_NAME_CHARS) return "login.errors.longName";
  return null;
}

const conflictKey = (err: HttpError): ErrorKey =>
  err.code === "email_taken" ? "login.errors.emailTaken" : "login.errors.nameTaken";

/** Maps a failed login or registration to a message; for a 400 it tells which limit the input breaks. */
export function authErrorKey(err: unknown, { email, name, password }: Registration): ErrorKey {
  if (err instanceof HttpError) {
    if (err.status === 401) return "login.errors.wrongCredentials";
    if (err.status === 409) return conflictKey(err);
    if (err.status === 400) {
      const nameError = nameErrorKey(name);
      if (nameError) return nameError;
      if (!plausibleEmail(email.trim())) return "login.errors.badEmail";
      if ([...password].length < MIN_PASSWORD_CHARS) return "login.errors.shortPassword";
    }
  }
  return "login.errors.failed";
}

/** Maps a failed Google signup to a message; 401: the signup expired, so the Google login has to start again. */
export function googleSignupErrorKey(err: unknown, name: string): ErrorKey {
  if (err instanceof HttpError) {
    if (err.status === 401) return "login.errors.google";
    if (err.status === 409) return conflictKey(err);
    if (err.status === 400) return nameErrorKey(name) ?? "login.errors.failed";
  }
  return "login.errors.failed";
}

const HEADINGS = {
  login: "login.heading",
  register: "login.registerHeading",
  googleSignup: "login.pickNameHeading",
} as const;

const SUBMIT_LABELS = {
  login: "account.logIn",
  register: "login.register",
  googleSignup: "login.save",
} as const;

export function LoginPage() {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const [params] = useSearchParams();
  const { setUser } = useSession();
  const [initial] = useState(() => initialView(params));
  const [mode, setMode] = useState<Mode>(initial.mode);
  const [name, setName] = useState("");
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<ErrorKey | null>(initial.error);
  const [google, setGoogle] = useState(false);
  const registering = mode === "register";
  const pickingName = mode === "googleSignup";

  useEffect(() => {
    const abort = new AbortController();
    fetchAuthConfig(abort.signal)
      .then((config) => setGoogle(config.google))
      .catch((e) => {
        if (!abort.signal.aborted) console.error(e);
      });
    return () => abort.abort();
  }, []);

  async function submit(e: FormEvent) {
    e.preventDefault();
    const registration = { email, name, password };
    setBusy(true);
    setError(null);
    try {
      if (pickingName) setUser(await completeGoogleSignup(name));
      else setUser(await (registering ? register(registration) : login({ email, password })));
      navigate("/", { replace: pickingName });
    } catch (err) {
      console.error(err);
      setError(pickingName ? googleSignupErrorKey(err, name) : authErrorKey(err, registration));
      setBusy(false);
    }
  }

  function switchTo(next: Mode) {
    setMode(next);
    setError(null);
  }

  const switchButton = (next: Mode) => (
    <button className="link" type="button" disabled={busy} onClick={() => switchTo(next)} />
  );

  return (
    <main>
      <Header back />
      <form className="screen login-form" onSubmit={(e) => void submit(e)}>
        <h2>{t(HEADINGS[mode])}</h2>
        {(registering || pickingName) && (
          <label>
            {t("login.name")}
            <input value={name} autoComplete="nickname" autoFocus onChange={(e) => setName(e.target.value)} />
          </label>
        )}
        {pickingName && <p className="muted note">{t("login.pickNameNote")}</p>}
        {!pickingName && (
          <>
            <label>
              {t("login.email")}
              <input
                type="email"
                value={email}
                autoComplete="email"
                autoFocus={!registering}
                onChange={(e) => setEmail(e.target.value)}
              />
            </label>
            <label>
              {t("login.password")}
              <input
                type="password"
                value={password}
                autoComplete={registering ? "new-password" : "current-password"}
                onChange={(e) => setPassword(e.target.value)}
              />
            </label>
          </>
        )}
        {error && <p className="warning">{t(error, { max: MAX_NAME_CHARS, min: MIN_PASSWORD_CHARS })}</p>}
        <div className="buttons">
          <button className="primary" type="submit" disabled={busy}>
            {t(SUBMIT_LABELS[mode])}
          </button>
        </div>
        {!pickingName && (
          <p className="muted switch-mode">
            {registering ? (
              <Trans i18nKey="login.toLogin" components={{ switch: switchButton("login") }} />
            ) : (
              <Trans i18nKey="login.toRegister" components={{ switch: switchButton("register") }} />
            )}
          </p>
        )}
        {!pickingName && google && (
          <>
            <p className="divider">{t("login.or")}</p>
            <a className="secondary google-login" href={GOOGLE_LOGIN_URL}>
              {t("login.google")}
            </a>
          </>
        )}
      </form>
    </main>
  );
}
