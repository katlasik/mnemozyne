// "Gra dla wielu graczy" (ADR 0051): the setup, the rules (ADR 0058), the game with the players' tiles and buzzer keys,
// and the end screen.
// The game loop is `MultiplayerGame`; this page only renders its state and passes on the presses.

import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import { useTranslation } from "react-i18next";
import { useNavigate } from "react-router-dom";

import { Header } from "../Header";
import { LearnMore } from "../LearnMore";
import { shownQuestion } from "../questionText";
import { ChanceLeds } from "./ChanceLeds";
import { playerForKey, ranking, type MultiplayerState } from "./multiplayer";
import { MultiplayerGame, multiplayerRulesItems, winnerNames, type PlayedQuestion } from "./multiplayerGame";
import { MultiplayerSetup } from "./MultiplayerSetup";
import { PlayerTiles } from "./PlayerTiles";
import { useWaiting } from "./readiness";
import { RulesPopup } from "./RulesPopup";
import { domView } from "./timerView";
import { VerdictLine } from "./VerdictLine";

/**
 * The player whose buzzer this key press is, or null: held keys repeat, typing in a text field and shortcuts with
 * Ctrl, Meta or Alt are no presses. Matched on `code`, so the layout, Shift, Caps Lock and AltGr letters don't matter
 * (ADR 0053). AltGr still buzzes although Windows reports it as Ctrl+Alt.
 */
export function buzzerPress(state: MultiplayerState, e: KeyboardEvent): number | null {
  const typing = e.target instanceof HTMLElement && (e.target.isContentEditable || e.target.matches("input, textarea"));
  const shortcut = !e.getModifierState("AltGraph") && (e.ctrlKey || e.metaKey || e.altKey);
  if (e.repeat || typing || shortcut) return null;
  return playerForKey(state, e.code);
}

