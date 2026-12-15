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
- Seeing other players' profiles, rankings.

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
     with a random `state` and `nonce`, stored as `state.nonce` in the cookie `mnemozyne_google_state`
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

## API

All JSON. "Auth" means a valid `mnemozyne_token` cookie; a missing, invalid or expired one gives `401`.

| Method & path | Auth | Body → response |
|---|---|---|
| `POST /api/auth/register` | – | `{email, name, password}` → `201 {name}` and sets the cookie. `400` if the e-mail is not a plausible address (after trimming: at most 254 chars, exactly one `@` with both parts non-empty, a dot after the `@`), the name is empty or longer than 50 chars after trimming, or the password is shorter than 6 chars. `409 {"error": "email_taken"}` or `409 {"error": "name_taken"}` if another account has that e-mail or player name, ignoring case. |
| `POST /api/auth/login` | – | `{email, password}` → `200 {name}` and sets the cookie. The e-mail is matched ignoring case. `401` if the e-mail is unknown, the account has no password (made through Google) or the password is wrong (the same error for all, and as slow). |
| `POST /api/auth/logout` | – | → `204` and clears the cookie. |
| `GET /api/auth/config` | – | → `{google: bool}`: whether Google sign-in is configured. |
| `GET /api/auth/google` | – | → `302` to Google, setting the state cookie; `404` when Google sign-in is off. |
| `GET /api/auth/google/callback` | state cookie | `?code&state` (or `?error`) → `302` to `/` (logged in), `/login?google=signup` (new player, signup cookie set) or `/login?error=google`. Clears the state cookie. |
| `POST /api/auth/google/complete` | signup cookie | `{name}` → `201 {name}`, sets the login cookie and clears the signup cookie. `401` without a valid signup cookie, `400` for an empty or too long name, `409 {"error": "name_taken"}` (the signup cookie stays, so another name can be tried) or `409 {"error": "email_taken"}` if the e-mail got taken meanwhile. |
| `GET /api/me` | yes | → `{name, email}` (the only response that carries the e-mail) |
| `POST /api/games` | yes | → `201 {id}` |
| `POST /api/games/:id/finish` | yes | → `204`; `404` if the game is not yours |
| `GET /api/profile` | yes | → `{name, games: [{id, started_at, finished_at, correct, answered}]}`, newest first |
| `GET /api/games/:id` | yes | → `{id, started_at, finished_at, answers: [{question, expected, transcript, correct}]}` in answer order; `404` if not yours |
| `POST /api/answer/:id?game=<game id>` | optional | As today. When `game` is given and the token is valid and the game is the player's own and unfinished, the answer is saved after judging. Otherwise nothing is saved, and the answer is still judged and returned. |

## Left to the builder

- Module layout (suggested: `auth.rs` for JWT, the cookie and the extractor, user/game routes beside it;
  all SQL in `db.rs`).
- Reading the cookie from the `Cookie` header without adding a crate.
- Frontend state for "who is logged in" (fetch `/api/me` on load) and how the game engine gets the game id.
- Styling, matching the existing pages.
