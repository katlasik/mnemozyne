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

/** A person: a head over shoulders, drawn in the button's text colour. Decorative, the label names the button. */
function SoloPicture() {
  return (
    <svg className="mode-picture" viewBox="0 0 64 64" aria-hidden="true" focusable="false">
      <circle cx="32" cy="20" r="11" fill="currentColor" />
      <path d="M12 56c0-12 9-20 20-20s20 8 20 20z" fill="currentColor" />
    </svg>
  );
}

/** Three people, the middle one in front. Decorative, the label names the button. */
function MultiplayerPicture() {
  return (
    <svg className="mode-picture" viewBox="0 0 64 64" aria-hidden="true" focusable="false">
      <g fill="currentColor" opacity="0.6">
        <circle cx="14" cy="22" r="7" />
        <path d="M1 50c0-9 6-15 13-15s13 6 13 15z" />
        <circle cx="50" cy="22" r="7" />
        <path d="M37 50c0-9 6-15 13-15s13 6 13 15z" />
      </g>
      <circle cx="32" cy="22" r="9" fill="currentColor" />
      <path d="M15 56c0-11 8-18 17-18s17 7 17 18z" fill="currentColor" />
    </svg>
  );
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
      <div ref={first} className="plates modes">
        <button className="primary mode" onClick={onSolo}>
          <SoloPicture />
          <span>{t("game.solo")}</span>
        </button>
        <button className="secondary mode" disabled={disabled} onClick={onMultiplayer}>
          <MultiplayerPicture />
          <span>{t("game.multiplayer.title")}</span>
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
