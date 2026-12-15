# Game modes, question tags and light/dark theme — design

Builds on `2026-12-15-login-design.md`, which is implemented.

## What the user asked for

- Light and dark mode.
- A logged-in player sees three quick-game buttons with different numbers of questions (10, 20, 30).
- A "custom game" button where the player chooses the number of questions.
- The player can pick questions by tag, which needs tagging of questions.

## Decisions (made by the coordinator, so the user can correct them)

### Theme
- It follows the system setting (`prefers-color-scheme`) until the player chooses. The choice is saved in
  `localStorage` and applies to every page, including admin.
- The toggle is one icon button (☀ / ☾) in the header, visible to everyone, logged in or not.
- Implemented as a second set of the existing CSS colour variables (`:root[data-theme="dark"]`), set on
  `<html>` before the first paint (inline script in `index.html`), so the page never flashes light.

### Start screen
- **Logged out:** two buttons in the same row style as the logged-in quick games: "Zagraj bez logowania
  (10 pytań)" (primary) starts an unsaved game of 10 questions over all tags (the smallest quick-game size,
  the same constant), and "Zaloguj się" (outlined) goes to `/login`. The intro text does not name a
  question count.
- **Logged in:** four buttons instead of the single start button: "10 pytań", "20 pytań", "30 pytań" and
  "Własna gra". The counts are one constant array in code. Quick games use all tags.
- **Własna gra** opens a panel on the start screen (not a new route) with:
  - the number of questions: a number field, 1 to 100, default 10;
  - the tags: a checkbox per tag with its question count. None checked means all questions;
  - the "Graj" button, plus "Anuluj" to close the panel.
  If the checked tags hold fewer questions than requested, the game plays all of them; the panel shows how
  many are available ("dostępne: 14").
- The game saves to the profile exactly as now. "Zagraj ponownie" repeats the same settings.

### Rules popup
- Every game start (every mode, logged in or out, and "Zagraj jeszcze raz") shows a popup over the game
  screen once the questions are loaded: heading "Zasady" and bullets: the number of questions loaded
  ("10 pytań", Polish plural forms), "Na odpowiedź masz 3 s" (from `ANSWER_MS`), "Odpowiadaj na głos po
  przeczytaniu pytania", and "Wynik zapisze się w Twoim profilu" when the game is being saved, otherwise
  "Gra bez logowania nie jest zapisywana". A thin bar counts down.
- It closes after `RULES_MS` (5 s), or earlier on a click anywhere on it, any key, or its "Zaczynamy"
  button. The first question is read only after it closes.
- Pausing during the popup closes it and the game waits for resume; leaving the page (stop) closes it too.
  Either way its timer is cleared, so nothing starts the game later.

### Progress dots
- Under the question on the game screen: one dot per question of the game, wrapping onto more lines for long
  games. Answered correctly: `--good`; wrong: `--bad`; not judged (server error): `--muted`; current:
  outlined in `--accent`, larger, pulsing; upcoming: `--track`. While the current question's verdict plays,
  its dot already shows the verdict.
- Dots are buttons labelled "Pytanie 3: dobrze" / "źle" / "nie oceniono" / "bieżące" / "jeszcze nie
  zadane". Only answered ones are enabled.
- Clicking an answered dot pauses the game and shows that question in place of the current one: the question,
  ✓/✗, what was heard, the expected answer and the judge's explanation if any. "Przeczytaj ponownie" speaks the
  question and the expected answer (also while paused); "Wznów grę" closes the review and resumes exactly like
  the pause button. The question cannot be answered again: the score and the saved game stay as they are.
- The engine keeps the answers of the game in `GameState.answers` (question + the judge's result, or none if
  judging failed), in question order.

### Tags
- New table `question_tags (question_id TEXT REFERENCES questions(id) ON DELETE CASCADE, tag TEXT, PRIMARY KEY
  (question_id, tag))` with an index on `tag`, in a new migration.
- A tag is an opaque string, compared exactly. Code only trims surrounding whitespace and rejects empty tags,
  tags over 40 characters and tags containing a comma (commas separate tags in the query string).
- `questions.jsonl` gains an optional `"tags": [...]` per question; seeding stores them. No bundled question has
  tags yet.
- The admin editor:
  - the question form gets a tags field: type a tag and press Enter or comma to add it as a chip, × removes it;
    the existing tags are suggested;
  - the question list gets a tags column and a tag filter next to the existing source filter.

### API changes
| Method & path | Change |
|---|---|
| `GET /api/questions?count=N&tags=a,b` | `count` 1–100 (default: the current round size; out of range → 400). `tags` is optional, comma-separated; a question matches if it has any of them. Random order, as now. |
| `GET /api/tags` | New, public: `[{tag, count}]` sorted by tag. Only tags in use. |
| `GET /api/admin/questions?…&tag=x` | New optional filter. |
| Admin question JSON (list, create, update) | Gains `tags: string[]`, sorted. Create and update replace the whole set. Invalid tag → 400. |

## Not in this change
- Tagging the existing questions automatically (for example by asking Ollama for tags). Without it the tag
  list starts empty, until tags are added in the admin editor. This is a good follow-up.
- Protecting the admin editor.
- Remembering custom-game settings between visits.
