// "Własna gra": the player picks the number of questions and, optionally, tags and (when logged in) a practice round
// from their mistakes (ADR 0048).

import { useEffect, useState, type FormEvent, type ReactNode } from "react";
import { useTranslation } from "react-i18next";

import { fetchMistakes, fetchTags, type GameSettings, type TagCount } from "./api";

/** The server's limits on the number of questions in a game. */
export const MIN_QUESTIONS = 1;
export const MAX_QUESTIONS = 100;
const DEFAULT_QUESTIONS = 10;

/** Adds `tag` to the checked tags, or removes it if it is already checked. */
export function toggleTag(checked: string[], tag: string): string[] {
  return checked.includes(tag) ? checked.filter((t) => t !== tag) : [...checked, tag];
}

/**
 * How many questions the checked tags hold. Counts are per tag and a question with two checked tags is
 * counted under both, so with several tags the sum is only an upper bound (`exact: false`). null when none
 * is checked, which means all questions.
 */
export function availableQuestions(tags: TagCount[], checked: string[]): { count: number; exact: boolean } | null {
  const inUse = tags.filter((t) => checked.includes(t.tag));
  if (inUse.length === 0) return null;
  return { count: inUse.reduce((sum, t) => sum + t.count, 0), exact: inUse.length === 1 };
}

/**
 * How the "questions I got wrong" option shows: not at all for a guest or while the pool size is unknown, disabled
 * when the pool (`pool` questions) is empty.
 */
export function mistakesOption(loggedIn: boolean, pool: number | null): "hidden" | "empty" | "available" {
  if (!loggedIn || pool === null) return "hidden";
  return pool > 0 ? "available" : "empty";
}

export function CustomGame({
  loggedIn,
  disabled,
  onPlay,
  onCancel,
  children,
}: {
  loggedIn: boolean;
  disabled: boolean;
  /** Called from the submit event, so the game can still unlock audio playback. */
  onPlay: (settings: GameSettings) => void;
  onCancel: () => void;
  /** More settings, shown above the number of questions (the players' names in the multiplayer game). */
  children?: ReactNode;
}) {
  const { t } = useTranslation();
  const [count, setCount] = useState(String(DEFAULT_QUESTIONS));
  const [tags, setTags] = useState<TagCount[]>([]);
  const [checked, setChecked] = useState<string[]>([]);
  const [loadError, setLoadError] = useState(false);
  /** How many questions with the checked tags the player last answered wrong; null until first known. */
  const [pool, setPool] = useState<number | null>(null);
  const [mistakes, setMistakes] = useState(false);

  useEffect(() => {
    const abort = new AbortController();
    fetchTags(abort.signal)
      .then(setTags)
      .catch((err) => {
        if (abort.signal.aborted) return;
        console.error(err);
        setLoadError(true); // the game can still be played with all questions
      });
    return () => abort.abort();
  }, []);

  useEffect(() => {
    if (!loggedIn) return;
    const abort = new AbortController();
    fetchMistakes(checked, abort.signal)
      .then(setPool)
      .catch((err) => {
        if (abort.signal.aborted) return;
        console.error(err); // without the pool size the option stays hidden
      });
    return () => abort.abort();
  }, [loggedIn, checked]);

  const available = availableQuestions(tags, checked);
  const practice = mistakesOption(loggedIn, pool);

  function submit(e: FormEvent) {
    e.preventDefault(); // the browser has already checked the number against min/max/step
    onPlay({ count: Number(count), tags: checked, mistakes: mistakes && practice === "available" });
  }

  return (
    <form className="custom-game" onSubmit={submit}>
      {children}
      <label className="question-count">
        {t("game.custom.count")}
        <input
          type="number"
          min={MIN_QUESTIONS}
          max={MAX_QUESTIONS}
          step={1}
          required
          value={count}
          onChange={(e) => setCount(e.target.value)}
        />
      </label>
      {tags.length > 0 && (
        <fieldset className="tag-choice">
          <legend>{t("game.custom.tags")}</legend>
          {tags.map(({ tag, count: questions }) => (
            <label key={tag}>
              <input
                type="checkbox"
                checked={checked.includes(tag)}
                onChange={() => setChecked(toggleTag(checked, tag))}
              />
              {tag} <span className="muted">{t("game.custom.tagCount", { questions })}</span>
            </label>
          ))}
        </fieldset>
      )}
      {available && (
        <p className="muted">
          {t(available.exact ? "game.custom.available" : "game.custom.availableAtMost", { available: available.count })}
        </p>
      )}
      {practice !== "hidden" && (
        <label className="mistakes-choice">
          <input
            type="checkbox"
            checked={mistakes && practice === "available"}
            disabled={practice === "empty"}
            onChange={(e) => setMistakes(e.target.checked)}
          />
          {t("game.custom.mistakes")} <span className="muted">{t("game.custom.tagCount", { questions: pool })}</span>
          {practice === "empty" && <span className="muted hint">{t("game.custom.noMistakes")}</span>}
        </label>
      )}
      {loadError && <p className="warning">{t("game.errors.loadTags")}</p>}
      <div className="buttons">
        <button className="primary" type="submit" disabled={disabled}>
          {t("game.custom.play")}
        </button>
        <button className="secondary" type="button" onClick={onCancel}>
          {t("game.custom.cancel")}
        </button>
      </div>
    </form>
  );
}
