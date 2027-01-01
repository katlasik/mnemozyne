import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import { useTranslation } from "react-i18next";
import { Link, useLocation, useNavigate, useSearchParams } from "react-router-dom";

import { useSession } from "../account/session";
import { Header } from "../Header";
import { LearnMore } from "../LearnMore";
import { shownQuestion } from "../questionText";
import { GameBar } from "./GameBar";
import { AnswerReview, ProgressDots } from "./ProgressDots";
import { useWaiting } from "./readiness";
import { RulesPopup } from "./RulesPopup";
import { Game, QUICK_ROUND, rulesItems } from "./engine";
import { ModeChoice, SoloChoice } from "./StartChoice";
import { domView } from "./timerView";
import { VerdictLine } from "./VerdictLine";

/** The query parameter that shows the debug tools (`/?debug`). */
const DEBUG_PARAM = "debug";
/** The query parameter of the start screen's mode, and its value for the single-player choice (`/?mode=solo`). */
const MODE_PARAM = "mode";
const SOLO_MODE = "solo";

/** `params` with the single-player choice switched on or off, the other parameters (`?debug`) kept. */
function withSolo(params: URLSearchParams, solo: boolean): URLSearchParams {
  const next = new URLSearchParams(params);
  if (solo) next.set(MODE_PARAM, SOLO_MODE);
  else next.delete(MODE_PARAM);
  return next;
}