export function MultiplayerPage() {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const timerRef = useRef<HTMLDivElement>(null);
  const [game] = useState(() => new MultiplayerGame(domView(timerRef)));
  const state = useSyncExternalStore(game.subscribe, game.getSnapshot);
  const waiting = useWaiting();
  const cannotStart = state.starting || state.error === "unsupported" || waiting?.length !== 0;

  useEffect(() => {
    game.prepareFixedLines(); // the rules' spoken form is then ready for the game
    return () => game.stop();
  }, [game]);

  const playing = state.screen === "game";
  useEffect(() => {
    if (!playing) return;
    const onKey = (e: KeyboardEvent) => {
      if (game.getSnapshot().rules) {
        e.preventDefault(); // any key closes the rules; it must not also click the focused button or buzz
        game.dismissRules();
        return;
      }
      const current = game.getSnapshot().game;
      const player = current ? buzzerPress(current, e) : null;
      if (player === null) return;
      e.preventDefault();
      game.press(player);
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, [game, playing]);

  return (
    <main>
      <Header back />

      {state.screen === "setup" && (
        <section className="screen start">
          <h2>{t("game.multiplayer.title")}</h2>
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
          <MultiplayerSetup
            disabled={cannotStart}
            onPlay={(names, settings) => void game.start(names, settings)}
            onCancel={() => navigate("/")}
          />
        </section>
      )}

      {playing && state.game && (
        <section className="screen game">
          <div className="game-top">
            <div className="progress">
              {t("game.progress", { current: state.game.question + 1, total: state.game.questions })}
            </div>
            <button className="secondary" onClick={() => navigate("/")}>
              {t("game.multiplayer.leave")}
            </button>
          </div>
          <h2 className="question-text">{shownQuestion(state.questions[state.game.question]?.question ?? "")}</h2>
          <div className="timer">
            <div ref={timerRef} className="timer-bar" />
          </div>
          <div className="status-row">
            <span className="status">
              {state.status ? t(`game.status.${state.status}`) : <TurnPrompt game={state.game} played={state.played} />}
            </span>
          </div>
          <HeardChoice game={state.game} heard={state.heard} />
          <VerdictLine verdict={state.verdict} />
          <PlayerTiles state={state.game} onPress={(player) => game.press(player)} />
        </section>
      )}
      {state.rules && (
        <RulesPopup
          items={multiplayerRulesItems(t)}
          countdown={state.rules.countdown}
          onClose={() => game.dismissRules()}
        />
      )}

      {state.screen === "end" && state.game && (
        <section className="screen end">
          <EndResults game={state.game} played={state.played} />
          {state.error && <p className="warning">{t(`game.errors.${state.error}`)}</p>}
          <div className="game-modes">
            <button className="primary" disabled={state.starting} onClick={() => void game.playAgain()}>
              {t("game.playAgain")}
            </button>
            <button className="secondary" disabled={state.starting} onClick={() => game.backToSetup()}>
              {t("game.multiplayer.changePlayers")}
            </button>
          </div>
        </section>
      )}
    </main>
  );
}

/** What the players wait for now, under the question. */
export function TurnPrompt({ game, played }: { game: MultiplayerState; played: readonly PlayedQuestion[] }) {
  const { t } = useTranslation();
  const turn = game.turn;
  switch (turn.kind) {
    case "reading":
      return t("game.multiplayer.prompt.reading");
    case "buzzersOpen":
      return <strong>{t("game.multiplayer.prompt.buzzersOpen")}</strong>;
    case "answering":
      return t("game.multiplayer.prompt.answering", { name: game.players[turn.player].name });
    case "choosing":
      return <strong>{t("game.multiplayer.prompt.choosing", { name: game.players[turn.chooser].name })}</strong>;
    case "revealing": {
      if (turn.reason !== "nobody") return null;
      const expected = played.at(-1)?.expected;
      if (!expected) return t("game.multiplayer.prompt.nobody");
      return t("game.multiplayer.prompt.nobodyAnswer", { answer: expected });
    }
    case "over":
      return null;
  }
}

/** What the server heard of the chooser's words, while they choose, so the players know what went wrong (ADR 0057). */
export function HeardChoice({ game, heard }: { game: MultiplayerState; heard: string | null }) {
  const { t } = useTranslation();
  if (game.turn.kind !== "choosing" || heard === null) return null;
  const text = heard ? t("game.multiplayer.heard", { transcript: heard }) : t("game.multiplayer.heardNothing");
  return <p className="muted">{text}</p>;
}

/** The winners, the players ranked by points with their chances left, and the questions with the right answers. */
export function EndResults({ game, played }: { game: MultiplayerState; played: readonly PlayedQuestion[] }) {
  const { t } = useTranslation();
  const best = winnerNames(game);
  return (
    <>
      <h2 className="final-score">
        {best.length === 1
          ? t("game.multiplayer.end.winner", { name: best[0] })
          : t("game.multiplayer.end.tie", { names: best.join(", ") })}
      </h2>
      <ol className="player-ranking">
        {ranking(game.players).map((i) => {
          const player = game.players[i];
          return (
            <li key={player.key.code} className={`player-${i + 1}`}>
              <span className="name">{player.name}</span>
              <span className="points">{t("game.multiplayer.points", { points: player.points })}</span>
              <ChanceLeds chances={player.chances} />
            </li>
          );
        })}
      </ol>
      <h3>{t("game.multiplayer.end.questions")}</h3>
      <ul className="wrong-list">
        {played.map((p, i) => (
          <li key={i}>
            <div className="q">{shownQuestion(p.question)}</div>
            <div className="given">
              {p.player === null
                ? t("game.multiplayer.end.nobody")
                : t(p.correct ? "game.multiplayer.end.right" : "game.multiplayer.end.wrong", {
                  name: game.players[p.player].name,
                })}
            </div>
            {p.expected && (
              <div className="expected">
                {(p.correct === false && p.explanation) || t("game.correctAnswer", { answer: p.expected })}
              </div>
            )}
            {p.article && <LearnMore article={p.article} />}
          </li>
        ))}
      </ul>
    </>
  );
}
