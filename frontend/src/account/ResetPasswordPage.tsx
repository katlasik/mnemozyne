// Opened from the link in a password reset mail (`/reset-password?token=…`): sets a new password and logs in.

import { useState, type FormEvent } from "react";
import { Trans, useTranslation } from "react-i18next";
import { Link, useNavigate, useSearchParams } from "react-router-dom";

import { Header } from "../Header";
import { HttpError, resetPassword } from "./api";
import { PasswordRule } from "./LoginPage";
import { useSession } from "./session";

export type ResetErrorKey = "reset.invalidLink" | "login.errors.weakPassword" | "login.errors.failed";

/** Maps a failed reset to a message. */
export function resetErrorKey(err: unknown): ResetErrorKey {
  if (err instanceof HttpError && err.status === 400) {
    if (err.code === "invalid_link") return "reset.invalidLink";
    if (err.code === "weak_password") return "login.errors.weakPassword";
  }
  return "login.errors.failed";
}

export function ResetPasswordPage() {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const { setUser } = useSession();
  const [params] = useSearchParams();
  const token = params.get("token") ?? "";
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<ResetErrorKey | null>(token ? null : "reset.invalidLink");

  async function submit(e: FormEvent) {
    e.preventDefault();
    setBusy(true);
    setError(null);
    try {
      setUser(await resetPassword(token, password));
      navigate("/", { replace: true });
    } catch (err) {
      console.error(err);
      setError(resetErrorKey(err));
      setBusy(false);
    }
  }

  return (
    <main>
      <Header back />
      <form className="screen login-form" onSubmit={(e) => void submit(e)}>
        <h2>{t("reset.heading")}</h2>
        <label>
          {t("reset.password")}
          <input
            type="password"
            value={password}
            autoComplete="new-password"
            autoFocus
            onChange={(e) => setPassword(e.target.value)}
          />
        </label>
        <PasswordRule password={password} />
        {error && (
          <p className="warning">
            <Trans i18nKey={error} components={{ login: <Link to="/login" /> }} />
          </p>
        )}
        <div className="buttons">
          <button className="primary" type="submit" disabled={busy || !token}>
            {t("reset.submit")}
          </button>
        </div>
      </form>
    </main>
  );
}
