// The rules, shown over the game screen for RULES_MS before the first question. A click anywhere on it,
// any key (handled in GamePage) or "Zaczynamy" closes it early.

import { useEffect, useRef } from "react";
import { useTranslation } from "react-i18next";

import { RULES_MS, rulesItems } from "./engine";

export function RulesPopup({ questions, saved, onClose }: { questions: number; saved: boolean; onClose: () => void }) {
  const { t } = useTranslation();
  const barRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    // the countdown bar fills over RULES_MS; a DOM write like the answer timer, so the length lives in one place
    const bar = barRef.current;
    if (!bar) return;
    void bar.offsetWidth; // start the transition from 0
    bar.style.transition = `width ${RULES_MS}ms linear`;
    bar.style.width = "100%";
  }, []);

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
