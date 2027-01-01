// The player's own games, newest first and one page at a time; a game expands to show its answers, optionally only
// the wrong ones. Below them, the account settings.

import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { Link, Navigate } from "react-router-dom";

import { Header } from "../Header";
import { LearnMore } from "../LearnMore";
import { withoutHints } from "../hints";
import { Pager } from "../questions/Pager";
import { AccountSettings } from "./AccountSettings";
import {
  fetchGame,
  fetchProfile,
  HttpError,
  type GameAnswer,
  type GameDetails,
  type GameSummary,
  type Profile,
} from "./api";
import { useSession } from "./session";

const LOCALE = "pl-PL";

/** Average number of correct answers per game; null when there are no games. */
export function averageScore(correctTotal: number, gameCount: number): number | null {
  return gameCount === 0 ? null : correctTotal / gameCount;
}

/** The last page of `count` items shown `perPage` at a time; 1 when there are none. */
export const lastPageOf = (count: number, perPage: number) => Math.max(1, Math.ceil(count / perPage));

/** The answers to show: all of them, or only the wrong ones. */
export const shownAnswers = (answers: GameAnswer[], onlyWrong: boolean) =>
  onlyWrong ? answers.filter((a) => !a.correct) : answers;

export const formatAverage = (average: number) => average.toLocaleString(LOCALE, { maximumFractionDigits: 1 });

export const formatGameDate = (iso: string, timeZone?: string) =>
  new Date(iso).toLocaleString(LOCALE, { dateStyle: "medium", timeStyle: "short", timeZone });

export function ProfilePage() {
  const { t } = useTranslation();
  const { user, setUser } = useSession();
  const [profile, setProfile] = useState<Profile | null>(null);
  const [page, setPage] = useState(1);
  const [loadError, setLoadError] = useState(false);

  useEffect(() => {
    if (!user) return;
    const abort = new AbortController();
    fetchProfile(page, abort.signal)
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
  }, [user, setUser, page]);

  if (user === null) return <Navigate to="/login" replace />;

  const average = profile && averageScore(profile.correct_total, profile.game_count);

  return (
    <main>
      <Header back />
      {profile && (
        <section className="screen profile">
          <h2>{profile.name}</h2>
          <p className="muted">
            {average === null
              ? t("profile.gameCount", { count: profile.game_count })
              : t("profile.summary", {
                  games: t("profile.gameCount", { count: profile.game_count }),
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
          <Pager page={page} lastPage={lastPageOf(profile.game_count, profile.per_page)} onChange={setPage} />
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
  const [onlyWrong, setOnlyWrong] = useState(false);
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
      {/* the filter changes something only when the game has both right and wrong answers */}
      {open && details && game.correct > 0 && game.correct < game.answered && (
        <label className="only-wrong">
          <input type="checkbox" checked={onlyWrong} onChange={(e) => setOnlyWrong(e.target.checked)} />
          {t("profile.onlyWrong")}
        </label>
      )}
      {open && details && (
        <ul className="answer-list">
          {shownAnswers(details.answers, onlyWrong).map((a, i) => (
            <li key={i}>
              <div className="q">
                <span
                  className={`mark ${a.correct ? "good" : "bad"}`}
                  role="img"
                  aria-label={t(a.correct ? "profile.right" : "profile.wrong")}
                >
                  {a.correct ? "✓" : "✗"}
                </span>
                {withoutHints(a.question)}
              </div>
              <div className="given">{t("profile.heard", { answer: a.transcript || t("game.noAnswer") })}</div>
              {!a.correct && (
                <div className="expected">{withoutHints(a.explanation || t("game.correctAnswer", { answer: a.expected }))}</div>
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
