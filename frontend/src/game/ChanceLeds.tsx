// A player's chances as a row of LEDs (#164): one per starting chance, lit for each chance left and off for each one
// lost. Screen readers get the number of chances left instead of the dots.

import { useTranslation } from "react-i18next";

import { START_CHANCES } from "./multiplayer";

export function ChanceLeds({ chances }: { chances: number }) {
  const { t } = useTranslation();
  return (
    <span className="chances" role="img" aria-label={t("game.multiplayer.chances", { count: chances })}>
      {Array.from({ length: START_CHANCES }, (_, i) => (
        <span key={i} className={i < chances ? "led on" : "led"} />
      ))}
    </span>
  );
}
