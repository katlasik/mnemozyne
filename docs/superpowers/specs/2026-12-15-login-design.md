# Login and player profile — design

## Intent

Players can log in and see their own profile: the games they played, their scores and their answers.
Today the server forgets every answer once it is judged, so this needs accounts, saved games and
three new screens.

## Goals

- Create an account (player name + e-mail + password), log in with e-mail and password, log out.
- Sign in with Google, when the server is configured for it (see "Sign in with Google").
- While logged in, every game is saved: when it started and finished, and each answer (question,
  expected answer, what was heard, right or wrong).
- A profile page lists your games, newest first. Clicking a game shows its answers.

## Non-goals

- Protecting the admin editor (a later change).
- Renewing tokens automatically, password reset, confirming the e-mail or sending any mail.
- Seeing other players' profiles (the public ranking shows only names and totals; see "Ranking").

## Anti-goals

- Playing without logging in must keep working exactly as today. Those games are simply not saved.
- No natural-language text processing in code (CLAUDE.md). A player's name and e-mail are stored exactly
  as typed, except that leading and trailing whitespace is trimmed. Comparing them ignoring case is done
  by Postgres (`lower(...)`), not by code. The e-mail check is a format check only (see the API).

## Approaches considered

- **Server-side sessions** (a random token in a cookie and a `sessions` table). Logout is real and no
  new libraries are needed. Rejected by the user in favour of JWT.
- **JWT with refresh tokens.** Players stay logged in for days, but blocking a user or logging out needs
  stored refresh tokens, which means a table again. Not chosen.
- **Short-lived JWT, log in again when it expires — chosen.** No server-side state. A stolen token works
  for at most 2 hours.

## Decided

- **Token:** a JWT (HS256, crate `jsonwebtoken`) carrying the user id and an expiry 2 hours after
  login. It is sent as cookie `mnemozyne_token` (`HttpOnly; SameSite=Strict; Path=/; Max-Age=7200`).
  There is no `Secure` flag, because the app runs on plain http on localhost. Logging out overwrites
  the cookie with `Max-Age=0`. When the token expires, the player logs in again.
- **Secret:** env var `JWT_SECRET`. If it is unset, the server generates a random secret at startup
  and logs a warning. Tokens then stop working on every restart, which is acceptable for development.
  Add a row to the README's settings table.
- **Passwords:** hashed with `argon2` (PHC string in `users.password_hash`).
- **Tables:** migration `20261215000000_users_and_games.sql`, which already exists: `users`, `games`,
  `game_answers`. Answers copy the question and the expected answer, so history survives question edits.
- **Identity is the e-mail.** Migration `20261215200000_user_email.sql` adds `users.email` with a unique
  index on `lower(email)`, and replaces the unique constraint on `users.name` with a unique index on
  `lower(name)`. The column stays nullable because accounts made before it have no e-mail; those can no
  longer log in (their owners register again). The API requires an e-mail for every new account.
- **Player name is public, e-mail is private.** The player name is what other players will see (future
  dashboards and rankings), so it must be unique ignoring case ("Ola" and "ola" are the same name). The
  e-mail is used only to log in and is shown only to its owner (`GET /api/me`); it is never sent to
  other players.
- **Open sign-up** on the login page.
- **Playing:** when a logged-in player starts a game, the frontend creates a game, sends its id with each
  answer and marks the game finished at the end. When logged out, nothing changes.
- **UI** (all text in Polish, from the locale files):
  - Header, right side: "Zaloguj" (links to `/login`) when logged out; when logged in, the player's
    name (links to `/profile`) and "Wyloguj".
  - `/login`, a regular login screen in a real `<form>` (Enter submits). Login: heading "Logowanie",
    fields E-mail (`type="email"`, `autocomplete="email"`) and Hasło (`autocomplete="current-password"`),
    a primary button "Zaloguj", and below it "Nie masz konta? Załóż konto", which switches the same page
    to the register form. Register: heading "Rejestracja", fields Nazwa gracza (`autocomplete="nickname"`),
    E-mail and Hasło (`autocomplete="new-password"`), a button "Załóż konto", and "Masz już konto?
    Zaloguj się" to switch back. Errors are shown inline: 400 names the broken limit, 401 "Zły e-mail lub
    hasło.", 409 "Ten e-mail jest już zajęty." or "Ta nazwa gracza jest już zajęta.", and a network error.
  - `/profile`: the player's name and a summary (number of games, average score), then the games
    newest first as `date  correct / answered  ▸`. A game expands to show its answers: ✓/✗, the
    question, what was heard and, if wrong, the expected answer. Unfinished games are marked "przerwana".
    Logged out → redirect to `/login`.

