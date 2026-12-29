// Log in with e-mail and password, create an account (player name, e-mail, password), confirm a new account's address
// with the mailed code, or set a new password with a mailed code, all on the same page.

import { useEffect, useState, type FormEvent } from "react";
import { Trans, useTranslation } from "react-i18next";
import { useNavigate, useSearchParams } from "react-router-dom";

import { Header } from "../Header";
import {
  confirmEmail,
  fetchProviders,
  forgotPassword,
  GOOGLE_LOGIN_URL,
  HttpError,
  login,
  register,
  resendConfirmation,
  resetPassword,
  type Registration,
} from "./api";
import { useSession } from "./session";

/** The server's limits on registration (it answers 400 when they are broken). */
export const MAX_NAME_CHARS = 50;
const MIN_PASSWORD_CHARS = 8;
export const MAX_EMAIL_CHARS = 254;

/** `confirm`: the code that activates a new account; `reset`: the code and a new password. */
export type Mode = "login" | "register" | "confirm" | "reset";

export type ErrorKey =
  | "login.errors.wrongCredentials"
  | "login.errors.emailTaken"
  | "login.errors.nameTaken"
  | "login.errors.badEmail"
  | "login.errors.emptyName"
  | "login.errors.longName"
  | "login.errors.weakPassword"
  | "login.errors.notConfirmed"
  | "login.errors.invalidCode"
  | "login.errors.googleEmailTaken"
  | "login.errors.googleFailed"
  | "login.errors.failed";

/** What the server's `?error=` means when a Google login sends the player back here (`backend/src/google.rs`). */
const GOOGLE_ERRORS: Record<string, ErrorKey> = {
  google_email_taken: "login.errors.googleEmailTaken",
  google_failed: "login.errors.googleFailed",
};

/** The message for the `error` query parameter of a failed Google login, if there is one. */
export function googleErrorKey(param: string | null): ErrorKey | null {
  if (param === null) return null;
  return GOOGLE_ERRORS[param] ?? "login.errors.googleFailed";
}

/** What the page says once a mail with a code went out (or may have), or why it asks for one. */
type Notice = "login.registered" | "login.notConfirmed" | "login.resent" | "login.resetSent";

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

/**
 * The server's rule for a new password: at least `MIN_PASSWORD_CHARS` characters, a letter of any alphabet (so `ą`
 * counts) and a digit 0–9.
 */
export function strongPassword(password: string): boolean {
  return [...password].length >= MIN_PASSWORD_CHARS && /\p{Alphabetic}/u.test(password) && /[0-9]/.test(password);
}

/** The password rule under a new-password field; it turns green once the typed password follows it. */
export function PasswordRule({ password }: { password: string }) {
  const { t } = useTranslation();
  return (
    <p className={strongPassword(password) ? "password-rule met" : "password-rule muted"}>
      {t("login.passwordRule", { min: MIN_PASSWORD_CHARS })}
    </p>
  );
}

/** The message for a 400 about the player name, if the name is what breaks the limits. */
export function nameErrorKey(name: string): ErrorKey | null {
  const trimmed = name.trim();
  if (!trimmed) return "login.errors.emptyName";
  if ([...trimmed].length > MAX_NAME_CHARS) return "login.errors.longName";
  return null;
}

/** Maps a failed login or registration to a message; for a 400 it tells which limit the input breaks. */
export function authErrorKey(err: unknown, { email, name }: Registration): ErrorKey {
  if (err instanceof HttpError) {
    if (err.status === 401) return "login.errors.wrongCredentials";
    if (err.status === 403 && err.code === "email_not_confirmed") return "login.errors.notConfirmed";
    if (err.status === 409) return err.code === "email_taken" ? "login.errors.emailTaken" : "login.errors.nameTaken";
    if (err.status === 400) {
      if (err.code === "weak_password") return "login.errors.weakPassword";
      if (err.code === "invalid_code") return "login.errors.invalidCode";
      const nameError = nameErrorKey(name);
      if (nameError) return nameError;
      if (!plausibleEmail(email.trim())) return "login.errors.badEmail";
    }
  }
  return "login.errors.failed";
}

const HEADINGS = {
  login: "login.heading",
  register: "login.registerHeading",
  confirm: "login.confirmHeading",
  reset: "login.resetHeading",
} as const;

const SUBMIT_LABELS = {
  login: "account.logIn",
  register: "login.register",
  confirm: "login.confirm",
  reset: "login.resetSubmit",
} as const;

