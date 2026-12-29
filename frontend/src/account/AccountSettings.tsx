// "Ustawienia konta" at the bottom of the profile: the player name, the e-mail (read-only, as changing it would
// need e-mail verification), the password (not for Google players, who have none) and deleting the account.

import { useEffect, useState, type FormEvent, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { useNavigate } from "react-router-dom";

import { changePassword, deleteAccount, fetchMe, HttpError, renameAccount, type Account } from "./api";
import { MAX_NAME_CHARS, nameErrorKey, PasswordRule, type ErrorKey } from "./LoginPage";
import { useSession } from "./session";

type SettingsErrorKey = ErrorKey | "profile.settings.password.wrong" | "profile.settings.delete.mismatch";

/** A 401 that means the login expired, not a wrong current password. */
export const loggedOut = (err: unknown) =>
  err instanceof HttpError && err.status === 401 && err.code !== "wrong_password";

export function renameErrorKey(err: unknown, name: string): ErrorKey {
  if (err instanceof HttpError) {
    if (err.status === 409) return "login.errors.nameTaken";
    if (err.status === 400) return nameErrorKey(name) ?? "login.errors.failed";
  }
  return "login.errors.failed";
}

export function passwordErrorKey(err: unknown): SettingsErrorKey {
  if (err instanceof HttpError) {
    if (err.status === 401 && err.code === "wrong_password") return "profile.settings.password.wrong";
    if (err.status === 400 && err.code === "weak_password") return "login.errors.weakPassword";
  }
  return "login.errors.failed";
}

export function deleteErrorKey(err: unknown): SettingsErrorKey {
  return err instanceof HttpError && err.status === 400 ? "profile.settings.delete.mismatch" : "login.errors.failed";
}

/** Whether the typed name confirms deleting the account: the server compares it trimmed and ignoring case. */
export const confirmsName = (typed: string, name: string) => typed.trim().toLowerCase() === name.toLowerCase();

export function AccountSettings({ onRenamed }: { onRenamed: (name: string) => void }) {
  const { t } = useTranslation();
  const { setUser } = useSession();
  const [account, setAccount] = useState<Account | null>(null);
  const [loadError, setLoadError] = useState(false);

  useEffect(() => {
    const abort = new AbortController();
    fetchMe(abort.signal)
      .then((me) => (me ? setAccount(me) : setUser(null)))
      .catch((err) => {
        if (abort.signal.aborted) return;
        console.error(err);
        setLoadError(true);
      });
    return () => abort.abort();
  }, [setUser]);

  /** Logs out when the login expired; true when it did. */
  function expired(err: unknown) {
    if (!loggedOut(err)) return false;
    setUser(null);
    return true;
  }

  const update = (patch: Partial<Account>) => setAccount((a) => a && { ...a, ...patch });

  return (
    <section className="screen settings">
      <h3>{t("profile.settings.heading")}</h3>
      {loadError && <p className="warning">{t("profile.settings.loadError")}</p>}
      {account && (
        <div className="settings-cards">
          <NameCard
            name={account.name}
            expired={expired}
            onRenamed={(name) => {
              update({ name });
              setUser({ name });
              onRenamed(name);
            }}
          />
          <Card heading={t("login.email")}>
            <div className="settings-row">
              <span className="value">{account.email}</span>
            </div>
          </Card>
          {!account.google && <PasswordCard expired={expired} />}
          <DeleteCard name={account.name} expired={expired} />
        </div>
      )}
    </section>
  );
}

function Card({ heading, danger = false, children }: { heading: string; danger?: boolean; children: ReactNode }) {
  return (
    <div className={`settings-card${danger ? " danger-zone" : ""}`}>
      <h4>{heading}</h4>
      {children}
    </div>
  );
}

interface CardProps {
  expired: (err: unknown) => boolean;
}

function NameCard({ name, expired, onRenamed }: CardProps & { name: string; onRenamed: (name: string) => void }) {
  const { t } = useTranslation();
  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState(name);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<ErrorKey | null>(null);

  function edit() {
    setDraft(name);
    setError(null);
    setEditing(true);
  }

  async function submit(e: FormEvent) {
    e.preventDefault();
    setBusy(true);
    setError(null);
    try {
      onRenamed((await renameAccount(draft)).name);
      setEditing(false);
    } catch (err) {
      console.error(err);
      if (!expired(err)) setError(renameErrorKey(err, draft));
    }
    setBusy(false);
  }

  return (
    <Card heading={t("login.name")}>
      {editing ? (
        <form className="settings-form" onSubmit={(e) => void submit(e)}>
          <input
            aria-label={t("login.name")}
            value={draft}
            autoComplete="nickname"
            autoFocus
            onChange={(e) => setDraft(e.target.value)}
          />
          <p className="muted">{t("login.pickNameNote")}</p>
          {error && <p className="warning">{t(error, { max: MAX_NAME_CHARS })}</p>}
          <FormButtons busy={busy} submit={t("login.save")} onCancel={() => setEditing(false)} />
        </form>
      ) : (
        <div className="settings-row">
          <span className="value">{name}</span>
          <button className="secondary" type="button" onClick={edit}>
            {t("profile.settings.change")}
          </button>
        </div>
      )}
    </Card>
  );
}

function PasswordCard({ expired }: CardProps) {
  const { t } = useTranslation();
  const [editing, setEditing] = useState(false);
  const [current, setCurrent] = useState("");
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<SettingsErrorKey | null>(null);
  const [saved, setSaved] = useState(false);

  function edit() {
    setCurrent("");
    setPassword("");
    setError(null);
    setSaved(false);
    setEditing(true);
  }

  async function submit(e: FormEvent) {
    e.preventDefault();
    setBusy(true);
    setError(null);
    try {
      await changePassword(current, password);
      setEditing(false);
      setSaved(true);
    } catch (err) {
      console.error(err);
      if (!expired(err)) setError(passwordErrorKey(err));
    }
    setBusy(false);
  }

  return (
    <Card heading={t("login.password")}>
      {editing ? (
        <form className="settings-form" onSubmit={(e) => void submit(e)}>
          <label>
            {t("profile.settings.password.current")}
            <input
              type="password"
              value={current}
              autoComplete="current-password"
              autoFocus
              onChange={(e) => setCurrent(e.target.value)}
            />
          </label>
          <label>
            {t("profile.settings.password.new")}
            <input
              type="password"
              value={password}
              autoComplete="new-password"
              onChange={(e) => setPassword(e.target.value)}
            />
          </label>
          <PasswordRule password={password} />
          {error && <p className="warning">{t(error)}</p>}
          <FormButtons busy={busy} submit={t("login.save")} onCancel={() => setEditing(false)} />
        </form>
      ) : (
        <div className="settings-row">
          <button className="secondary" type="button" onClick={edit}>
            {t("profile.settings.password.change")}
          </button>
          {saved && <p className="done">{t("profile.settings.password.saved")}</p>}
        </div>
      )}
    </Card>
  );
}

function DeleteCard({ name, expired }: CardProps & { name: string }) {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const { setUser } = useSession();
  const [confirming, setConfirming] = useState(false);
  const [typed, setTyped] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<SettingsErrorKey | null>(null);

  function start() {
    setTyped("");
    setError(null);
    setConfirming(true);
  }

  async function submit(e: FormEvent) {
    e.preventDefault();
    setBusy(true);
    setError(null);
    try {
      await deleteAccount(typed);
      navigate("/", { replace: true });
      setUser(null);
    } catch (err) {
      console.error(err);
      if (!expired(err)) setError(deleteErrorKey(err));
      setBusy(false);
    }
  }

  return (
    <Card heading={t("profile.settings.delete.heading")} danger>
      <p className="muted">{t("profile.settings.delete.warning")}</p>
      {confirming ? (
        <form className="settings-form" onSubmit={(e) => void submit(e)}>
          <label>
            {t("profile.settings.delete.confirm", { name })}
            <input value={typed} autoComplete="off" autoFocus onChange={(e) => setTyped(e.target.value)} />
          </label>
          {error && <p className="warning">{t(error)}</p>}
          <div className="buttons">
            <button className="secondary danger" type="submit" disabled={busy || !confirmsName(typed, name)}>
              {t("profile.settings.delete.button")}
            </button>
            <button className="secondary" type="button" disabled={busy} onClick={() => setConfirming(false)}>
              {t("profile.settings.cancel")}
            </button>
          </div>
        </form>
      ) : (
        <div className="settings-row">
          <button className="secondary danger" type="button" onClick={start}>
            {t("profile.settings.delete.button")}
          </button>
        </div>
      )}
    </Card>
  );
}

function FormButtons({ busy, submit, onCancel }: { busy: boolean; submit: string; onCancel: () => void }) {
  const { t } = useTranslation();
  return (
    <div className="buttons">
      <button className="primary" type="submit" disabled={busy}>
        {submit}
      </button>
      <button className="secondary" type="button" disabled={busy} onClick={onCancel}>
        {t("profile.settings.cancel")}
      </button>
    </div>
  );
}
