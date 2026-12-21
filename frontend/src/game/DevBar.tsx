import { useState } from "react";
import { useTranslation } from "react-i18next";

import type { Game, GameState } from "./engine";
import { rms, WHISPER_RATE } from "./mic";

/** Tools under the game, shown with `?debug`: debug mode, the last recording, and "something went wrong" reports. */
export function DevBar({ game, state }: { game: Game; state: GameState }) {
  const { t } = useTranslation();
  /** null: the report form is closed. */
  const [note, setNote] = useState<string | null>(null);
  const last = state.lastAnswer;
  /** The current question may not have been answered yet. */
  const recorded = !!last && last.audio.length > 0;

  const openReport = () => {
    game.pause(); // the next question would otherwise replace the answer being reported
    setNote("");
  };

  const send = async () => {
    await game.report(note ?? "");
    setNote(null);
  };

  return (
    <footer className="dev-bar">
      <div className="dev-buttons">
        <button
          type="button"
          className="secondary"
          aria-pressed={state.debug}
          onClick={() => game.setDebug(!state.debug)}
        >
          {t(state.debug ? "dev.debugOn" : "dev.debugOff")}
        </button>
        {state.debug && (
          <button type="button" className="secondary" disabled={!recorded} onClick={() => game.playLastRecording()}>
            {t("dev.playRecording")}
          </button>
        )}
        <button type="button" className="secondary" disabled={!last || note !== null} onClick={openReport}>
          {t("dev.report")}
        </button>
        {state.reportStatus && <span className="muted">{t(`dev.reportStatus.${state.reportStatus}`)}</span>}
      </div>
      {state.debug && last && recorded && (
        <div className="muted">
          {t("dev.recordingInfo", {
            seconds: (last.audio.length / WHISPER_RATE).toFixed(1),
            rms: rms(last.audio).toFixed(3),
          })}
        </div>
      )}
      {note !== null && last && (
        <form
          className="report-form"
          onSubmit={(e) => {
            e.preventDefault();
            void send();
          }}
        >
          <div className="muted">{t("dev.reportAbout", { question: last.question })}</div>
          <textarea
            autoFocus
            rows={3}
            value={note}
            placeholder={t("dev.notePlaceholder")}
            onChange={(e) => setNote(e.target.value)}
          />
          <div className="buttons">
            <button type="submit" className="primary" disabled={!note.trim() || state.reportStatus === "sending"}>
              {t("dev.send")}
            </button>
            <button type="button" className="secondary" onClick={() => setNote(null)}>
              {t("dev.cancel")}
            </button>
          </div>
        </form>
      )}
    </footer>
  );
}
