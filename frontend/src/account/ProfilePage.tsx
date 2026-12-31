// The player's own games, newest first; a game expands to show its answers. Below them, the account settings.

import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { Link, Navigate } from "react-router-dom";

import { Header } from "../Header";
import { LearnMore } from "../LearnMore";
import { shownQuestion } from "../questionText";
import { AccountSettings } from "./AccountSettings";
import { fetchGame, fetchProfile, HttpError, type GameDetails, type GameSummary, type Profile } from "./api";
import { useSession } from "./session";

const LOCALE = "pl-PL";

/** Average number of correct answers per game; null when there are no games. */
export function averageScore(games: Pick<GameSummary, "correct">[]): number | null {
  if (games.length === 0) return null;
  return games.reduce((sum, g) => sum + g.correct, 0) / games.length;
}

export const formatAverage = (average: number) => average.toLocaleString(LOCALE, { maximumFractionDigits: 1 });

export const formatGameDate = (iso: string, timeZone?: string) =>
  new Date(iso).toLocaleString(LOCALE, { dateStyle: "medium", timeStyle: "short", timeZone });

export function ProfilePage() {
  const { t } = useTranslation();
  const { user, setUser } = useSession();
  const [profile, setProfile] = useState<Profile | null>(null);
  const [loadError, setLoadError] = useState(false);

  useEffect(() => {
    if (!user) return;
    const abort = new AbortController();
    fetchProfile(abort.signal)
      .then((p) => {
        setProfile(p);
        setLoadError(false);
      })
      .catch((err) => {
        if (abort.signal.aborted) return;
        if (err instanceof HttpError && err.status === 401) return setUser(null); // the token expired
        console.error(err);
        setLoadError(true);
      });
    return () => abort.abort();
  }, [user, setUser]);

  if (user === null) return <Navigate to="/login" replace />;

  const average = profile && averageScore(profile.games);

  return (
    <main>
      <Header back />
      {profile && (
        <section className="screen profile">
          <h2>{profile.name}</h2>
          <p className="muted">
            {average === null
              ? t("profile.gameCount", { count: profile.games.length })
              : t("profile.summary", {
                  games: t("profile.gameCount", { count: profile.games.length }),
                  average: formatAverage(average),
                })}
          </p>
          <Link className="secondary stats-link" to="/profile/stats">
            {t("stats.link")}
          </Link>
          <ul className="game-list">
            {profile.games.map((g) => (
              <GameRow key={g.id} game={g} />
            ))}
          </ul>
        </section>
      )}
      {loadError && <p className="warning">{t("profile.loadError")}</p>}
      {profile && <AccountSettings onRenamed={(name) => setProfile({ ...profile, name })} />}
    </main>
  );
}

function GameRow({ game }: { game: GameSummary }) {
  const { t } = useTranslation();
  const [open, setOpen] = useState(false);
  const [details, setDetails] = useState<GameDetails | null>(null);
  const [loadError, setLoadError] = useState(false);

  function toggle() {
    setOpen(!open);
    if (open || details) return;
    setLoadError(false);
    fetchGame(game.id)
      .then(setDetails)
      .catch((err) => {
        console.error(err);
        setLoadError(true);
      });
  }

  return (
    <li>
      <button type="button" className={`game-row${open ? " open" : ""}`} aria-expanded={open} onClick={toggle}>
        <span className="date">
          {formatGameDate(game.started_at)}
          {game.finished_at === null && <span className="unfinished muted">{t("profile.unfinished")}</span>}
        </span>
        <span className="game-score">{`${game.correct} / ${game.answered}`}</span>
        <span className="arrow" aria-hidden="true">
          ▸
        </span>
      </button>
      {open && details && (
        <ul className="answer-list">
          {details.answers.map((a, i) => (
            <li key={i}>
              <div className="q">
                <span className={`mark ${a.correct ? "good" : "bad"}`}>{a.correct ? "✓" : "✗"}</span>
                {shownQuestion(a.question)}
              </div>
              <div className="given">{t("profile.heard", { answer: a.transcript || t("game.noAnswer") })}</div>
              {!a.correct && (
                <div className="expected">{a.explanation || t("game.correctAnswer", { answer: a.expected })}</div>
              )}
              {!a.correct && a.article && <LearnMore article={a.article} />}
            </li>
          ))}
        </ul>
      )}
      {open && loadError && <p className="warning">{t("profile.gameLoadError")}</p>}
    </li>
  );
}
