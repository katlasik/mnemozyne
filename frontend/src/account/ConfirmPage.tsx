// Opened from the link in a confirmation mail (`/confirm?token=…`): confirms the address and logs the player in.

import { useEffect, useState } from "react";
import { Trans, useTranslation } from "react-i18next";
import { Link, useNavigate, useSearchParams } from "react-router-dom";

import { Header } from "../Header";
import { confirmEmail, HttpError, type User } from "./api";
import { useSession } from "./session";

export type ConfirmErrorKey = "confirm.invalidLink" | "confirm.alreadyConfirmed" | "confirm.failed";

/** Maps a failed confirmation to a message. */
export function confirmErrorKey(err: unknown): ConfirmErrorKey {
  if (err instanceof HttpError) {
    if (err.status === 400 && err.code === "invalid_link") return "confirm.invalidLink";
    if (err.status === 409 && err.code === "already_confirmed") return "confirm.alreadyConfirmed";
  }
  return "confirm.failed";
}

const confirmations = new Map<string, Promise<User>>();

/**
 * Sends each token to the server once, however often it is asked: a link logs in only once, and StrictMode runs
 * effects twice. `send` is the request, replaceable in tests.
 */
export function confirmOnce(token: string, send: (token: string) => Promise<User> = confirmEmail): Promise<User> {
  let confirmation = confirmations.get(token);
  if (!confirmation) {
    confirmation = send(token);
    confirmations.set(token, confirmation);
  }
  return confirmation;
}

export function ConfirmPage() {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const { setUser } = useSession();
  const [params] = useSearchParams();
  const token = params.get("token") ?? "";
  const [error, setError] = useState<ConfirmErrorKey | null>(token ? null : "confirm.invalidLink");

  useEffect(() => {
    if (!token) return;
    let current = true;
    confirmOnce(token)
      .then((user) => {
        if (!current) return;
        setUser(user);
        navigate("/", { replace: true });
      })
      .catch((err: unknown) => {
        if (!current) return;
        console.error(err);
        setError(confirmErrorKey(err));
      });
    return () => {
      current = false;
    };
  }, [token, setUser, navigate]);

  return (
    <main>
      <Header back />
      <div className="screen login-form">
        <h2>{t("confirm.heading")}</h2>
        {error ? (
          <p className="warning">
            <Trans i18nKey={error} components={{ login: <Link to="/login" /> }} />
          </p>
        ) : (
          <p className="muted">{t("confirm.working")}</p>
        )}
      </div>
    </main>
  );
}