## Sign in with Google

OpenID Connect authorization code flow, done by the server (`backend/src/google.rs`, using `reqwest`).

- **Config:** `GOOGLE_CLIENT_ID` and `GOOGLE_CLIENT_SECRET` (an OAuth client of type "Web application").
  Both unset → Google sign-in is off and everything works as before; only one set → off, with a warning.
  `GOOGLE_REDIRECT_URL` overrides the callback URL, which is otherwise the request's origin +
  `/api/auth/google/callback` (`https` only when the request has `X-Forwarded-Proto: https`). The Vite
  dev server's proxy keeps the browser's `Host` header (`changeOrigin: false`), so the same default works
  on http://localhost:5173 and on http://127.0.0.1:3000. Every such URL must be an authorized redirect URI
  of the OAuth client. README rows for all three.
- **Flow:**
  1. The login page links to `/api/auth/google` (a full-page navigation, not a fetch). The server
     redirects to Google's authorization endpoint (`response_type=code`, `scope=openid email profile`)
     with a random `state` and `nonce`, stored in a signed JWT in the cookie `mnemozyne_google_state`
     (`HttpOnly; SameSite=Lax; Path=/api/auth/google; Max-Age=600`). Lax, because Google's redirect back
     is a top-level cross-site navigation.
  2. `/api/auth/google/callback?code&state` checks `state` against the cookie, posts the code to Google's
     token endpoint and reads the `id_token` from the answer. The token came straight from Google over
     TLS, so its signature is not checked (OIDC Core §3.1.3.7); the claims are: `iss` is
     `accounts.google.com` or `https://accounts.google.com`, `aud` is the client id, `exp` is in the future,
     `nonce` matches the cookie and `email_verified` is true. The state cookie is always cleared.
  3. The user with that Google id (`sub`) is logged in. Else the user with that e-mail (ignoring case) gets
     the Google id attached and is logged in, unless their account is already linked to another Google
     account (→ failure). Else it is a new player: a JWT with the Google id and e-mail goes into the cookie
     `mnemozyne_google_signup` (same attributes, 10 minutes) and the browser goes to `/login?google=signup`.
  4. Logged in = the usual 2-hour `mnemozyne_token` cookie and a redirect to `/`. Any failure (cancelled at
     Google, state mismatch, token exchange or claim check failed) → redirect to `/login?error=google`, with
     the cause in the server log.
  5. On `/login?google=signup` the player picks a player name ("Wybierz nazwę gracza", a note that other
     players see it, "Zapisz"). `POST /api/auth/google/complete` creates the account with the e-mail and
     Google id and no password, logs in, and the page goes to `/`.
- **Tables:** migration `20261215300000_google_sso.sql` adds `users.google_sub` (unique) and makes
  `password_hash` nullable. Password login to an account without a password gives the usual 401, and
  takes as long (the dummy hash is checked).
- **UI:** in both login and register mode, when `GET /api/auth/config` says `google: true`, a thin "lub"
  divider and a "Zaloguj przez Google" button under the form. `/login?error=google` shows "Logowanie przez
  Google nie powiodło się."

## Profile settings

A section "Ustawienia konta" at the bottom of `/profile`, under the game list, as one card per setting:

- **Nazwa gracza:** the current name and "Zmień", which opens an inline form (the same rules as registration,
  with the note that other players see the name). Saving updates the header and the profile at once.
- **E-mail:** shown read-only. Changing it would need e-mail verification, which the app does not have.
- **Hasło:** "Zmień hasło" asks for the current and the new password (at least 6 characters). An account made
  through Google has no password, so it gets "Ustaw hasło" with only the new password; password login works
  from then on.
- **Google:** "Połączone z Google" or, when Google sign-in is configured and the account is not linked, a link
  "Połącz z Google" to `/api/auth/google?link=1`. That works like signing in, except that it needs a logged-in
  player (else → `/login?error=google`) and the callback links the Google account to that player instead of
  logging in: → `/profile?google=linked` (a short confirmation), `/profile?error=google_taken` when another
  player has that Google account, or `/profile?error=google` on any other failure. The player's id rides in the
  state cookie, which is a signed JWT (`{state, nonce, link_user?, exp}`), because the login cookie is
  `SameSite=Strict` and so is not sent on the way back from Google. There is no unlinking (kept simple).
