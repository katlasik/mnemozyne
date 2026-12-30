import { useState } from "react";
import { useTranslation } from "react-i18next";

import { shownQuestion } from "../questionText";
import type { Game, GameState } from "./engine";
import { rms, WHISPER_RATE } from "./mic";

/** Longest note the server accepts (MAX_REPORT_NOTE_CHARS in backend/src/main.rs). */
const MAX_REPORT_NOTE_CHARS = 1000;

/**
 * The bar under the game: a "something went wrong" report about the last answer for a logged-in player, and with
 * `?debug` the debug tools (debug mode, the last recording).
 */
export function GameBar({
  game,
  state,
  debugTools,
  canReport,
}: {
  game: Game;
  state: GameState;
  debugTools: boolean;
  canReport: boolean;
}) {
  const { t } = useTranslation();
  /** null: the report form is closed. */
  const [note, setNote] = useState<string | null>(null);
  const last = state.lastAnswer;
  /** The current question may not have been answered yet. */
  const recorded = !!last && last.audio.length > 0;
  const debug = debugTools && state.debug;

  const openReport = () => {
    game.pause(); // the next question would otherwise replace the answer being reported
    setNote("");
  };

  const send = async () => {
    await game.report(note ?? "");
    setNote(null);
  };

  return (
    <footer className="game-bar">
      <div className="game-bar-buttons">
        {debugTools && (
          <button
            type="button"
            className="secondary"
            aria-pressed={state.debug}
            onClick={() => game.setDebug(!state.debug)}
          >
            {t(state.debug ? "dev.debugOn" : "dev.debugOff")}
          </button>
        )}
        {debug && (
          <button type="button" className="secondary" disabled={!recorded} onClick={() => game.playLastRecording()}>
            {t("dev.playRecording")}
          </button>
        )}
        {canReport && (
          <button type="button" className="secondary" disabled={!last || note !== null} onClick={openReport}>
            {t("report.open")}
          </button>
        )}
        {state.reportStatus && <span className="muted">{t(`report.status.${state.reportStatus}`)}</span>}
      </div>
      {debug && last && recorded && (
        <div className="muted">
          {t("dev.recordingInfo", {
            seconds: (last.audio.length / WHISPER_RATE).toFixed(1),
            rms: rms(last.audio).toFixed(3),
          })}
        </div>
      )}
      {canReport && note !== null && last && (
        <form
          className="report-form"
          onSubmit={(e) => {
            e.preventDefault();
            void send();
          }}
        >
          <div className="muted">{t("report.about", { question: shownQuestion(last.question) })}</div>
          <textarea
            autoFocus
            rows={3}
            maxLength={MAX_REPORT_NOTE_CHARS}
            value={note}
            placeholder={t("report.notePlaceholder")}
            onChange={(e) => setNote(e.target.value)}
          />
          <div className="buttons">
            <button type="submit" className="primary" disabled={!note.trim() || state.reportStatus === "sending"}>
              {t("report.send")}
            </button>
            <button type="button" className="secondary" onClick={() => setNote(null)}>
              {t("report.cancel")}
            </button>
          </div>
        </form>
      )}
    </footer>
  );
}
