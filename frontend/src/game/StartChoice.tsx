import { useEffect, useRef, useState, type ReactNode } from "react";
import { Trans, useTranslation } from "react-i18next";

import { CustomGame } from "./CustomGame";
import type { GameSettings } from "./api";
import { QUICK_GAME_SIZES } from "./engine";

interface Props {
  /** The logged-in player's name, for the greeting; guests get none. */
  name?: string;
  /** The game can't start yet (services waiting, a game starting, no microphone). */
  disabled: boolean;
  /** Focus the first button when shown, after the player switched between the two screens. */
  focusFirst: boolean;
  /** The status lines (errors, waiting, preparing), shown above the buttons on both screens. */
  children?: ReactNode;
}

/** When `focus` is set, focuses the first enabled button in the returned container, so keyboard players land on the
 *  new screen. */
function useFocus(focus: boolean) {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (focus) ref.current?.querySelector<HTMLButtonElement>("button:not(:disabled)")?.focus();
  }, [focus]);
  return ref;
}

/** The first start screen: single-player training or the multiplayer game. */
export function ModeChoice({
  name,
  disabled,
  focusFirst,
  children,
  onSolo,
  onMultiplayer,
  onQuestions,
}: Props & { onSolo: () => void; onMultiplayer: () => void; onQuestions: () => void }) {
  const { t } = useTranslation();
  const first = useFocus(focusFirst);
  return (
    <>
      {name && <h2 className="greeting">{t("game.modeGreeting", { name })}</h2>}
      {children}
      <div ref={first} className="plates">
        <button className="primary wide" onClick={onSolo}>
          {t("game.solo")}
        </button>
        <button className="secondary wide" disabled={disabled} onClick={onMultiplayer}>
          {t("game.multiplayer.title")}
        </button>
        <hr className="plates-separator" />
        <button className="secondary wide" onClick={onQuestions}>
          {t("game.questions")}
        </button>
      </div>
    </>
  );
}

/** The single-player start screen: the quick games, a custom game and the way back to the mode choice. */
export function SoloChoice({
  name,
  disabled,
  focusFirst,
  children,
  loggedIn,
  onPlay,
  onBack,
}: Props & { loggedIn: boolean; onPlay: (settings: GameSettings) => void; onBack: () => void }) {
  const { t } = useTranslation();
  const [customOpen, setCustomOpen] = useState(false);
  const first = useFocus(focusFirst);
  return (
    <>
      {name && <h2 className="greeting">{t("game.greeting", { name })}</h2>}
      <p className="lead">{t("game.intro")}</p>
      {children}
      {!customOpen && (
        <div ref={first} className="plates">
          {QUICK_GAME_SIZES.map((count, i) => (
            <button
              key={count}
              className={`plate ${i === 0 ? "primary" : "secondary"}`}
              disabled={disabled}
              onClick={() => onPlay({ count, tags: [] })}
            >
              <Trans i18nKey="game.quickGame" count={count} components={{ num: <b />, noun: <span /> }} />
            </button>
          ))}
          <button className="secondary wide" disabled={disabled} onClick={() => setCustomOpen(true)}>
            {t("game.customGame")}
          </button>
          <hr className="plates-separator" />
          <button className="secondary wide" onClick={onBack}>
            {t("game.back")}
          </button>
        </div>
      )}
      {customOpen && (
        <CustomGame loggedIn={loggedIn} disabled={disabled} onPlay={onPlay} onCancel={() => setCustomOpen(false)} />
      )}
    </>
  );
}
