//! Accounts and saved games: JWT in a cookie, the user extractor, and the `/api/auth/*`, `/api/me`, `/api/account*`,
//! `/api/profile` and `/api/games*` routes. Passwords and the mailed codes are the account service's (`Accounts`,
//! ADR 0035); the app keeps the player's name and games and its own login cookie.

use std::sync::Arc;

use anyhow::Context;
use axum::{
    async_trait,
    extract::{FromRequestParts, Path, Query, State},
    http::{header, request::Parts, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{delete, get, patch, post},
    Json, Router,
};
use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, Validation};
use serde::{Deserialize, Serialize};

use crate::{
    db::{self, Account, GameDetail, GameSummary, NewUserError},
    internal_error,
    services::Refusal,
    AppState,
};

/// Name of the cookie that carries the JWT.
const COOKIE_NAME: &str = "mnemozyne_token";
/// How long a token (and its cookie) is valid; the player logs in again after that.
const TOKEN_LIFETIME_SECS: i64 = 2 * 60 * 60;
/// The longest player name, in characters.
pub const MAX_NAME_CHARS: usize = 50;
/// The longest address SMTP allows.
const MAX_EMAIL_CHARS: usize = 254;
/// Games on one page of the profile.
const GAMES_PER_PAGE: i64 = 20;
/// Cognito's password policy asks for the same length (`infra/envs/test/accounts.tf`).
const MIN_PASSWORD_CHARS: usize = 8;
/// Bytes of the secret generated when JWT_SECRET is unset.
const GENERATED_SECRET_LEN: usize = 32;

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/auth/register", post(register))
        .route("/api/auth/login", post(login))
        .route("/api/auth/logout", post(logout))
        .route("/api/auth/confirm", post(confirm))
        .route("/api/auth/resend-confirmation", post(resend_confirmation))
        .route("/api/auth/forgot-password", post(forgot_password))
        .route("/api/auth/reset-password", post(reset_password))
        .route("/api/me", get(me))
        .route("/api/account", delete(delete_account))
        .route("/api/account/name", patch(rename))
        .route("/api/account/password", post(change_password))
        .route("/api/profile", get(profile))
        .route("/api/games", post(start_game))
        .route("/api/games/:id", get(game))
        .route("/api/games/:id/finish", post(finish_game))
}

/// Signs and checks tokens with one HS256 secret.
pub struct Jwt {
    encoding: EncodingKey,
    decoding: DecodingKey,
    validation: Validation,
}

#[derive(Serialize, Deserialize)]
struct Claims {
    /// The user's id.
    uid: i64,
    /// Expiry, seconds since the Unix epoch.
    exp: i64,
}

impl Jwt {
    pub fn new(secret: &[u8]) -> anyhow::Result<Self> {
        let mut validation = Validation::new(Algorithm::HS256);
        // a token is dead the second it expires, like its cookie
        validation.leeway = 0;
        Ok(Jwt {
            encoding: EncodingKey::from_secret(secret).context("invalid JWT secret")?,
            decoding: DecodingKey::from_secret(secret).context("invalid JWT secret")?,
            validation,
        })
    }

    /// Signs with `secret` (JWT_SECRET), or with a random one (and a warning) when it is unset.
    pub fn from_secret(secret: Option<&str>) -> anyhow::Result<Self> {
        match secret {
            Some(secret) => Jwt::new(secret.as_bytes()).context("check JWT_SECRET"),
            None => {
                tracing::warn!(
                    "JWT_SECRET is not set — using a random secret; every login ends when the server restarts"
                );
                Jwt::new(&rand::random::<[u8; GENERATED_SECRET_LEN]>())
            }
        }
    }

    pub fn issue(&self, user_id: i64) -> anyhow::Result<String> {
        self.issue_at(user_id, chrono::Utc::now().timestamp())
    }

