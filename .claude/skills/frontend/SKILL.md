---
name: frontend
description: Use when writing, changing, reviewing or testing the React/TypeScript frontend in this repo (frontend/src/**, frontend/public/, vite.config.ts, locales), including the game loop, microphone/speech code, the questions page, UI text and translations, styling, or calls to the Rust /api endpoints.
---

# Mnemozyne frontend

React 19 + TypeScript (strict) SPA built with Vite 8. It uses react-router 7, i18next + react-i18next, Vitest 5 with jsdom and Testing Library, and plain CSS. There is no UI kit, no state library, no CSS framework and no data-fetching library. Don't add one without asking.

All commands run from `frontend/`.

## Layout

| Path | What |
|---|---|
| `src/Header.tsx` | Shared header, no app name. `back` adds the "← Wróć do gry" link on the left (every page but the game). Page-specific items (e.g. the score) are passed as `Header` children and land in `.header-right`. |
| `src/main.tsx` | Router: `/` → `GamePage`, `/multiplayer` → `MultiplayerPage`, `/questions` → `QuestionsPage`, `/questions/tags` → `TagsPage`, `/login` → `LoginPage`, `/profile` → `ProfilePage`, `/profile/stats` → `StatsPage`, `/ranking` → `RankingPage`, `*` → redirect to `/`. Sets `document.title`. Wraps everything in `SessionProvider`. |
| `src/account/` | Login and profile: `session.tsx` (`useSession()`: who is logged in, from `GET /api/me`), `LoginPage` (also takes the mailed codes that confirm an address or reset a password), `ProfilePage`. The token is an HttpOnly cookie the frontend never touches. |
| `src/game/engine.ts` | `Game` class: the whole game loop, independent of React. |
| `src/game/multiplayer.ts`, `multiplayerGame.ts` | The multiplayer buzzer game (ADR 0051): its rules as a pure state machine, and `MultiplayerGame`, its loop, which reuses the normal mode's speech, microphone and judge. |
| `src/game/GamePage.tsx` | Renders `Game` state. Also `domView`, which drives the timer bar (ten LED segments, a CSS mask over one bar) directly on the DOM. |
| `src/game/mic.ts` | Mic capture → mono f32 PCM at 16 kHz, voice-activity end detection. |
| `src/game/speech.ts` | Piper TTS via `/api/tts` (no fallback voice: if Piper fails the line is skipped). Verdict tones. |
| `src/game/api.ts`, `src/questions/api.ts`, `src/account/api.ts` | The only places that call `fetch`. |
| `src/ranking/` | The ranking of questions by all players' answers (ADR 0047), open to everyone. |
| `src/questions/` | Questions page: `QuestionsPage`, `TagsPage`, `QuestionForm`, `Pager`. Editing is shown only to a logged-in user. |
| `src/i18n/` | i18next setup, typed keys, `locales/pl.json`, `locales/speech.pl.json`. The app is Polish only. |
| `src/styles/app.css` | All styles. One file, with CSS variables in `:root` and `:root[data-theme="dark"]`. |
| `src/theme.ts` | Light/dark theme: `useTheme()`, the stored choice, the system preference. |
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
- Only in `game/api.ts`, `questions/api.ts` or `account/api.ts`, as small typed functions. Components never call `fetch` themselves.
- URLs are relative (`/api/...`). Path params go through `encodeURIComponent`.
- Admin calls go through the `api<T>()` helper, which throws `ApiError` with the HTTP `status` and the server's `error` message.
- Keep TS interfaces in step with the Rust structs (`snake_case` query params like `per_page`, fields as the server serializes them). If you change one side, check the other in `backend/src/`.
- Effects that fetch create an `AbortController` and abort it in the cleanup (see `QuestionsPage`).

**UI text and i18n.**
- The app is Polish only: no other locales, no language switch. Every visible string goes through `t("...")` and lives in `locales/pl.json`, where keys are type-checked.
- Plurals are triggered only by the `count` variable. Use `count` when the noun must agree with the number ("3 pytania"). It then needs `_one`, `_few`, `_many` and `_other` (`_other` is for fractions), and the key goes into the plural list in `i18n.test.ts`. For a bare number with no agreeing noun ("Seria: 5"), use another variable name (`{{streak}}`), which needs no plural forms.
- `i18n.test.ts` enforces the plural forms.
- Text with markup uses `<Trans i18nKey components={{ strong: <strong /> }} />`. Don't concatenate translated fragments.
- **Anything spoken aloud** uses `speechT("...")` and `locales/speech.pl.json`, never `t()`. Speech keys are type-checked too (the `speech` namespace in `i18next.d.ts`). Add a spoken-line assertion to the "speak the spoken lines" test in `i18n.test.ts`.
- TTS reads whatever text it gets. For a fixed phrase, write the words out ("Pięć z rzędu!"). Use an interpolated digit only when the number varies, as in `gameOver`.

**Styling.**
- Plain class names in `src/styles/app.css`. No CSS modules, no inline style objects (except the per-frame DOM writes in `domView`).
- The look is "Teleturniej" (a TV quiz studio): violet with marquee gold, dark as the native mode. Fonts come from the Google Fonts `<link>` in `index.html`: `--font-display` (Big Shoulders Display 900) for numbers and headings, `--font-body` (Archivo, variable width via `font-stretch`) for the rest.
- Use the colour variables (`--bg`, `--spot`, `--card`, `--text`, `--muted`, `--accent`, `--on-accent`, `--gold`, `--on-gold`, `--gold-edge`, `--board`, `--on-board`, `--good`, `--bad`, `--track`, `--line`, `--overlay`), not hex literals, so dark mode keeps working. A new colour needs a value in both the light `:root` and the `:root[data-theme="dark"]` block, and text pairs must keep a contrast of at least 4.5:1 in both. `--accent` is violet in light and gold in dark; main buttons are gold (`--gold` / `--on-gold`) in both.
- No bouncing, chasing or pulsing decoration: the player asked for still dots. Motion only where it answers an action, like the buzzer keycaps that pulse while the buzzers are open (#157).
- The theme (`src/theme.ts`) follows `prefers-color-scheme` until the player picks one with the header button; the choice is in `localStorage`. The inline script in `index.html` sets `data-theme` on `<html>` before the first paint and must stay in step with `theme.ts`.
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
- Test pure logic by exporting it from the module (`pageItems`, `speechEndDetector`, `downsample`, `clampVolume`) and calling it directly. Prefer this over rendering components.
- jsdom has no `AudioContext`, `getUserMedia` or audio playback. Don't test `Mic.open`, `Speech.speak` or `Game.start` end to end. Pull the logic out into a pure function and test that. For timing use `vi.fn()` / `vi.useFakeTimers()`.
- No network in tests. If you need to test an API helper, stub `fetch` with `vi.stubGlobal("fetch", vi.fn(...))`.

## Common mistakes

| Mistake | Instead |
|---|---|
| Hard-coded UI string | `t("key")`, with the key in `pl.json` |
| `t()` for something spoken aloud | `speechT()` + `speech.pl.json` |
| Game logic in `GamePage` with `useState` | A field on `GameState`, updated in `Game` via `set()` |
| Mic level / timer in React state | `GameView` callback writing to a ref |
| `fetch("/api/...")` inside a component | A typed function in `game/api.ts` / `questions/api.ts` |
| Hex colour in CSS | A CSS variable, defined for light and dark |
| `npx vitest` / `vitest` (watch mode hangs) | `npm test` |
| Running Prettier/ESLint | Hand-match the style |
| Checking on :3000 without rebuilding | `npm run build`, or use `npm run dev` on :5173 |
| Effect without cleanup | Return a cleanup. StrictMode runs effects twice. |
