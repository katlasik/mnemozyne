import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import { Trans, useTranslation } from "react-i18next";

import { Header } from "../Header";
import { DevBar } from "./DevBar";
import { ANSWER_MS, Game, ROUND_SIZE, type GameState, type GameView } from "./engine";

export function GamePage() {
  const { t } = useTranslation();
  const levelRef = useRef<HTMLSpanElement>(null);
  const timerRef = useRef<HTMLDivElement>(null);
  const [game] = useState(() => new Game(domView(levelRef, timerRef)));
  const state = useSyncExternalStore(game.subscribe, game.getSnapshot);

  useEffect(() => game.warmUp(), [game]);
  useEffect(() => () => game.stop(), [game]);

  useEffect(() => {
    if (!state.playing) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.code !== "Space") return;
      if (e.target instanceof HTMLTextAreaElement || e.target instanceof HTMLInputElement) return; // typing
      e.preventDefault(); // don't scroll or re-click a focused button
      game.togglePause();
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, [game, state.playing]);

  const showScore = state.screen !== "start";

  return (
    <main>
      <Header>
        <label className="volume" title={t("game.volume")}>
          <span aria-hidden="true">🔊</span>
          <input
            type="range"
            min={0}
            max={1}
            step={0.05}
            value={state.volume}
            aria-label={t("game.volume")}
            onChange={(e) => game.setVolume(Number(e.target.value))}
          />
        </label>
        {showScore && <div className="score">{`${state.score} / ${state.questions.length}`}</div>}
      </Header>

      {state.screen === "start" && (
        <section className="screen">
          <p className="lead">
            <Trans
              i18nKey="game.intro"
              values={{
                questions: t("game.questionCount", { count: ROUND_SIZE }),
                seconds: t("game.seconds", { count: ANSWER_MS / 1000 }),
              }}
              components={{ strong: <strong /> }}
            />
          </p>
          {state.error && <p className="warning">{t(`game.errors.${state.error}`)}</p>}
          {state.preparing && <p className="muted">{t("game.preparing")}</p>}
          <button
            className="primary"
            disabled={state.starting || state.error === "unsupported"}
            onClick={() => void game.start()}
          >
            {t("game.start")}
          </button>
        </section>
      )}

      {state.screen === "game" && (
        <section className={`screen game${state.paused && !state.debug ? " hidden-while-paused" : ""}`}>
          <div className="game-top">
            <div className="progress">
              {t("game.progress", { current: state.index + 1, total: state.questions.length })}
            </div>
            <button className="secondary" title={t("game.pauseShortcut")} onClick={() => game.togglePause()}>
              {state.paused ? t("game.resume") : t("game.pause")}
            </button>
          </div>
          <h2 className="question-text">{state.questions[state.index]?.question}</h2>
          <div className="timer">
            <div ref={timerRef} className="timer-bar" />
          </div>
          <div className="status-row">
            <span ref={levelRef} className={`level${state.listening ? " on" : ""}`} />
            <span className="status">{state.status && t(`game.status.${state.status}`)}</span>
          </div>
          {state.debug && (
            <div className="transcript">
              {state.transcript !== undefined && (state.transcript || t("game.nothingHeard"))}
            </div>
          )}
          <VerdictLine verdict={state.verdict} />
        </section>
      )}

      {state.screen === "end" && (
        <section className="screen">
          <h2 className="final-score">{t("game.finalScore", { score: state.score, total: state.questions.length })}</h2>
          {state.wrong.length > 0 && (
            <div>
              <h3>{t("game.wrongAnswers")}</h3>
              <ul className="wrong-list">
                {state.wrong.map((w, i) => (
                  <li key={i}>
                    <div className="q">{w.question}</div>
                    {state.debug && (
                      <div className="given">{t("game.yourAnswer", { answer: w.given || t("game.noAnswer") })}</div>
                    )}
                    <div className="expected">{w.explanation || t("game.correctAnswer", { answer: w.expected })}</div>
                  </li>
                ))}
              </ul>
            </div>
          )}
          {state.error && <p className="warning">{t(`game.errors.${state.error}`)}</p>}
          {state.preparing && <p className="muted">{t("game.preparing")}</p>}
          <button className="primary" disabled={state.starting} onClick={() => void game.playAgain()}>
            {t("game.playAgain")}
          </button>
        </section>
      )}

      {import.meta.env.DEV && <DevBar game={game} state={state} />}
    </main>
  );
}

function VerdictLine({ verdict }: { verdict: GameState["verdict"] }) {
  const { t } = useTranslation();
  if (!verdict) return <div className="verdict" />;
  switch (verdict.kind) {
    case "good":
      return <div className="verdict good">{t("game.verdict.good")}</div>;
    case "bad":
      return (
        <div className="verdict bad">{verdict.explanation || t("game.verdict.bad", { expected: verdict.expected })}</div>
      );
    case "error":
      return <div className="verdict bad">{t("game.verdict.error")}</div>;
  }
}

/** Drives the mic level dot and the timer bar directly on the DOM (they change every frame). */
function domView(
  levelRef: React.RefObject<HTMLSpanElement | null>,
  timerRef: React.RefObject<HTMLDivElement | null>,
): GameView {
  return {
    level(level) {
      if (levelRef.current) levelRef.current.style.transform = `scale(${1 + Math.min(level * 12, 1.5)})`;
    },
    timerStart(ms) {
      const bar = timerRef.current;
      if (!bar) return;
      bar.style.transition = "none";
      bar.style.width = "0%";
      void bar.offsetWidth; // restart the transition
      bar.style.transition = `width ${ms}ms linear`;
      bar.style.width = "100%";
    },
    timerStop() {
      const bar = timerRef.current;
      if (!bar) return;
      bar.style.width = getComputedStyle(bar).width;
      bar.style.transition = "none";
    },
    timerReset() {
      const bar = timerRef.current;
      if (!bar) return;
      bar.style.transition = "none";
      bar.style.width = "0%";
    },
  };
}