- **Usuń konto:** a danger-styled card. The button opens a confirmation that asks for the player name; it is
  compared after trimming, ignoring case (by Postgres, like the uniqueness rule). Deleting drops the user with
  their games and answers (the existing cascade), clears the login cookie and goes to `/` logged out.

## API

All JSON. "Auth" means a valid `mnemozyne_token` cookie; a missing, invalid or expired one gives `401`.

| Method & path | Auth | Body → response |
|---|---|---|
| `POST /api/auth/register` | – | `{email, name, password}` → `201 {name}` and sets the cookie. `400` if the e-mail is not a plausible address (after trimming: at most 254 chars, exactly one `@` with both parts non-empty, a dot after the `@`), the name is empty or longer than 50 chars after trimming, or the password is shorter than 6 chars. `409 {"error": "email_taken"}` or `409 {"error": "name_taken"}` if another account has that e-mail or player name, ignoring case. |
| `POST /api/auth/login` | – | `{email, password}` → `200 {name}` and sets the cookie. The e-mail is matched ignoring case. `401` if the e-mail is unknown, the account has no password (made through Google) or the password is wrong (the same error for all, and as slow). |
| `POST /api/auth/logout` | – | → `204` and clears the cookie. |
| `GET /api/auth/config` | – | → `{google: bool}`: whether Google sign-in is configured. |
| `GET /api/auth/google` | – | → `302` to Google, setting the state cookie; `404` when Google sign-in is off. With `?link=1` the player must be logged in (else `302` to `/login?error=google`) and Google gets linked to their account. |
| `GET /api/auth/google/callback` | state cookie | `?code&state` (or `?error`) → `302` to `/` (logged in), `/login?google=signup` (new player, signup cookie set) or `/login?error=google`; when linking, to `/profile?google=linked`, `/profile?error=google_taken` or `/profile?error=google`. Clears the state cookie. |
| `POST /api/auth/google/complete` | signup cookie | `{name}` → `201 {name}`, sets the login cookie and clears the signup cookie. `401` without a valid signup cookie, `400` for an empty or too long name, `409 {"error": "name_taken"}` (the signup cookie stays, so another name can be tried) or `409 {"error": "email_taken"}` if the e-mail got taken meanwhile. |
| `GET /api/me` | yes | → `{name, email, has_password, google_linked}` (the only response that carries the e-mail) |
| `PATCH /api/account/name` | yes | `{name}` → `200 {name}`. `400` for an empty or too long name (after trimming), `409 {"error": "name_taken"}` if another player has it, ignoring case (the player's own name in another case is fine). |
| `POST /api/account/password` | yes | `{current?, new}` → `204`. `401 {"error": "wrong_password"}` if the account has a password and `current` is wrong or missing; `400` if `new` is shorter than 6 chars. |
| `DELETE /api/account` | yes | `{confirm_name}` → `204`, deletes the account with its games and answers and clears the cookie. `400` if `confirm_name` (trimmed) is not the player name, ignoring case. |
| `POST /api/games` | yes | → `201 {id}` |
| `POST /api/games/:id/finish` | yes | → `204`; `404` if the game is not yours |
| `GET /api/profile` | yes | `?page` (1-based) → `{name, games: [{id, started_at, finished_at, correct, answered}], per_page, game_count, correct_total}`: one page of games, newest first, and the totals over all of them |
| `GET /api/games/:id` | yes | → `{id, started_at, finished_at, answers: [{question, expected, transcript, correct}]}` in answer order; `404` if not yours |
| `GET /api/stats` | yes | → the player's own statistics, see "Statystyki"; `401` also when the user no longer exists |
| `GET /api/ranking?period=week\|all` | optional | → the public ranking, see "Ranking". `period` defaults to `all`; another value is `400`. Logged in, the response also says where the player stands. |
| `POST /api/answer/:id?game=<game id>` | optional | As today. When `game` is given and the token is valid and the game is the player's own and unfinished, the answer is saved after judging. Otherwise nothing is saved, and the answer is still judged and returned. |

## Statystyki

`/profile/stats` (tab title "Statystyki"), logged in only (else redirect to `/login`), linked from the top of the
profile page. Backend in `stats.rs`, SQL in the "Statistics and ranking" section of `db.rs`. Only the player's own
answers are ever counted. A player with no answers sees only "Zagraj kilka gier, żeby zobaczyć statystyki."

Common rules: answers are grouped per question by `question_id`, or by the copied question text once the question
was deleted (the id is then NULL); the text and expected answer shown are the newest answer's copies. Categories are
tags, joined through `question_tags`: a question with several tags counts in each, an untagged (or deleted) question
counts as "bez kategorii".

`GET /api/stats` → `{summary, recent_games, min_tag_answers, tags, hard_min_wrong, hard_questions,
mastered_min_answers, mastered_questions}`:

1. **Podsumowanie** — `summary: {games_finished, games_interrupted, answered, correct, average_score, best_game}`.
   Interrupted = no finish time (a running game counts too). `average_score` = correct answers per finished game
   (null before the first). `best_game: {started_at, correct, answered}` = the finished game with the most correct
   answers; ties go to fewer answers, then the newest.
2. **Wyniki w ostatnich grach** — `recent_games: [{started_at, correct, answered}]`: the last 20 games with at least
   one answer, oldest first. Drawn as an SVG bar chart of % correct on a fixed 0–100% scale (one colour, no legend),
   a tooltip per bar and a screen-reader table as the text alternative.
3. **Kategorie** — `tags: [{tag, answered, correct}]` (`tag` null = "bez kategorii"), every category the player
   answered. Only those with at least `min_tag_answers` (5) answers are ranked: "Najlepiej idzie" (top 5) and
   "Najsłabiej idzie" (bottom 5, worst first; with fewer than 10 ranked, the better half is the top), ties broken by
   more answers. "Wszystkie kategorie" opens the full table.
4. **Trudne pytania** — `hard_questions`: questions answered wrong at least `hard_min_wrong` (2) times, most wrong
   first, then the most recently answered; at most 20. Each `{question, expected, last_transcript, last_correct,
   answered, wrong, last_answered_at}`: "Źle: 3 z 5", the correct answer and what was heard the last time (✓/✗).
5. **Opanowane pytania** — `mastered_questions` (same fields): always answered correctly and at least
   `mastered_min_answers` (3) times; most answers first; at most 10.

## Ranking

`/ranking` (tab title "Ranking"), open to everyone; a "Ranking" link in the header next to the account links. Player
names are public by design; the ranking never sends e-mails, ids or any other account data, and a deleted account
simply disappears (cascade).

`GET /api/ranking?period=week|all` → `{period, min_answers, players, me, min_question_answers, hardest_questions,
easiest_questions, tags}`:

1. **Ranking graczy** — `players: [{rank, name, answered, correct, games, me}]`: players with at least `min_answers`
   answers in the period (all time: 50; "Ostatnie 7 dni": 20, counting answers given in the last 7 days), by share of
   correct answers, ties by more correct answers (equal on both share a rank), then by name. `games` = games with an
   answer in the period. The logged-in player's row has `me: true` and is highlighted. `me: {answered, missing}` (null
   when logged out): when `missing > 0` the page says "Do rankingu brakuje Ci N odpowiedzi". The period switch
   ("Ostatnie 7 dni" / "Cały czas") is the `?period=week` query parameter of the page too, and applies to this list
   only.
2. **Najtrudniejsze pytania (wszyscy gracze)** — `hardest_questions: [{question, expected, answered, correct,
   players}]`: questions with at least `min_question_answers` (5) answers from all players together, lowest % correct
   first (ties: more answers), top 15. `players` = distinct players who answered it. No transcripts.
3. **Kategorie (wszyscy gracze)** — `tags`: per tag over all players, with the same 5-answer threshold and
   "bez kategorii" rule as the personal statistics, hardest first.
4. **Najłatwiejsze pytania** — `easiest_questions`: as 2, highest % correct first, top 10.

## Left to the builder

- Module layout (suggested: `auth.rs` for JWT, the cookie and the extractor, user/game routes beside it;
  all SQL in `db.rs`).
- Reading the cookie from the `Cookie` header without adding a crate.
- Frontend state for "who is logged in" (fetch `/api/me` on load) and how the game engine gets the game id.
- Styling, matching the existing pages.
