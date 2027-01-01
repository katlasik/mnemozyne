// The logged-in player's own statistics: summary, recent games, categories, hard and mastered questions.

import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { Navigate } from "react-router-dom";

import { HttpError } from "../account/api";
import { useSession } from "../account/session";
import { Header } from "../Header";
import { withoutHints } from "../hints";
import { fetchStats, type PlayerQuestion, type PlayerStats, type RecentGame, type TagStat } from "./api";
import { chartBars, formatDate, formatNumber, formatPercent, splitTags } from "./stats";

export function StatsPage() {
  const { t } = useTranslation();
  const { user, setUser } = useSession();
  const [stats, setStats] = useState<PlayerStats | null>(null);
  const [loadError, setLoadError] = useState(false);

  useEffect(() => {
    if (!user) return;
    const abort = new AbortController();
    fetchStats(abort.signal)
      .then((s) => {
        setStats(s);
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

  return (
    <main>
      <Header back />
      <section className="screen stats">
        <h2>{t("stats.heading")}</h2>
        {stats &&
          (stats.summary.answered === 0 ? (
            <p className="muted">{t("stats.empty")}</p>
          ) : (
            <>
              <SummaryTiles stats={stats} />
              <RecentChart games={stats.recent_games} />
              <Tags tags={stats.tags} min={stats.min_tag_answers} />
              <HardQuestions questions={stats.hard_questions} min={stats.hard_min_wrong} />
              <MasteredQuestions questions={stats.mastered_questions} min={stats.mastered_min_answers} />
            </>
          ))}
        {loadError && <p className="warning">{t("stats.loadError")}</p>}
      </section>
    </main>
  );
}

function SummaryTiles({ stats: { summary: s } }: { stats: PlayerStats }) {
  const { t } = useTranslation();
  const none = t("stats.summary.none");
  return (
    <>
      <h3>{t("stats.summary.heading")}</h3>
      <dl className="stat-tiles">
        <div>
          <dt>{t("stats.summary.games")}</dt>
          <dd className="value">{s.games_finished + s.games_interrupted}</dd>
          <dd className="muted">
            {t("stats.summary.gamesDetail", { finished: s.games_finished, interrupted: s.games_interrupted })}
          </dd>
        </div>
        <div>
          <dt>{t("stats.summary.answers")}</dt>
          <dd className="value">{s.answered}</dd>
          <dd className="muted">{t("stats.summary.answersDetail", { correct: s.correct })}</dd>
        </div>
        <div>
          <dt>{t("stats.summary.correct")}</dt>
          <dd className="value">{formatPercent(s)}</dd>
        </div>
        <div>
          <dt>{t("stats.summary.average")}</dt>
          <dd className="value">{s.average_score === null ? none : formatNumber(s.average_score)}</dd>
          <dd className="muted">{t("stats.summary.averageDetail")}</dd>
        </div>
        <div>
          <dt>{t("stats.summary.best")}</dt>
          <dd className="value">
            {s.best_game ? t("stats.counts", { correct: s.best_game.correct, answered: s.best_game.answered }) : none}
          </dd>
          {s.best_game && <dd className="muted">{formatDate(s.best_game.started_at)}</dd>}
        </div>
      </dl>
    </>
  );
}

/** One bar per game on a fixed 0–100% scale; the table under it is the text alternative for screen readers. */
function RecentChart({ games }: { games: RecentGame[] }) {
  const { t } = useTranslation();
  if (games.length === 0) return null;
  const label = (g: RecentGame) =>
    t("stats.recent.bar", {
      date: formatDate(g.started_at),
      percent: formatPercent(g),
      correct: g.correct,
      answered: g.answered,
    });
  return (
    <figure className="trend">
      <h3>{t("stats.recent.heading")}</h3>
      <div className="trend-chart">
        <div className="trend-axis" aria-hidden="true">
          <span>100%</span>
          <span>50%</span>
          <span>0%</span>
        </div>
        <svg className="trend-plot" aria-hidden="true">
          <line className="grid" x1="0" x2="100%" y1="1" y2="1" />
          <line className="grid" x1="0" x2="100%" y1="50%" y2="50%" />
          {chartBars(games).map((b, i) => (
            <g key={i}>
              {/* the whole column is the hover target, so thin or empty bars are easy to point at */}
              <rect className="hit" x={`${b.slotX}%`} width={`${b.slotWidth}%`} y="0" height="100%">
                <title>{label(games[i])}</title>
              </rect>
              {/* taller than the plot so the rounded bottom corners are cut off at the baseline */}
              <rect className="bar" x={`${b.x}%`} width={`${b.width}%`} y={`${b.y}%`} height="100%" rx="4" />
            </g>
          ))}
          <line className="baseline" x1="0" x2="100%" y1="100%" y2="100%" />
        </svg>
      </div>
      <figcaption className="muted">{t("stats.recent.caption")}</figcaption>
      <table className="sr-only">
        <thead>
          <tr>
            <th>{t("stats.recent.date")}</th>
            <th>{t("stats.recent.result")}</th>
          </tr>
        </thead>
        <tbody>
          {games.map((g, i) => (
            <tr key={i}>
              <td>{formatDate(g.started_at)}</td>
              <td>{`${formatPercent(g)} (${t("stats.counts", { correct: g.correct, answered: g.answered })})`}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </figure>
  );
}

function Tags({ tags, min }: { tags: TagStat[]; min: number }) {
  const { t } = useTranslation();
  const { best, worst } = splitTags(tags, min);
  const name = (tag: TagStat) => tag.tag ?? t("stats.tags.untagged");
  const list = (items: TagStat[]) => (
    <ul className="tag-ranking">
      {items.map((tag) => (
        <li key={tag.tag ?? ""}>
          <span className="name">{name(tag)}</span>
          <span className="percent">{formatPercent(tag)}</span>
          <span className="muted">{t("stats.counts", { correct: tag.correct, answered: tag.answered })}</span>
        </li>
      ))}
    </ul>
  );
  return (
    <>
      <h3>{t("stats.tags.heading")}</h3>
      <p className="muted note">{t("stats.tags.threshold", { min })}</p>
      {best.length > 0 && (
        <div className="tag-columns">
          <div>
            <h4>{t("stats.tags.best")}</h4>
            {list(best)}
          </div>
          {worst.length > 0 && (
            <div>
              <h4>{t("stats.tags.worst")}</h4>
              {list(worst)}
            </div>
          )}
        </div>
      )}
      <details className="all-tags">
        <summary>{t("stats.tags.all")}</summary>
        <TagTable tags={tags} name={name} />
      </details>
    </>
  );
}

export function TagTable({ tags, name }: { tags: TagStat[]; name: (tag: TagStat) => string }) {
  const { t } = useTranslation();
  return (
    <div className="table-wrap">
      <table className="stats-table">
        <thead>
          <tr>
            <th>{t("stats.tags.tag")}</th>
            <th className="num">{t("stats.tags.answered")}</th>
            <th className="num">{t("stats.tags.correct")}</th>
            <th className="num">{t("stats.tags.percent")}</th>
          </tr>
        </thead>
        <tbody>
          {tags.map((tag) => (
            <tr key={tag.tag ?? ""}>
              <td>{name(tag)}</td>
              <td className="num">{tag.answered}</td>
              <td className="num">{tag.correct}</td>
              <td className="num">{formatPercent(tag)}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

function HardQuestions({ questions, min }: { questions: PlayerQuestion[]; min: number }) {
  const { t } = useTranslation();
  return (
    <>
      <h3>{t("stats.hard.heading")}</h3>
      <p className="muted note">{t("stats.hard.note", { min })}</p>
      {questions.length === 0 ? (
        <p>{t("stats.hard.empty")}</p>
      ) : (
        <ul className="answer-list question-stats">
          {questions.map((q, i) => (
            <li key={i}>
              <div className="q">{withoutHints(q.question)}</div>
              <div className="wrong-count">{t("stats.hard.wrong", { wrong: q.wrong, answered: q.answered })}</div>
              <div className="expected">{t("game.correctAnswer", { answer: withoutHints(q.expected) })}</div>
              <div className="given">
                <span className={`mark ${q.last_correct ? "good" : "bad"}`}>{q.last_correct ? "✓" : "✗"}</span>
                {t("stats.hard.lastHeard", { answer: q.last_transcript || t("game.noAnswer") })}
              </div>
            </li>
          ))}
        </ul>
      )}
    </>
  );
}

function MasteredQuestions({ questions, min }: { questions: PlayerQuestion[]; min: number }) {
  const { t } = useTranslation();
  return (
    <>
      <h3>{t("stats.mastered.heading")}</h3>
      <p className="muted note">{t("stats.mastered.note", { min })}</p>
      {questions.length === 0 ? (
        <p>{t("stats.mastered.empty")}</p>
      ) : (
        <ul className="answer-list question-stats">
          {questions.map((q, i) => (
            <li key={i}>
              <div className="q">
                <span className="mark good">✓</span>
                {withoutHints(q.question)}
              </div>
              <div className="muted">{t("stats.mastered.times", { answered: q.answered })}</div>
            </li>
          ))}
        </ul>
      )}
    </>
  );
}