export function GamePage() {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const timerRef = useRef<HTMLDivElement>(null);
  const [game] = useState(() => new Game(domView(timerRef)));
  const state = useSyncExternalStore(game.subscribe, game.getSnapshot);
  const { user } = useSession();
  const loggedIn = !!user;
  const location = useLocation();
  const [params, setParams] = useSearchParams();
  /** The debug tools under the game, shown only with `?debug` in the address. */
  const debugTools = params.has(DEBUG_PARAM);
  /** The single-player choice (`/?mode=solo`) instead of the mode choice; in the address, so the back button returns. */
  const solo = params.get(MODE_PARAM) === SOLO_MODE;
  /** The player moved between the mode choice and the single-player choice, so the new screen takes the focus. */
  const [switched, setSwitched] = useState(false);

  useEffect(() => () => game.stop(), [game]);
  // the round is picked and the fixed lines are prepared when the page opens, so their speech is ready for the game
  useEffect(() => {
    game.pickAhead(QUICK_ROUND);
    game.prepareFixedLines();
  }, [game]);

  useEffect(() => {
    if (!state.playing) return;
    const onKey = (e: KeyboardEvent) => {
      if (game.getSnapshot().rules) {
        e.preventDefault(); // any key closes the rules; it must not also click the focused button
        game.dismissRules();
        return;
      }
      if (e.code !== "Space") return;
      if (e.target instanceof HTMLTextAreaElement || e.target instanceof HTMLInputElement) return; // typing
      e.preventDefault(); // don't scroll or re-click a focused button
      game.togglePause();
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, [game, state.playing]);

  const showScore = state.screen !== "start";
  const waiting = useWaiting();
  const cannotStart = state.starting || state.error === "unsupported" || waiting?.length !== 0;
  const reviewed = state.reviewing === null ? undefined : state.answers[state.reviewing];

  const openSolo = () => {
    setSwitched(true);
    setParams((prev) => withSolo(prev, true), { state: { fromModes: true } });
  };
  const closeSolo = () => {
    setSwitched(true);
    // back through the history when the mode choice is the page before, so the browser's back button doesn't return here
    if ((location.state as { fromModes?: boolean } | null)?.fromModes) {
      navigate(-1);
      return;
    }
    setParams((prev) => withSolo(prev, false), { replace: true });
  };
  const status = (
    <>
      {state.error && <p className="warning">{t(`game.errors.${state.error}`)}</p>}
      {waiting?.map((service) => (
        <p key={service} className="muted">
          {t(`game.waiting.${service}`)}
        </p>
      ))}
      {state.preparing !== null && (
        <label className="preparing muted">
          {t("game.preparing")}
          <progress max={100} value={state.preparing} />
        </label>
      )}
    </>
  );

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
        <section className="screen start">
          {solo ? (
            <SoloChoice
              name={user?.name}
              disabled={cannotStart}
              focusFirst={switched}
              loggedIn={loggedIn}
              onPlay={(settings) => void game.start(loggedIn, settings)}
              onBack={closeSolo}
            >
              {status}
            </SoloChoice>
          ) : (
            <ModeChoice
              name={user?.name}
              disabled={cannotStart}
              focusFirst={switched}
              onSolo={openSolo}
              onMultiplayer={() => navigate("/multiplayer")}
              onQuestions={() => navigate("/questions")}
            >
              {status}
            </ModeChoice>
          )}
        </section>
      )}

      {state.screen === "game" && (
        <section className="screen game">
          <div className="game-top">
            <div className="progress">
              {t("game.progress", { current: state.index + 1, total: state.questions.length })}
            </div>
            <button className="secondary" title={t("game.pauseShortcut")} onClick={() => game.togglePause()}>
              {state.paused ? t("game.resume") : t("game.pause")}
            </button>
          </div>
          <ProgressDots
            total={state.questions.length}
            answers={state.answers}
            current={state.index}
            reviewing={state.reviewing}
            onReview={(i) => game.review(i)}
          />
          {reviewed && state.reviewing !== null && (
            <AnswerReview
              index={state.reviewing}
              answer={reviewed}
              onReread={() => void game.rereadReview()}
              onResume={() => game.closeReview()}
            />
          )}
          {/* kept mounted during a review: the timer bar is driven through its ref */}
          <div hidden={!!reviewed}>
            <h2 className="question-text">{shownQuestion(state.questions[state.index]?.question ?? "")}</h2>
            <div className="timer">
              <div ref={timerRef} className="timer-bar" />
            </div>
            <div className="status-row">
              <span className="status">{state.status && t(`game.status.${state.status}`)}</span>
            </div>
            {state.debug && (
              <div className="transcript">
                {state.transcript !== undefined && (state.transcript || t("game.nothingHeard"))}
              </div>
            )}
            <VerdictLine verdict={state.verdict} />
          </div>
        </section>
      )}
      {state.rules && (
        <RulesPopup
          items={rulesItems(state.questions.length, state.rules.saved).map((item) => t(item.key, item.values))}
          countdown={state.rules.countdown}
          onClose={() => game.dismissRules()}
        />
      )}

      {state.screen === "end" && (
        <section className="screen end">
          <h2 className="final-score">{t("game.finalScore", { score: state.score, total: state.questions.length })}</h2>
          {state.wrong.length > 0 && (
            <div>
              <h3>{t("game.wrongAnswers")}</h3>
              <ul className="wrong-list">
                {state.wrong.map((w, i) => (
                  <li key={i}>
                    <div className="q">{shownQuestion(w.question)}</div>
                    {state.debug && (
                      <div className="given">{t("game.yourAnswer", { answer: w.given || t("game.noAnswer") })}</div>
                    )}
                    <div className="expected">{w.explanation || t("game.correctAnswer", { answer: w.expected })}</div>
                    {w.article && <LearnMore article={w.article} />}
                  </li>
                ))}
              </ul>
            </div>
          )}
          {state.error && <p className="warning">{t(`game.errors.${state.error}`)}</p>}
          <div className="game-modes">
            <button className="primary" disabled={state.starting} onClick={() => void game.playAgain(loggedIn)}>
              {t("game.playAgain")}
            </button>
            <button className="secondary" disabled={state.starting} onClick={() => game.backToStart()}>
              {t("game.newGame")}
            </button>
            {loggedIn && (
              <Link className="secondary" to="/profile">
                {t("game.history")}
              </Link>
            )}
          </div>
        </section>
      )}

      {/* only logged-in players can report, and before a game there is no answer to report */}
      {(debugTools || (loggedIn && state.screen !== "start")) && (
        <GameBar game={game} state={state} debugTools={debugTools} canReport={loggedIn} />
      )}
    </main>
  );
}
