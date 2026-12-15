// The public ranking: players by share of correct answers, and the hardest and easiest questions and categories
// over all players. Open to everyone; a logged-in player sees their own row highlighted.

import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { useSearchParams } from "react-router-dom";

import { useSession } from "../account/session";
import { Header } from "../Header";
import { fetchRanking, type GlobalQuestion, type Period, type Ranking, type TagStat } from "./api";
import { formatPercent, periodParam } from "./stats";
import { TagTable } from "./StatsPage";

const PERIODS: Period[] = ["week", "all"];

export function RankingPage() {
  const { t } = useTranslation();
  const { user } = useSession();
  const [params, setParams] = useSearchParams();
  const period = periodParam(params.get("period"));
  const [ranking, setRanking] = useState<Ranking | null>(null);
  const [loadError, setLoadError] = useState(false);

  // refetched when the player logs in or out, for their own row
  useEffect(() => {
    if (user === undefined) return;
    const abort = new AbortController();
    fetchRanking(period, abort.signal)
      .then((r) => {
        setRanking(r);
        setLoadError(false);
      })
      .catch((err) => {
        if (abort.signal.aborted) return;
        console.error(err);
        setLoadError(true);
      });
    return () => abort.abort();
  }, [period, user]);

  const tagName = (tag: TagStat) => tag.tag ?? t("stats.tags.untagged");

  return (
    <main>
      <Header back />
      <section className="screen stats">
        <h2>{t("ranking.heading")}</h2>
        <h3>{t("ranking.players.heading")}</h3>
        <div className="period-switch" role="group" aria-label={t("ranking.period.label")}>
          {PERIODS.map((p) => (
            <button
              key={p}
              type="button"
              className="secondary"
              aria-pressed={p === period}
              onClick={() => setParams(p === "all" ? {} : { period: p }, { replace: true })}
            >
              {t(`ranking.period.${p}`)}
            </button>
          ))}
        </div>
        {ranking && ranking.period === period && (
          <>
            <Players ranking={ranking} />
            <h3>{t("ranking.hardest.heading")}</h3>
            <p className="muted note">{t("ranking.hardest.note", { min: ranking.min_question_answers })}</p>
            <Questions questions={ranking.hardest_questions} min={ranking.min_question_answers} />
            <h3>{t("ranking.tags.heading")}</h3>
            <p className="muted note">{t("ranking.tags.note", { min: ranking.min_question_answers })}</p>
            {ranking.tags.length === 0 ? (
              <p>{t("ranking.tags.empty", { min: ranking.min_question_answers })}</p>
            ) : (
              <TagTable tags={ranking.tags} name={tagName} />
            )}
            <h3>{t("ranking.easiest.heading")}</h3>
            <Questions questions={ranking.easiest_questions} min={ranking.min_question_answers} />
          </>
        )}
        {loadError && <p className="warning">{t("ranking.loadError")}</p>}
      </section>
    </main>
  );
}

function Players({ ranking }: { ranking: Ranking }) {
  const { t } = useTranslation();
  const min = ranking.min_answers;
  return (
    <>
      <p className="muted note">{t("ranking.players.note", { min })}</p>
      {ranking.players.length === 0 ? (
        <p>{t("ranking.players.empty", { min })}</p>
      ) : (
        <div className="table-wrap">
          <table className="stats-table">
            <thead>
              <tr>
                <th className="num">{t("ranking.players.rank")}</th>
                <th>{t("ranking.players.name")}</th>
                <th className="num">{t("ranking.players.percent")}</th>
                <th className="num">{t("ranking.players.correct")}</th>
                <th className="num">{t("ranking.players.games")}</th>
              </tr>
            </thead>
            <tbody>
              {ranking.players.map((p) => (
                <tr key={p.name} className={p.me ? "me" : undefined} aria-current={p.me ? "true" : undefined}>
                  <td className="num">{p.rank}</td>
                  <td>{p.name}</td>
                  <td className="num">{formatPercent(p)}</td>
                  <td className="num">{p.correct}</td>
                  <td className="num">{p.games}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      {ranking.me && ranking.me.missing > 0 && (
        <p className="missing">{t("ranking.players.missing", { missing: ranking.me.missing })}</p>
      )}
    </>
  );
}

function Questions({ questions, min }: { questions: GlobalQuestion[]; min: number }) {
  const { t } = useTranslation();
  if (questions.length === 0) return <p>{t("ranking.questions.empty", { min })}</p>;
  return (
    <div className="table-wrap">
      <table className="stats-table">
        <thead>
          <tr>
            <th>{t("ranking.questions.question")}</th>
            <th className="num">{t("ranking.questions.percent")}</th>
            <th className="num">{t("ranking.questions.answered")}</th>
            <th className="num">{t("ranking.questions.players")}</th>
          </tr>
        </thead>
        <tbody>
          {questions.map((q, i) => (
            <tr key={i}>
              <td>
                <div className="q">{q.question}</div>
                <div className="expected">{t("game.correctAnswer", { answer: q.expected })}</div>
              </td>
              <td className="num">{formatPercent(q)}</td>
              <td className="num">{q.answered}</td>
              <td className="num">{q.players}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}