    fn issue_at(&self, user_id: i64, now: i64) -> anyhow::Result<String> {
        let claims = Claims { uid: user_id, exp: now + TOKEN_LIFETIME_SECS };
        jsonwebtoken::encode(&Header::new(Algorithm::HS256), &claims, &self.encoding).context("cannot sign token")
    }

    /// The user id in a valid, unexpired token.
    pub fn verify(&self, token: &str) -> Option<i64> {
        jsonwebtoken::decode::<Claims>(token, &self.decoding, &self.validation).ok().map(|t| t.claims.uid)
    }
}

/// The attributes of the token cookie; `secure` (COOKIE_SECURE) keeps the browser from sending it over plain HTTP.
fn cookie_attributes(secure: bool) -> &'static str {
    if secure { "HttpOnly; SameSite=Strict; Path=/; Secure" } else { "HttpOnly; SameSite=Strict; Path=/" }
}

/// `Set-Cookie` value that stores `token` for the token's lifetime.
fn session_cookie(token: &str, secure: bool) -> String {
    format!("{COOKIE_NAME}={token}; {}; Max-Age={TOKEN_LIFETIME_SECS}", cookie_attributes(secure))
}

/// `Set-Cookie` value that makes the browser drop the token.
fn cleared_cookie(secure: bool) -> String {
    format!("{COOKIE_NAME}=; {}; Max-Age=0", cookie_attributes(secure))
}

/// The non-empty value of the cookie `name` from the request's `Cookie` header(s).
pub fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(n, _)| *n == name)
        .map(|(_, value)| value)
        .filter(|value| !value.is_empty())
}

/// The token from the request's `Cookie` header(s), if there is one.
fn token_from_cookies(headers: &HeaderMap) -> Option<&str> {
    cookie(headers, COOKIE_NAME)
}

/// The logged-in user's id. Rejects with 401 when the cookie is missing, invalid or expired.
/// Use `Option<AuthUser>` where logging in is optional.
pub struct AuthUser(pub i64);

#[async_trait]
impl FromRequestParts<Arc<AppState>> for AuthUser {
    type Rejection = StatusCode;

    async fn from_request_parts(parts: &mut Parts, state: &Arc<AppState>) -> Result<Self, StatusCode> {
        token_from_cookies(&parts.headers).and_then(|t| state.jwt.verify(t)).map(AuthUser).ok_or(StatusCode::UNAUTHORIZED)
    }
}

#[derive(Deserialize)]
struct Registration {
    email: String,
    name: String,
    password: String,
}

#[derive(Deserialize)]
struct Credentials {
    email: String,
    password: String,
}

/// The code from the confirmation mail, with the login it unlocks.
#[derive(Deserialize)]
struct Confirmation {
    email: String,
    password: String,
    code: String,
}

#[derive(Deserialize)]
struct EmailOnly {
    email: String,
}

#[derive(Deserialize)]
struct PasswordReset {
    email: String,
    /// From the reset mail.
    code: String,
    password: String,
}

#[derive(Deserialize)]
struct NewName {
    name: String,
}

#[derive(Deserialize)]
struct PasswordChange {
    current: String,
    #[serde(rename = "new")]
    new_password: String,
}

#[derive(Deserialize)]
struct Deletion {
    /// The player's name, typed again to confirm.
    confirm_name: String,
}

/// Body of an error the frontend tells apart from others of the same status (`name_taken`, `wrong_password`…).
#[derive(Serialize)]
struct ErrorCode {
    error: &'static str,
}

fn error_code(status: StatusCode, error: &'static str) -> Response {
    (status, Json(ErrorCode { error })).into_response()
}

#[derive(Serialize)]
struct NameResponse {
    name: String,
}

#[derive(Serialize)]
struct GameCreated {
    id: i64,
}

/// Query string of `GET /api/profile`.
#[derive(Deserialize)]
struct ProfileQuery {
    /// 1-based; the first page when missing.
    page: Option<i64>,
}