export function LoginPage() {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const { setUser } = useSession();
  const [params] = useSearchParams();
  const [mode, setMode] = useState<Mode>("login");
  const [name, setName] = useState("");
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [code, setCode] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<ErrorKey | null>(() => googleErrorKey(params.get("error")));
  const [notice, setNotice] = useState<Notice | null>(null);
  const [google, setGoogle] = useState(false);
  const registering = mode === "register";
  const resetting = mode === "reset";
  const askingForCode = mode === "confirm" || resetting;

  useEffect(() => {
    const controller = new AbortController();
    fetchProviders(controller.signal)
      .then((providers) => setGoogle(providers.google))
      .catch((err: unknown) => {
        // without the list, the page offers only the password
        if (!controller.signal.aborted) console.error(err);
      });
    return () => controller.abort();
  }, []);

  /** Shows the code field for `next`, with `why` above it. */
  function askForCode(next: "confirm" | "reset", why: Notice) {
    setMode(next);
    setCode("");
    setNotice(why);
  }

  /** Sends the form for the current mode; a login, a confirmation or a reset ends logged in. */
  async function send(registration: Registration) {
    const credentials = { email: email.trim(), password };
    if (mode === "register") {
      await register(registration);
      askForCode("confirm", "login.registered");
      return null;
    }
    if (mode === "confirm") return confirmEmail(credentials, code.trim());
    if (mode === "reset") return resetPassword(credentials.email, code.trim(), password);
    return login(credentials);
  }

  async function submit(e: FormEvent) {
    e.preventDefault();
    const registration = { email, name, password };
    setBusy(true);
    setError(null);
    setNotice(null);
    try {
      const user = await send(registration);
      if (user) {
        setUser(user);
        navigate("/");
        return;
      }
    } catch (err) {
      console.error(err);
      const key = authErrorKey(err, registration);
      if (key === "login.errors.notConfirmed") askForCode("confirm", "login.notConfirmed");
      else setError(key);
    }
    setBusy(false);
  }

  /** Asks the server to mail a code to the typed address, then shows `sent` (and, for a reset, the code field). */
  async function mailCode(sendMail: (email: string) => Promise<null>, sent: Notice) {
    setError(null);
    setNotice(null);
    if (!plausibleEmail(email.trim())) {
      setError("login.errors.badEmail");
      return;
    }
    setBusy(true);
    try {
      await sendMail(email.trim());
      if (sent === "login.resetSent") {
        setPassword("");
        askForCode("reset", sent);
      } else setNotice(sent);
    } catch (err) {
      console.error(err);
      setError("login.errors.failed");
    }
    setBusy(false);
  }

  function switchTo(next: Mode) {
    setMode(next);
    setError(null);
    setNotice(null);
  }

  const switchButton = (next: Mode) => (
    <button className="link" type="button" disabled={busy} onClick={() => switchTo(next)} />
  );

  return (
    <main>
      <Header back />
      <form className="screen login-form" onSubmit={(e) => void submit(e)}>
        <h2>{t(HEADINGS[mode])}</h2>
        {registering && (
          <label>
            {t("login.name")}
            <input value={name} autoComplete="nickname" autoFocus onChange={(e) => setName(e.target.value)} />
          </label>
        )}
        <label>
          {t("login.email")}
          <input
            type="email"
            value={email}
            autoComplete="email"
            autoFocus={mode === "login"}
            readOnly={askingForCode}
            onChange={(e) => setEmail(e.target.value)}
          />
        </label>
        {notice && <p className="notice">{t(notice, { email: email.trim() })}</p>}
        {askingForCode && (
          <label>
            {t("login.code")}
            <input
              value={code}
              inputMode="numeric"
              autoComplete="one-time-code"
              autoFocus
              onChange={(e) => setCode(e.target.value)}
            />
          </label>
        )}
        {mode !== "confirm" && (
          <label>
            {t(resetting ? "login.newPassword" : "login.password")}
            <input
              type="password"
              value={password}
              autoComplete={mode === "login" ? "current-password" : "new-password"}
              onChange={(e) => setPassword(e.target.value)}
            />
          </label>
        )}
        {(registering || resetting) && <PasswordRule password={password} />}
        {mode === "login" && (
          <p className="muted switch-mode">
            <button className="link" type="button" disabled={busy} onClick={() => void mailCode(forgotPassword, "login.resetSent")}>
              {t("login.forgot")}
            </button>
          </p>
        )}
        {error && <p className="warning">{t(error, { max: MAX_NAME_CHARS })}</p>}
        <div className="buttons">
          <button className="primary" type="submit" disabled={busy}>
            {t(SUBMIT_LABELS[mode])}
          </button>
          {askingForCode && (
            <button
              className="secondary"
              type="button"
              disabled={busy}
              onClick={() =>
                void (resetting
                  ? mailCode(forgotPassword, "login.resetSent")
                  : mailCode(resendConfirmation, "login.resent"))
              }
            >
              {t("login.resend")}
            </button>
          )}
        </div>
        {mode === "login" && google && (
          <div className="buttons">
            <a className="secondary" href={GOOGLE_LOGIN_URL}>
              {t("login.google")}
            </a>
          </div>
        )}
        <p className="muted switch-mode">
          {mode === "login" ? (
            <Trans i18nKey="login.toRegister" components={{ switch: switchButton("register") }} />
          ) : registering ? (
            <Trans i18nKey="login.toLogin" components={{ switch: switchButton("login") }} />
          ) : (
            <Trans i18nKey="login.backToLogin" components={{ switch: switchButton("login") }} />
          )}
        </p>
      </form>
    </main>
  );
}
