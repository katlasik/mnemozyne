// The ranking of questions by all players' answers (ADR 0047): the easiest and the hardest, optionally from some tags.
// Open to everyone; it shows no player names and no transcripts.

import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";

import { fetchTags, type TagCount } from "../game/api";
import { toggleTag } from "../game/CustomGame";
import { Header } from "../Header";
import { withoutHints } from "../hints";
import { formatPercent } from "../stats/stats";
import { fetchRanking, type RankedQuestion, type Ranking } from "./api";

export function RankingPage() {
  const { t } = useTranslation();
  const [tags, setTags] = useState<TagCount[]>([]);
  const [checked, setChecked] = useState<string[]>([]);
  const [ranking, setRanking] = useState<Ranking | null>(null);
  const [loadError, setLoadError] = useState(false);

  useEffect(() => {
    const abort = new AbortController();
    fetchTags(abort.signal)
      .then(setTags)
      .catch((err) => {
        if (!abort.signal.aborted) console.error(err); // the ranking still works without the filter
      });
    return () => abort.abort();
  }, []);

  useEffect(() => {
    const abort = new AbortController();
    fetchRanking(checked, abort.signal)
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
  }, [checked]);

  return (
    <main>
      <Header back />
      <section className="screen stats">
        <h2>{t("ranking.heading")}</h2>
        {tags.length > 0 && (
          <fieldset className="tag-choice">
            <legend>{t("ranking.tags")}</legend>
            {tags.map(({ tag }) => (
              <label key={tag}>
                <input
                  type="checkbox"
                  checked={checked.includes(tag)}
                  onChange={() => setChecked(toggleTag(checked, tag))}
                />
                {tag}
              </label>
            ))}
          </fieldset>
        )}
        {ranking && (
          <>
            <p className="muted note">{t("ranking.threshold", { min: ranking.min_answers })}</p>
            {ranking.easiest.length === 0 ? (
              <p>{t("ranking.empty")}</p>
            ) : (
              <>
                <QuestionList heading={t("ranking.easiest")} questions={ranking.easiest} />
                {ranking.hardest.length > 0 && (
                  <QuestionList heading={t("ranking.hardest")} questions={ranking.hardest} />
                )}
              </>
            )}
          </>
        )}
        {loadError && <p className="warning">{t("ranking.loadError")}</p>}
      </section>
    </main>
  );
}

function QuestionList({ heading, questions }: { heading: string; questions: RankedQuestion[] }) {
  const { t } = useTranslation();
  return (
    <>
      <h3>{heading}</h3>
      <ol className="answer-list question-stats ranking-list">
        {questions.map((q, i) => (
          <li key={i}>
            <span className="percent">{formatPercent(q)}</span>
            <div>
              <div className="q">{withoutHints(q.question)}</div>
              <div className="expected">{t("game.correctAnswer", { answer: withoutHints(q.expected) })}</div>
              <div className="muted">{t("ranking.counts", { correct: q.correct, answered: q.answered })}</div>
            </div>
          </li>
        ))}
      </ol>
    </>
  );
}