#[derive(Serialize)]
struct Profile {
    name: String,
    /// One page of the player's games, newest first.
    games: Vec<GameSummary>,
    per_page: i64,
    /// All the player's games, not only this page's.
    game_count: i64,
    /// Correct answers in all the player's games.
    correct_total: i64,
}

/// `Set-Cookie` value that logs in `user_id`.
pub fn session_cookie_for(state: &AppState, user_id: i64) -> anyhow::Result<String> {
    Ok(session_cookie(&state.jwt.issue(user_id)?, state.cookie_secure))
}

/// Status, the cookie for `user_id` and `{name}`.
fn logged_in(
    status: StatusCode,
    state: &AppState,
    user_id: i64,
    name: String,
) -> Result<impl IntoResponse, StatusCode> {
    let cookie = session_cookie_for(state, user_id).map_err(|e| {
        tracing::error!("{e:#}");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    Ok((status, [(header::SET_COOKIE, cookie)], Json(NameResponse { name })))
}

/// A format check only (is it shaped like an address?), not a test that the mailbox exists:
/// at most `MAX_EMAIL_CHARS`, exactly one `@` with something on both sides, and a dot after the `@`.
fn plausible_email(email: &str) -> bool {
    match email.split_once('@') {
        Some((local, domain)) => {
            email.chars().count() <= MAX_EMAIL_CHARS
                && !local.is_empty()
                && !domain.is_empty()
                && !domain.contains('@')
                && domain.contains('.')
        }
        None => false,
    }
}

/// A player name (already trimmed) is 1 to `MAX_NAME_CHARS` characters long.
pub fn valid_name(name: &str) -> bool {
    (1..=MAX_NAME_CHARS).contains(&name.chars().count())
}

/// A new password has at least `MIN_PASSWORD_CHARS` characters (not bytes), at least one letter (any alphabet, so
/// `ą` counts) and at least one digit 0–9. Stored passwords that predate the rule keep working.
fn valid_password(password: &str) -> bool {
    password.chars().count() >= MIN_PASSWORD_CHARS
        && password.chars().any(char::is_alphabetic)
        && password.chars().any(|c| c.is_ascii_digit())
}

/// 400 `{"error": "weak_password"}` for a new password that breaks `valid_password`.
fn weak_password() -> Response {
    error_code(StatusCode::BAD_REQUEST, "weak_password")
}

/// The response for a refusal of the account service.
fn refused(refusal: Refusal) -> Response {
    match refusal {
        Refusal::WeakPassword => weak_password(),
        Refusal::EmailTaken => error_code(StatusCode::CONFLICT, "email_taken"),
        Refusal::NotConfirmed => error_code(StatusCode::FORBIDDEN, "email_not_confirmed"),
        Refusal::InvalidCode => error_code(StatusCode::BAD_REQUEST, "invalid_code"),
        Refusal::WrongCredentials => StatusCode::UNAUTHORIZED.into_response(),
    }
}

/// Logs a failure of the account service and turns it into 503: the service is down, not the app.
fn accounts_down(e: anyhow::Error) -> StatusCode {
    tracing::error!("account service failed: {e:#}");
    StatusCode::SERVICE_UNAVAILABLE
}

/// `204` once the account exists and its confirmation code is on its way (the player is not logged in yet); 400 for
/// an implausible e-mail or an empty or too long name, 400 `{"error": "weak_password"}` for a password that breaks
/// `valid_password`, 409 `{"error": "email_taken" | "name_taken"}` when another account has the e-mail or the name.
async fn register(State(state): State<Arc<AppState>>, Json(r): Json<Registration>) -> Result<Response, StatusCode> {
    let email = r.email.trim().to_string();
    let name = r.name.trim().to_string();
    if !plausible_email(&email) || !valid_name(&name) {
        return Err(StatusCode::BAD_REQUEST);
    }
    if !valid_password(&r.password) {
        return Ok(weak_password());
    }
    // checked first, so a taken name doesn't leave an account behind in the service
    if db::name_taken(&state.db, &name).await.map_err(internal_error)? {
        return Ok(error_code(StatusCode::CONFLICT, "name_taken"));
    }
    let account = match state.accounts.sign_up(&email, &r.password).await.map_err(accounts_down)? {
        Ok(account) => account,
        Err(refusal) => return Ok(refused(refusal)),
    };
    let taken = match db::create_user(&state.db, &account, &email, &name).await {
        Ok(_) => return Ok(StatusCode::NO_CONTENT.into_response()),
        Err(NewUserError::NameTaken) => "name_taken",
        Err(NewUserError::EmailTaken) => "email_taken",
        Err(NewUserError::Db(e)) => return Err(internal_error(e)),
    };
    // another registration took the name meanwhile (or a player has the e-mail with another account): undo the account
    state.accounts.delete(&account).await.map_err(accounts_down)?;
    Ok(error_code(StatusCode::CONFLICT, taken))
}

/// Logs in through the account service: `200 {name}` with the login cookie, or the refusal as in `refused`.
async fn log_in(state: &AppState, email: &str, password: &str) -> Result<Response, StatusCode> {
    let account = match state.accounts.log_in(email, password).await.map_err(accounts_down)? {
        Ok(account) => account,
        Err(refusal) => return Ok(refused(refusal)),
    };
    let Some(player) = db::player(&state.db, &account).await.map_err(internal_error)? else {
        tracing::error!("account {account} has no player");
        return Err(StatusCode::INTERNAL_SERVER_ERROR);
    };
    Ok(logged_in(StatusCode::OK, state, player.id, player.name)?.into_response())
}

/// `200 {name}` with the login cookie; the same 401 for an unknown e-mail and a wrong password, and 403
/// `{"error": "email_not_confirmed"}` for the right password of an account whose address isn't confirmed yet.
async fn login(State(state): State<Arc<AppState>>, Json(c): Json<Credentials>) -> Result<Response, StatusCode> {
    log_in(&state, c.email.trim(), &c.password).await
}

/// Confirms the address with the mailed code and logs in: `200 {name}` with the login cookie; 400
/// `{"error": "invalid_code"}` for a wrong or expired code, then as in `login`.
async fn confirm(State(state): State<Arc<AppState>>, Json(c): Json<Confirmation>) -> Result<Response, StatusCode> {
    let email = c.email.trim();
    if let Err(refusal) = state.accounts.confirm(email, c.code.trim()).await.map_err(accounts_down)? {
        return Ok(refused(refusal));
    }
    log_in(&state, email, &c.password).await
}

/// Always `204`, so it doesn't tell which e-mails have accounts; the service mails a new code to an unconfirmed
/// account, and limits how often.
async fn resend_confirmation(
    State(state): State<Arc<AppState>>,
    Json(e): Json<EmailOnly>,
) -> Result<StatusCode, StatusCode> {
    state.accounts.resend_code(e.email.trim()).await.map_err(accounts_down)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Always `204`, so it doesn't tell which e-mails have accounts; the service mails a reset code to an account, and
/// limits how often.
async fn forgot_password(State(state): State<Arc<AppState>>, Json(e): Json<EmailOnly>) -> Result<StatusCode, StatusCode> {
    state.accounts.forgot_password(e.email.trim()).await.map_err(accounts_down)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Sets the new password with the mailed code (which also confirms the address) and logs in: `200 {name}` with the
/// login cookie; 400 `{"error": "invalid_code"}` for a wrong, expired or used code, 400 `{"error": "weak_password"}`
/// for a password that breaks `valid_password`.
async fn reset_password(State(state): State<Arc<AppState>>, Json(r): Json<PasswordReset>) -> Result<Response, StatusCode> {
    if !valid_password(&r.password) {
        return Ok(weak_password());
    }
    let email = r.email.trim();
    if let Err(refusal) = state.accounts.reset_password(email, r.code.trim(), &r.password).await.map_err(accounts_down)? {
        return Ok(refused(refusal));
    }
    log_in(&state, email, &r.password).await
}

async fn logout(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    (StatusCode::NO_CONTENT, [(header::SET_COOKIE, cleared_cookie(state.cookie_secure))])
}

/// The user's name; 401 if the token names a user that no longer exists.
async fn user_name(state: &AppState, user_id: i64) -> Result<String, StatusCode> {
    db::user_name(&state.db, user_id).await.map_err(internal_error)?.ok_or(StatusCode::UNAUTHORIZED)
}

/// `{name, email, google}`; 401 if the token names a user that no longer exists.
async fn me(State(state): State<Arc<AppState>>, AuthUser(user_id): AuthUser) -> Result<Json<Account>, StatusCode> {
    db::account(&state.db, user_id).await.map_err(internal_error)?.map(Json).ok_or(StatusCode::UNAUTHORIZED)
}

/// `200 {name}`; 400 for an empty or too long name, 409 `{"error": "name_taken"}` when another player has it.
async fn rename(
    State(state): State<Arc<AppState>>,
    AuthUser(user_id): AuthUser,
    Json(n): Json<NewName>,
) -> Result<Response, StatusCode> {
    let name = n.name.trim().to_string();
    if !valid_name(&name) {
        return Err(StatusCode::BAD_REQUEST);
    }
    match db::rename_user(&state.db, user_id, &name).await {
        Ok(true) => Ok(Json(NameResponse { name }).into_response()),
        Ok(false) => Err(StatusCode::UNAUTHORIZED),
        Err(NewUserError::NameTaken) => Ok(error_code(StatusCode::CONFLICT, "name_taken")),
        Err(NewUserError::EmailTaken) => {
            tracing::warn!("renaming user {user_id} broke the e-mail index");
            Err(StatusCode::INTERNAL_SERVER_ERROR)
        }
        Err(NewUserError::Db(e)) => Err(internal_error(e)),
    }
}

/// `204`; 400 `{"error": "weak_password"}` for a new password that breaks `valid_password`,
/// 401 `{"error": "wrong_password"}` when the current one is wrong.
async fn change_password(
    State(state): State<Arc<AppState>>,
    AuthUser(user_id): AuthUser,
    Json(p): Json<PasswordChange>,
) -> Result<Response, StatusCode> {
    if !valid_password(&p.new_password) {
        return Ok(weak_password());
    }
    let account = db::account(&state.db, user_id).await.map_err(internal_error)?.ok_or(StatusCode::UNAUTHORIZED)?;
    let changed = state.accounts.change_password(&account.email, &p.current, &p.new_password).await;
    Ok(match changed.map_err(accounts_down)? {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(Refusal::WrongCredentials) => error_code(StatusCode::UNAUTHORIZED, "wrong_password"),
        Err(refusal) => refused(refusal),
    })
}

/// `204`, deleting the player with their games and answers and dropping the login cookie; 400 when
/// `confirm_name` is not their player name (ignoring case).
async fn delete_account(
    State(state): State<Arc<AppState>>,
    AuthUser(user_id): AuthUser,
    Json(d): Json<Deletion>,
) -> Result<impl IntoResponse, StatusCode> {
    let account = db::account_to_delete(&state.db, user_id, d.confirm_name.trim()).await.map_err(internal_error)?;
    let Some(account) = account else { return Err(StatusCode::BAD_REQUEST) };
    // the account first: a player left without one could never log in again, while the reverse could register anew
    state.accounts.delete(&account).await.map_err(accounts_down)?;
    db::delete_user(&state.db, user_id).await.map_err(internal_error)?;
    Ok((StatusCode::NO_CONTENT, [(header::SET_COOKIE, cleared_cookie(state.cookie_secure))]))
}

async fn profile(
    State(state): State<Arc<AppState>>,
    AuthUser(user_id): AuthUser,
    Query(q): Query<ProfileQuery>,
) -> Result<Json<Profile>, StatusCode> {
    let name = user_name(&state, user_id).await?;
    let offset = (q.page.unwrap_or(1).max(1) - 1).saturating_mul(GAMES_PER_PAGE);
    let games = db::list_games(&state.db, user_id, Some(GAMES_PER_PAGE), offset).await.map_err(internal_error)?;
    let (game_count, correct_total) = db::game_totals(&state.db, user_id).await.map_err(internal_error)?;
    Ok(Json(Profile { name, games, per_page: GAMES_PER_PAGE, game_count, correct_total }))
}

async fn start_game(
    State(state): State<Arc<AppState>>,
    AuthUser(user_id): AuthUser,
) -> Result<(StatusCode, Json<GameCreated>), StatusCode> {
    let id = db::create_game(&state.db, user_id).await.map_err(internal_error)?;
    Ok((StatusCode::CREATED, Json(GameCreated { id })))
}

/// 204 also when the game was already finished (its finish time stays).
async fn finish_game(
    State(state): State<Arc<AppState>>,
    AuthUser(user_id): AuthUser,
    Path(game_id): Path<i64>,
) -> Result<StatusCode, StatusCode> {
    let found = db::finish_game(&state.db, user_id, game_id).await.map_err(internal_error)?;
    Ok(if found { StatusCode::NO_CONTENT } else { StatusCode::NOT_FOUND })
}

async fn game(
    State(state): State<Arc<AppState>>,
    AuthUser(user_id): AuthUser,
    Path(game_id): Path<i64>,
) -> Result<Json<GameDetail>, StatusCode> {
    let detail = db::game_detail(&state.db, user_id, game_id).await.map_err(internal_error)?;
    detail.map(Json).ok_or(StatusCode::NOT_FOUND)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{accounts::MemoryAccounts, services::Accounts, tests::test_state_with_accounts};

    fn jwt(secret: &str) -> Jwt {
        Jwt::new(secret.as_bytes()).unwrap()
    }

    #[test]
    fn a_token_round_trips_to_its_user_id() {
        let jwt = jwt("secret");
        let token = jwt.issue(42).unwrap();
        assert_eq!(jwt.verify(&token), Some(42));
        assert_eq!(jwt.verify("not a token"), None);
    }

    #[test]
    fn an_expired_token_is_rejected() {
        let jwt = jwt("secret");
        let now = chrono::Utc::now().timestamp();
        assert_eq!(jwt.verify(&jwt.issue_at(42, now - TOKEN_LIFETIME_SECS - 1).unwrap()), None);
        assert_eq!(jwt.verify(&jwt.issue_at(42, now - TOKEN_LIFETIME_SECS + 60).unwrap()), Some(42));
    }

    #[test]
    fn a_token_signed_with_another_secret_is_rejected() {
        let token = jwt("other secret").issue(42).unwrap();
        assert_eq!(jwt("secret").verify(&token), None);
    }

    fn cookies(values: &[&str]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for v in values {
            headers.append(header::COOKIE, v.parse().unwrap());
        }
        headers
    }

    #[test]
    fn the_token_is_found_among_several_cookies() {
        assert_eq!(token_from_cookies(&cookies(&["a=1; mnemozyne_token=abc.def; b=2"])), Some("abc.def"));
        assert_eq!(token_from_cookies(&cookies(&["a=1", "mnemozyne_token=xyz"])), Some("xyz"));
        assert_eq!(token_from_cookies(&cookies(&["xmnemozyne_token=abc; mnemozyne_token_old=def"])), None);
        assert_eq!(token_from_cookies(&cookies(&["mnemozyne_token="])), None);
        assert_eq!(token_from_cookies(&HeaderMap::new()), None);
    }

    #[test]
    fn only_address_shaped_emails_are_plausible() {
        assert!(plausible_email("ala@example.com"));
        assert!(plausible_email("Ala.Nowak+quiz@poczta.example.pl"));
        assert!(plausible_email(&format!("{}@example.com", "a".repeat(242))));
        assert!(!plausible_email(&format!("{}@example.com", "a".repeat(243))));
        for bad in ["", "ala", "ala@", "@example.com", "ala@localhost", "ala@@example.com", "a@b@example.com"] {
            assert!(!plausible_email(bad), "{bad}");
        }
    }

    #[test]
    fn a_password_has_eight_characters_with_a_letter_and_a_digit() {
        assert!(valid_password("sekret12"));
        assert!(valid_password("ąęśćżźół1"));
        assert!(valid_password("12345678ż"));
        assert!(!valid_password("sekret1"));
        assert!(!valid_password("ąęś123"), "eight bytes but six characters");
        assert!(!valid_password("sekretne"));
        assert!(!valid_password("12345678"));
        assert!(!valid_password("!@#$%^&*1"));
    }

    #[test]
    fn a_name_has_one_to_fifty_characters() {
        assert!(valid_name("A"));
        assert!(valid_name(&"ż".repeat(MAX_NAME_CHARS)));
        assert!(!valid_name(""));
        assert!(!valid_name(&"a".repeat(MAX_NAME_CHARS + 1)));
    }

    /// The status of a handler's response and the `error` code in its body, if any.
    async fn status_and_code(response: Result<Response, StatusCode>) -> (StatusCode, Option<String>) {
        let response = response.unwrap_or_else(IntoResponse::into_response);
        let status = response.status();
        let body = axum::body::to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let body: Option<serde_json::Value> = serde_json::from_slice(&body).ok();
        (status, body.and_then(|v| v["error"].as_str().map(str::to_string)))
    }

    const EMAIL: &str = "ala@example.com";

    fn registration(name: &str, password: &str) -> Json<Registration> {
        Json(Registration { email: EMAIL.into(), name: name.into(), password: password.into() })
    }

    fn confirmation(code: &str) -> Json<Confirmation> {
        Json(Confirmation { email: EMAIL.into(), password: "sekret12".into(), code: code.into() })
    }

    fn sets_the_login_cookie(response: &Response) -> bool {
        response.headers().get(header::SET_COOKIE).is_some_and(|c| c.to_str().unwrap().starts_with("mnemozyne_token="))
    }

    #[sqlx::test]
    async fn a_new_player_logs_in_once_the_mailed_code_confirms_the_address(pool: sqlx::PgPool) {
        let accounts = MemoryAccounts::default();
        let state = test_state_with_accounts(pool.clone(), accounts.clone());

        let registered = register(State(state.clone()), registration("Ala", "sekret12")).await;
        assert_eq!(status_and_code(registered).await, (StatusCode::NO_CONTENT, None));
        let early = login(State(state.clone()), Json(Credentials { email: EMAIL.into(), password: "sekret12".into() }));
        assert_eq!(status_and_code(early.await).await, (StatusCode::FORBIDDEN, Some("email_not_confirmed".into())));
        let wrong = confirm(State(state.clone()), confirmation("000000x")).await;
        assert_eq!(status_and_code(wrong).await, (StatusCode::BAD_REQUEST, Some("invalid_code".into())));

        let code = accounts.code(EMAIL).unwrap();
        let confirmed = confirm(State(state.clone()), confirmation(&code)).await.unwrap();
        assert_eq!(confirmed.status(), StatusCode::OK);
        assert!(sets_the_login_cookie(&confirmed));
        let again = login(State(state.clone()), Json(Credentials { email: EMAIL.into(), password: "sekret12".into() }));
        assert!(sets_the_login_cookie(&again.await.unwrap()));
    }

    #[sqlx::test]
    async fn a_taken_name_or_e_mail_or_a_weak_password_creates_no_account(pool: sqlx::PgPool) {
        let accounts = MemoryAccounts::default();
        let state = test_state_with_accounts(pool.clone(), accounts.clone());
        db::create_user(&pool, "other", "ola@example.com", "Ola").await.unwrap();

        let weak = register(State(state.clone()), registration("Ala", "krótkie")).await;
        assert_eq!(status_and_code(weak).await, (StatusCode::BAD_REQUEST, Some("weak_password".into())));
        let name = register(State(state.clone()), registration("oLA", "sekret12")).await;
        assert_eq!(status_and_code(name).await, (StatusCode::CONFLICT, Some("name_taken".into())));
        assert_eq!(accounts.code(EMAIL), None, "no account in the service");

        register(State(state.clone()), registration("Ala", "sekret12")).await.unwrap();
        let email = register(State(state.clone()), registration("Ala2", "sekret12")).await;
        assert_eq!(status_and_code(email).await, (StatusCode::CONFLICT, Some("email_taken".into())));
    }

    #[sqlx::test]
    async fn a_reset_code_sets_the_password_and_logs_in(pool: sqlx::PgPool) {
        let accounts = MemoryAccounts::default();
        let state = test_state_with_accounts(pool.clone(), accounts.clone());
        register(State(state.clone()), registration("Ala", "sekret12")).await.unwrap();
        accounts.confirm(EMAIL, &accounts.code(EMAIL).unwrap()).await.unwrap().unwrap();
        forgot_password(State(state.clone()), Json(EmailOnly { email: EMAIL.into() })).await.unwrap();
        let code = accounts.code(EMAIL).unwrap();
        let reset = |code: &str, password: &str| {
            Json(PasswordReset { email: EMAIL.into(), code: code.into(), password: password.into() })
        };

        let weak = reset_password(State(state.clone()), reset(&code, "krótkie")).await;
        assert_eq!(status_and_code(weak).await, (StatusCode::BAD_REQUEST, Some("weak_password".into())));
        let done = reset_password(State(state.clone()), reset(&code, "nowe hasło2")).await.unwrap();
        assert!(sets_the_login_cookie(&done));
        let reused = reset_password(State(state.clone()), reset(&code, "trzecie hasło3")).await;
        assert_eq!(status_and_code(reused).await, (StatusCode::BAD_REQUEST, Some("invalid_code".into())));
    }

    #[sqlx::test]
    async fn a_deleted_player_loses_the_account_too(pool: sqlx::PgPool) {
        let accounts = MemoryAccounts::default();
        let state = test_state_with_accounts(pool.clone(), accounts.clone());
        register(State(state.clone()), registration("Ala", "sekret12")).await.unwrap();
        accounts.confirm(EMAIL, &accounts.code(EMAIL).unwrap()).await.unwrap().unwrap();
        let id: i64 = sqlx::query_scalar("SELECT id FROM users").fetch_one(&pool).await.unwrap();

        let wrong = delete_account(State(state.clone()), AuthUser(id), Json(Deletion { confirm_name: "Ola".into() }));
        assert_eq!(wrong.await.err(), Some(StatusCode::BAD_REQUEST));
        let deleted = delete_account(State(state.clone()), AuthUser(id), Json(Deletion { confirm_name: "ala".into() }));
        assert!(deleted.await.is_ok());
        assert!(!db::name_taken(&pool, "Ala").await.unwrap());
        assert_eq!(accounts.log_in(EMAIL, "sekret12").await.unwrap(), Err(Refusal::WrongCredentials));
    }

    #[test]
    fn cookies_are_http_only_strict_and_expire_with_the_token() {
        assert_eq!(
            session_cookie("t.o.k", false),
            "mnemozyne_token=t.o.k; HttpOnly; SameSite=Strict; Path=/; Max-Age=7200"
        );
        assert_eq!(cleared_cookie(false), "mnemozyne_token=; HttpOnly; SameSite=Strict; Path=/; Max-Age=0");
    }

    #[test]
    fn secure_cookies_are_never_sent_over_plain_http() {
        assert_eq!(
            session_cookie("t.o.k", true),
            "mnemozyne_token=t.o.k; HttpOnly; SameSite=Strict; Path=/; Secure; Max-Age=7200"
        );
        assert_eq!(cleared_cookie(true), "mnemozyne_token=; HttpOnly; SameSite=Strict; Path=/; Secure; Max-Age=0");
    }
}
