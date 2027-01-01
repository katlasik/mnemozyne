// "Gra dla wielu graczy": the players' names, each with their number and buzzer key, above the usual settings (ADR 0051).

import { useState } from "react";
import { useTranslation } from "react-i18next";

import type { GameSettings } from "./api";
import { CustomGame } from "./CustomGame";
import { BUZZER_KEYS, MAX_NAME_LENGTH, MAX_PLAYERS, MIN_PLAYERS, namesError } from "./multiplayer";

export function MultiplayerSetup({
  disabled,
  onPlay,
  onCancel,
}: {
  disabled: boolean;
  /** Called from the submit event, so the game can still unlock audio playback. */
  onPlay: (names: string[], settings: GameSettings) => void;
  onCancel: () => void;
}) {
  const { t } = useTranslation();
  const [names, setNames] = useState<string[]>(() => Array(MIN_PLAYERS).fill(""));
  const error = namesError(names);

  return (
    // the mode isn't saved to any account, so it has no practice round from a player's mistakes
    <CustomGame
      loggedIn={false}
      disabled={disabled || error !== null}
      onPlay={(settings) => onPlay(names, settings)}
      onCancel={onCancel}
    >
      <fieldset className="player-names">
        <legend>{t("game.multiplayer.players")}</legend>
        {names.map((name, i) => (
          <div key={i} className={`player-name player-${i + 1}`}>
            <span className="number" aria-hidden="true">
              {i + 1}
            </span>
            <kbd className="keycap" title={t("game.multiplayer.key")}>{BUZZER_KEYS[i].label}</kbd>
            <input
              value={name}
              maxLength={MAX_NAME_LENGTH}
              aria-label={t("game.multiplayer.name", { number: i + 1 })}
              onChange={(e) => setNames(names.map((n, j) => (j === i ? e.target.value : n)))}
            />
            <button
              type="button"
              className="secondary"
              disabled={names.length <= MIN_PLAYERS}
              aria-label={t("game.multiplayer.remove", { number: i + 1 })}
              onClick={() => setNames(names.filter((_, j) => j !== i))}
            >
              ✕
            </button>
          </div>
        ))}
        {names.length < MAX_PLAYERS && (
          <button type="button" className="secondary" onClick={() => setNames([...names, ""])}>
            {t("game.multiplayer.add")}
          </button>
        )}
        {error && (
          <p className="muted">
            {t(`game.multiplayer.errors.${error}`, { min: MIN_PLAYERS, max: MAX_PLAYERS, length: MAX_NAME_LENGTH })}
          </p>
        )}
      </fieldset>
    </CustomGame>
  );
}
