---
name: frontend
description: Use when writing, changing, reviewing or testing the React/TypeScript frontend in this repo (frontend/src/**, frontend/public/, vite.config.ts, locales), including the game loop, microphone/speech code, the admin question editor, UI text and translations, styling, or calls to the Rust /api endpoints.
---

# Mnemozyne frontend

React 19 + TypeScript (strict) SPA built with Vite 8. It uses react-router 7, i18next + react-i18next, Vitest 5 with jsdom and Testing Library, and plain CSS. There is no UI kit, no state library, no CSS framework and no data-fetching library. Don't add one without asking.

All commands run from `frontend/`.

## Layout

| Path | What |
|---|---|
| `src/Header.tsx` | Shared header. Page-specific items (e.g. the score) are passed as `Header` children and land in `.header-right`. |
| `src/main.tsx` | Router: `/` → `GamePage`, `/admin` → `AdminPage`, `*` → redirect to `/`. Sets `document.title`. |
| `src/game/engine.ts` | `Game` class: the whole game loop, independent of React. |
| `src/game/GamePage.tsx` | Renders `Game` state. Also `domView`, which drives the timer bar and mic dot directly on the DOM. |
| `src/game/mic.ts` | Mic capture → mono f32 PCM at 16 kHz, voice-activity end detection. |
| `src/game/speech.ts` | Piper TTS via `/api/tts`, with browser `speechSynthesis` as the fallback. Verdict tones. |
| `src/game/api.ts`, `src/admin/api.ts` | The only places that call `fetch`. |
| `src/admin/` | Question editor: `AdminPage`, `QuestionForm`, `Pager`. |
| `src/i18n/` | i18next setup, typed keys, `locales/{pl,en}.json`, `locales/speech.pl.json`. |
| `src/styles/app.css` | All styles. One file, with CSS variables in `:root` and dark mode. |
| `public/recorder-worklet.js` | AudioWorklet, served as-is (plain JS, not bundled). |

## Verify a change, in this order

| Step | Command | Notes |
|---|---|---|
| 1. Types | `npm run typecheck` | `tsc -b`, strict with `noUnusedLocals`/`noUnusedParameters`. It also catches i18n key typos. |
| 2. Tests | `npm test` | `vitest run`. Fast, no network. Never use bare `vitest`, which starts watch mode and never exits. |
| 3. Build | `npm run build` | Required before checking through the Rust server on :3000, because it serves `frontend/dist`. |

There is no linter and no Prettier in the project. Don't run `npx prettier` or `eslint`, and don't add them. Match the existing style by hand:
- double quotes, semicolons, trailing commas, 2-space indent, lines up to ~120 chars
- named exports (`export function GamePage`), no default exports except `i18n`
- `import type` / `type X` inline imports for types-only

To see a change live: `npm run dev` on :5173 with hot reload. It forwards `/api` to the Rust server, which must be running on :3000 (`bacon` or `cargo run --release` from the repo root).

## Conventions

**Game logic lives in `engine.ts`, not in components.** `Game` publishes immutable `GameState` snapshots: `set(patch)` spreads into a new object and notifies listeners. `GamePage` reads them with `useSyncExternalStore(game.subscribe, game.getSnapshot)`.
- New game behaviour = a field on `GameState` + logic in `Game` + rendering in `GamePage`. Don't put `useState`/`useEffect` game logic in the component.
- Never mutate `this.state`. Always go through `this.set({...})`.
- Anything that changes every frame (mic level, timer bar) goes through the `GameView` callbacks that write to the DOM via refs. It must not go through state, which would re-render ~300×/s.
- Pause/stop works by throwing the `ABORTED` symbol from `checkInterrupted()`. Reading the question and recording are cut short by a pause and restart on resume, so a new await in that phase is followed by `this.checkInterrupted()`. The verdict phase (after `submitAnswer`) deliberately runs to completion, so new verdict audio gets no `checkInterrupted()`. `Speech` already stays silent while paused.
- Small rules (scoring, streaks, counters) go in exported pure functions in `engine.ts`, which are tested in `engine.test.ts`. Importing `engine.ts` in jsdom is safe because nothing runs at import time.
- `start()` must be called directly from a click handler, because it unlocks audio playback. Don't move it behind an `await` or a `useEffect`.

**API calls.**
- Only in `game/api.ts` or `admin/api.ts`, as small typed functions. Components never call `fetch` themselves.
- URLs are relative (`/api/...`). Path params go through `encodeURIComponent`.
- Admin calls go through the `api<T>()` helper, which throws `ApiError` with the HTTP `status` and the server's `error` message.
- Keep TS interfaces in step with the Rust structs (`snake_case` query params like `per_page`, fields as the server serializes them). If you change one side, check the other in `backend/src/`.
- Effects that fetch create an `AbortController` and abort it in the cleanup (see `AdminPage`).

**UI text and i18n.**
- Every visible string goes through `t("...")` and lives in **both** `locales/pl.json` and `locales/en.json`, under the same key. Keys are type-checked from `pl.json`, so add the key there first.
- Plurals are triggered only by the `count` variable. Use `count` when the noun must agree with the number ("3 pytania"). Polish then needs `_one`, `_few`, `_many` and `_other` (`_other` is for fractions), English needs `_one` and `_other`, and the key goes into the plural list in `i18n.test.ts`. For a bare number with no agreeing noun ("Seria: 5"), use another variable name (`{{streak}}`), which needs no plural forms.
- `i18n.test.ts` enforces that both locales have the same keys and the plural forms.
- Text with markup uses `<Trans i18nKey components={{ strong: <strong /> }} />`. Don't concatenate translated fragments.
- **Anything spoken aloud is always Polish:** use `speechT("...")` and `locales/speech.pl.json`, never `t()`. The questions, the Piper voice and the judge are Polish whatever the UI language. Speech keys are type-checked too (the `speech` namespace in `i18next.d.ts`), and there are no English speech lines to add. Add a spoken-line assertion to the "speak in Polish" test in `i18n.test.ts`.
- TTS reads whatever text it gets. For a fixed phrase, write the words out ("Pięć z rzędu!"). Use an interpolated digit only when the number varies, as in `gameOver`.
- New language: add `locales/<code>.json`, then register it in `LANGUAGES` and `resources` in `src/i18n/index.ts`.

**Styling.**
- Plain class names in `src/styles/app.css`. No CSS modules, no inline style objects (except the per-frame DOM writes in `domView`).
- Use the colour variables (`--bg`, `--card`, `--text`, `--muted`, `--accent`, `--good`, `--bad`, `--track`), not new hex literals, so dark mode keeps working. The one exception is the `#fff` text on the accent-coloured button. A new colour needs a value in both the light `:root` and the `prefers-color-scheme: dark` block.
- Reuse the existing classes: `screen`, `primary`/`secondary`/`danger` buttons, `warning`, `muted`.

**React.**
- Function components with hooks only.
- `StrictMode` is on, so effects run twice in dev. Every effect must clean up (listeners, timers, AbortControllers, `game.stop()`).
- Buttons inside forms get an explicit `type="button"` unless they submit.

**Audio.**
- `/api/answer` expects raw mono f32 little-endian PCM at 16 kHz (`WHISPER_RATE`). Don't encode WAV/WebM.
- Thresholds at the top of `mic.ts` (`SPEECH_RMS`, `MIN_SPEECH_MS`, `END_SILENCE_MS`) are tuned. Change them only on purpose, and update `mic.test.ts`.
- Keep `noiseSuppression: false`, because it hurts Whisper.

## Tests

- Vitest, with test files next to the code: `foo.ts` → `foo.test.ts`. Use `describe`/`it`, with names that read as sentences (`it("marks gaps around the current window")`).
- Test pure logic by exporting it from the module (`pageItems`, `speechEndDetector`, `downsample`, `voiceScore`) and calling it directly. Prefer this over rendering components.
- jsdom has no `AudioContext`, `getUserMedia`, `speechSynthesis` or audio playback. Don't test `Mic.open`, `Speech.speak` or `Game.start` end to end. Pull the logic out into a pure function and test that. For timing use `vi.fn()` / `vi.useFakeTimers()`.
- No network in tests. If you need to test an API helper, stub `fetch` with `vi.stubGlobal("fetch", vi.fn(...))`.

## Common mistakes

| Mistake | Instead |
|---|---|
| Hard-coded UI string | `t("key")`, with the key in both `pl.json` and `en.json` |
| `t()` for something spoken aloud | `speechT()` + `speech.pl.json` |
| Game logic in `GamePage` with `useState` | A field on `GameState`, updated in `Game` via `set()` |
| Mic level / timer in React state | `GameView` callback writing to a ref |
| `fetch("/api/...")` inside a component | A typed function in `game/api.ts` / `admin/api.ts` |
| Hex colour in CSS | A CSS variable, defined for light and dark |
| `npx vitest` / `vitest` (watch mode hangs) | `npm test` |
| Running Prettier/ESLint | Hand-match the style |
| Checking on :3000 without rebuilding | `npm run build`, or use `npm run dev` on :5173 |
| Effect without cleanup | Return a cleanup. StrictMode runs effects twice. |
