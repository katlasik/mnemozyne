// The rules, shown over the game screen while they are read aloud before the first question (for RULES_MS when they
// can't be). A click anywhere on it, any key (handled in GamePage) or "Zaczynamy" closes it early.

import { useEffect, useRef } from "react";
import { useTranslation } from "react-i18next";

import { rulesItems } from "./engine";

export function RulesPopup({
  questions,
  saved,
  countdown,
  onClose,
}: {
  questions: number;
  saved: boolean;
  /** ms until the popup closes by itself; null: not known yet (the reading hasn't started). */
  countdown: number | null;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const barRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    // the countdown bar fills until the popup closes; a DOM write like the answer timer
    const bar = barRef.current;
    if (!bar || countdown === null) return;
    bar.style.transition = "none";
    bar.style.width = "0";
    void bar.offsetWidth; // start the transition from 0
    bar.style.transition = `width ${countdown}ms linear`;
    bar.style.width = "100%";
  }, [countdown]);

  return (
    <div className="rules-overlay" onClick={onClose}>
      <div className="rules screen" role="dialog" aria-labelledby="rules-title">
        <h2 id="rules-title">{t("game.rules.title")}</h2>
        <ul>
          {rulesItems(questions, saved).map((item) => (
            <li key={item.key}>{t(item.key, item.values)}</li>
          ))}
        </ul>
        <div className="timer">
          <div ref={barRef} className="timer-bar" />
        </div>
        <button className="primary" type="button" autoFocus onClick={onClose}>
          {t("game.rules.start")}
        </button>
      </div>
    </div>
  );
}
