// The players of the multiplayer game (ADR 0051): one tile each with their colour, number, name, buzzer key, points
// and chances. Tapping a tile works as the player's buzzer; the next player is chosen by voice (ADR 0054).

import { useTranslation } from "react-i18next";

import { tileView, type MultiplayerState } from "./multiplayer";

export function PlayerTiles({ state, onPress }: { state: MultiplayerState; onPress: (player: number) => void }) {
  const { t } = useTranslation();
  return (
    <ul className="player-tiles">
      {state.players.map((player, i) => {
        const view = tileView(state, i);
        const look = [
          `player-tile player-${i + 1}`,
          view.lit && "lit",
          view.out && "out",
          view.pressable && "buzzer",
          view.pressed && "pressed",
        ]
          .filter(Boolean)
          .join(" ");
        return (
          <li key={player.key.code}>
            <button type="button" className={look} disabled={!view.pressable} onClick={() => onPress(i)}>
              <span className="number">{i + 1}</span>
              <span className="name">{player.name}</span>
              <span className="key">
                <kbd className="keycap">{player.key.label}</kbd>
                {view.pressable && <span className="press">{t("game.multiplayer.press")}</span>}
              </span>
              <span className="points">{t("game.multiplayer.points", { points: player.points })}</span>
              <span className="chances">{t("game.multiplayer.chances", { count: player.chances })}</span>
            </button>
          </li>
        );
      })}
    </ul>
  );
}
