import type { RefObject } from "react";

import type { GameView } from "./engine";

/** Drives the timer bar directly on the DOM (it changes every frame). The mic level is not shown. */
export function domView(timerRef: RefObject<HTMLDivElement | null>): GameView {
  return {
    level() {},
    timerStart(ms) {
      const bar = timerRef.current;
      if (!bar) return;
      bar.style.transition = "none";
      bar.style.width = "0%";
      void bar.offsetWidth; // restart the transition
      bar.style.transition = `width ${ms}ms linear`;
      bar.style.width = "100%";
    },
    timerStop() {
      const bar = timerRef.current;
      if (!bar) return;
      bar.style.width = getComputedStyle(bar).width;
      bar.style.transition = "none";
    },
    timerReset() {
      const bar = timerRef.current;
      if (!bar) return;
      bar.style.transition = "none";
      bar.style.width = "0%";
    },
  };
}
