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
- Table `question_tags (question_id TEXT REFERENCES questions(id) ON DELETE CASCADE, tag TEXT, PRIMARY KEY
  (question_id, tag))` with an index on `tag`.
- Tags exist on their own (migration `20261215600000_tags`): `tags (name TEXT PRIMARY KEY, description TEXT,
  created_at)`, backfilled from `question_tags`, and `question_tags.tag REFERENCES tags(name) ON UPDATE CASCADE ON
  DELETE CASCADE`, so renaming or deleting a tag carries over to every question. A trigger on `question_tags`
  (`20261215700000_create_missing_tags`) creates a tag the first time a question gets it (editor, seeding).
  Taking a tag off its last question keeps the tag.
- A tag is an opaque string, compared exactly. Code only trims surrounding whitespace and rejects empty tags,
  tags over 40 characters and tags containing a comma (commas separate tags in the query string). The description is
  optional, trimmed (blank = none), at most 200 characters; it also tells the LLM what belongs to the tag.
- `questions.jsonl` gains an optional `"tags": [...]` per question; seeding stores them. No bundled question has
  tags yet.
- The admin editor:
  - the question form gets a tags field: type a tag and press Enter or comma to add it as a chip, × removes it;
    every existing tag (also unused ones) is suggested, and a new name creates the tag when the question is saved;
  - the question list gets a tags column and a tag filter next to the existing source filter;
  - a "Tagi" link opens the tag screen `/admin/tags` (tab title "Tagi"): every tag with its description and
    question count; add a tag (name + optional description), edit (rename on every question, change the
    description), delete (the confirmation says how many questions lose it).

### API changes
| Method & path | Change |
|---|---|
| `GET /api/questions?count=N&tags=a,b` | `count` 1–100 (default: the current round size; out of range → 400). `tags` is optional, comma-separated; a question matches if it has any of them. Random order, as now. |
| `GET /api/tags` | New, public: `[{tag, count}]` sorted by tag. Only tags in use. |
| `GET /api/admin/questions?…&tag=x` | New optional filter. |
| Admin question JSON (list, create, update) | Gains `tags: string[]`, sorted. Create and update replace the whole set. Invalid tag → 400. |
| `GET /api/admin/tags` | Every tag: `[{name, description, count}]` sorted by name (also tags without questions). |
| `POST /api/admin/tags {name, description?}` | 201 with the tag; 409 taken name; 400 `invalid name` / `invalid description`. |
| `PUT /api/admin/tags/:name {name, description?}` | Rename + description; 200 / 404 / 409 (new name is another tag's) / 400. |
| `DELETE /api/admin/tags/:name` | 204, the tag is taken off its questions; 404. |

Admin errors are `{"error": ...}`: 400 `invalid <field>`, 404 `not found`, 409 `duplicate`.

### Admin AI tools
All three tools work on the question form as it stands (saved or not) and only fill in the form: nothing is saved
until the admin saves it. Prompts are `backend/prompts/autotag.txt`, `check.txt` and `rephrase.txt` (Polish), every
reply is JSON constrained by a schema. Ollama down → 503 (`ollama unavailable`); blank question or answer → 400.
serde_json sends a schema's properties sorted by name and the model writes them in that order, so the reply fields
are named to sort in the order the model should decide them (`existing_tags` before `new_tag`; `problems` before
`valid`; `question` before `right_answer`) and are renamed to the API names below.

| Button | Endpoint | Reply | UI |
|---|---|---|---|
| "Otaguj (AI)" | `POST /api/admin/questions/autotag {question, answer, tags?}` | `{tags: [...], new_tag: string\|null}`: up to 3 existing tags (the schema limits them to the existing names, and the code drops anything else), at most one new tag (valid by the tag rules; one that exists counts as existing). The prompt lists the tags with their descriptions; the form's current tags are a hint. | The suggestions the question does not have yet as chips with + (add) and × (reject); the new one is marked "nowy". |
| "Sprawdź (AI)" | `POST /api/admin/questions/check {question, answer}` | `{ok, problems: [string], suggested_question, suggested_answer}`: factual error, more than one valid answer, too vague an answer, typos/grammar. A suggestion equal to the current text is dropped; the verdict (written last) is final, so with `ok` true the problems and fixes are dropped. | "Bez uwag" or the problems, with "Zastosuj" per suggestion. |
| "Przeformułuj (AI)" | `POST /api/admin/questions/rephrase {question, answer}` | `{options: [{question, answer}]}`, 2–3 rewordings that read well aloud, same meaning; the answer changes only in grammatical form when the new question needs it. | A list with "Użyj" per option. The question keeps its id when saved (update never changes ids). |

**Bulk auto-tagging** (tag screen, "Otaguj nieotagowane (AI)"): a server-side background job over every question
without tags at the start, one at a time (~1.5 s each, so hours for ~8000), using only existing tags (the new-tag
part of the reply is ignored). A question tagged by the admin in the meantime, or deleted, is left alone. One job at
a time; it lives in server memory, so it survives the page being closed but not a server restart (the UI says so).
After 5 failures in a row (Ollama down) it gives up. The UI polls every 3 s and shows done / total, tagged and
failed counts, with a "Zatrzymaj" button (stops after the current question).

| Method & path | |
|---|---|
| `POST /api/admin/autotag-job` | Start: 202 with the status; 409 while one runs; 400 when there are no tags. |
| `GET /api/admin/autotag-job` | `{state, done, total, tagged, failed}`; `state` is `idle`, `running`, `stopping`, `stopped`, `finished` or `failed`. |
| `DELETE /api/admin/autotag-job` | Asks it to stop; 200 with the status. |

## Not in this change
- Protecting the admin editor.
- Remembering custom-game settings between visits.
