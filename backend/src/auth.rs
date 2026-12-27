//! Accounts and saved games: JWT in a cookie, password hashing, the user extractor and the
//! e-mail confirmation, password reset, `/api/auth/*`, `/api/me`, `/api/account*`, `/api/profile` and `/api/games*` routes.

use std::{sync::Arc, sync::OnceLock};

use anyhow::{anyhow, Context};
use argon2::{
    password_hash::{phc::PasswordHash, PasswordHasher, PasswordVerifier},
    Argon2,
};
use axum::{
    async_trait,
    extract::{FromRequestParts, Path, State},
    http::{header, request::Parts, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{delete, get, patch, post},
    Json, Router,
};
use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, Validation};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use tracing::Instrument;

use crate::{
    db::{self, Account, GameDetail, GameSummary, NewUserError, Recipient, UserLogin},
    internal_error,
    mail::{self, Mail},
    AppState,
};

/// Name of the cookie that carries the JWT.
const COOKIE_NAME: &str = "mnemozyne_token";
/// How long a token (and its cookie) is valid; the player logs in again after that.
const TOKEN_LIFETIME_SECS: i64 = 2 * 60 * 60;
const MAX_NAME_CHARS: usize = 50;
/// The longest address SMTP allows.
const MAX_EMAIL_CHARS: usize = 254;
const MIN_PASSWORD_CHARS: usize = 8;
/// How long the link in a confirmation mail works.
const CONFIRMATION_LIFETIME_SECS: i64 = 24 * 60 * 60;
/// How long the link in a password reset mail works.
const RESET_LIFETIME_SECS: i64 = 60 * 60;
/// The shortest time between two mails to one account, so nobody can flood a mailbox through the app. The login
/// page names it (`MAIL_GAP_MINUTES` in `LoginPage.tsx`); change both together.
const MAIL_GAP_SECS: i64 = 5 * 60;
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

/// The token in a confirmation link. Its field differs from `Claims`, so it can't be used as a login token.
#[derive(Serialize, Deserialize)]
struct ConfirmationClaims {
    /// The id of the user whose address it confirms.
    confirm: i64,
    exp: i64,
}

/// The token in a password reset link. `salt` is the salt of the password hash it was made for: a new password gets
/// a new salt, so the link stops working once it is used or the password changes another way. Unlike the hash
/// itself, the salt tells nothing about the password.
#[derive(Serialize, Deserialize)]
struct ResetClaims {
    /// The id of the user whose password it resets.
    reset: i64,
    salt: String,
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
        self.sign(&Claims { uid: user_id, exp: now + TOKEN_LIFETIME_SECS })
    }

    /// The user id in a valid, unexpired token.
    pub fn verify(&self, token: &str) -> Option<i64> {
        self.check::<Claims>(token).map(|c| c.uid)
    }

    /// A token carrying `claims`, which must have an `exp`. Different kinds of token use claim structs with
    /// different required fields, so one kind never decodes as another.
    pub fn sign<T: Serialize>(&self, claims: &T) -> anyhow::Result<String> {
        jsonwebtoken::encode(&Header::new(Algorithm::HS256), claims, &self.encoding).context("cannot sign token")
    }

    /// The claims of a valid, unexpired token of this kind.
    pub fn check<T: DeserializeOwned>(&self, token: &str) -> Option<T> {
        jsonwebtoken::decode::<T>(token, &self.decoding, &self.validation).ok().map(|t| t.claims)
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
fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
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

/// PHC string of `password` with a random salt.
fn hash_password(password: &str) -> anyhow::Result<String> {
    Ok(Argon2::default().hash_password(password.as_bytes()).map_err(|e| anyhow!("cannot hash password: {e}"))?.to_string())
}

/// False also when `hash` is not a valid PHC string.
fn verify_password(password: &str, hash: &str) -> bool {
    PasswordHash::new(hash).is_ok_and(|h| Argon2::default().verify_password(password.as_bytes(), &h).is_ok())
}

/// The salt of a PHC string; `None` when it is not one.
fn hash_salt(hash: &str) -> Option<String> {
    PasswordHash::new(hash).ok()?.salt.map(|salt| salt.to_string())
}

/// A hash checked when the e-mail is unknown, so that a login takes as long as with a wrong password.
fn dummy_hash() -> &'static str {
    static HASH: OnceLock<String> = OnceLock::new();
    HASH.get_or_init(|| hash_password("dummy password").unwrap_or_default())
}

/// Argon2 is deliberately slow; keep it off the async workers.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T, StatusCode> {
    tokio::task::spawn_blocking(f).await.map_err(|e| {
        tracing::error!("password task failed: {e}");
        StatusCode::INTERNAL_SERVER_ERROR
    })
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

#[derive(Deserialize)]
struct ConfirmationLink {
    token: String,
}

#[derive(Deserialize)]
struct EmailOnly {
    email: String,
}

#[derive(Deserialize)]
struct PasswordReset {
    token: String,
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

#[derive(Serialize)]
struct Profile {
    name: String,
    games: Vec<GameSummary>,
}

/// Status, the cookie for `user_id` and `{name}`.
fn logged_in(
    status: StatusCode,
    state: &AppState,
    user_id: i64,
    name: String,
) -> Result<impl IntoResponse, StatusCode> {
    let token = state.jwt.issue(user_id).map_err(|e| {
        tracing::error!("{e:#}");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    Ok((status, [(header::SET_COOKIE, session_cookie(&token, state.cookie_secure))], Json(NameResponse { name })))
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
fn valid_name(name: &str) -> bool {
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

/// Sends `mail` to user `user_id` without making the request wait for it; a failure is only logged, by user id rather
/// than address (the player can ask again).
fn send_in_background(state: &Arc<AppState>, user_id: i64, mail: Mail) {
    let state = state.clone();
    tokio::spawn(
        async move {
            if let Err(e) = state.mailer.send(mail).await {
                tracing::error!("cannot send mail to user {user_id}: {e:#}");
            }
        }
        .in_current_span(),
    );
}

/// The confirmation mail for `to`, with a link that works for `CONFIRMATION_LIFETIME_SECS` from `now`.
fn confirmation_mail(state: &AppState, to: &Recipient, now: i64) -> anyhow::Result<Mail> {
    let token = state.jwt.sign(&ConfirmationClaims { confirm: to.id, exp: now + CONFIRMATION_LIFETIME_SECS })?;
    Ok(mail::confirm_email(&to.email, &to.name, &format!("{}/confirm?token={token}", state.public_url)))
}

/// Signs and sends the confirmation mail to `to`.
fn send_confirmation(state: &Arc<AppState>, to: &Recipient) -> Result<(), StatusCode> {
    let mail = confirmation_mail(state, to, chrono::Utc::now().timestamp()).map_err(|e| {
        tracing::error!("{e:#}");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    send_in_background(state, to.id, mail);
    Ok(())
}

/// The reset mail for `to`, whose password hash is `hash`, with a link that works for `RESET_LIFETIME_SECS` from
/// `now`.
fn reset_mail(state: &AppState, to: &Recipient, hash: &str, now: i64) -> anyhow::Result<Mail> {
    let salt = hash_salt(hash).with_context(|| format!("user {} has no valid password hash", to.id))?;
    let token = state.jwt.sign(&ResetClaims { reset: to.id, salt, exp: now + RESET_LIFETIME_SECS })?;
    Ok(mail::reset_password(&to.email, &to.name, &format!("{}/reset-password?token={token}", state.public_url)))
}

/// `204` once the account exists and its confirmation mail is on its way (the player is not logged in yet), or
/// 409 `{"error": "email_taken" | "name_taken"}` when another account has the e-mail or the name.
fn created_user(created: Result<i64, NewUserError>, state: &Arc<AppState>, email: String, name: String) -> Response {
    match created {
        Ok(id) => match send_confirmation(state, &Recipient { id, name, email }) {
            Ok(()) => StatusCode::NO_CONTENT.into_response(),
            Err(status) => status.into_response(),
        },
        Err(NewUserError::EmailTaken) => error_code(StatusCode::CONFLICT, "email_taken"),
        Err(NewUserError::NameTaken) => error_code(StatusCode::CONFLICT, "name_taken"),
        Err(NewUserError::Db(e)) => internal_error(e).into_response(),
    }
}

/// 400 for an implausible e-mail or an empty or too long name, 400 `{"error": "weak_password"}` for a password
/// that breaks `valid_password`; 409 as in `created_user`.
async fn register(State(state): State<Arc<AppState>>, Json(r): Json<Registration>) -> Result<Response, StatusCode> {
    let email = r.email.trim().to_string();
    let name = r.name.trim().to_string();
    if !plausible_email(&email) || !valid_name(&name) {
        return Err(StatusCode::BAD_REQUEST);
    }
    if !valid_password(&r.password) {
        return Ok(weak_password());
    }
    let hash = blocking(move || hash_password(&r.password)).await?.map_err(|e| {
        tracing::error!("{e:#}");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    Ok(created_user(db::create_user(&state.db, &email, &name, &hash).await, &state, email, name))
}

/// The user to log in if the password matches, and the hash to check it against. An unknown e-mail checks the
/// dummy hash, so it takes as long as a wrong password and never matches.
fn login_target(user: Option<UserLogin>) -> (Option<UserLogin>, String) {
    match user {
        Some(user) => {
            let hash = user.password_hash.clone();
            (Some(user), hash)
        }
        None => (None, dummy_hash().to_string()),
    }
}

/// `200 {name}` with the login cookie; the same 401 for an unknown e-mail and a wrong password, and 403
/// `{"error": "email_not_confirmed"}` for the right password of an account whose address isn't confirmed yet.
async fn login(State(state): State<Arc<AppState>>, Json(c): Json<Credentials>) -> Result<Response, StatusCode> {
    let user = db::find_user_by_email(&state.db, c.email.trim()).await.map_err(internal_error)?;
    let (user, hash) = login_target(user);
    let password_ok = blocking(move || verify_password(&c.password, &hash)).await?;
    match user {
        Some(user) if password_ok && !user.confirmed => Ok(error_code(StatusCode::FORBIDDEN, "email_not_confirmed")),
        Some(user) if password_ok => Ok(logged_in(StatusCode::OK, &state, user.id, user.name)?.into_response()),
        _ => Err(StatusCode::UNAUTHORIZED),
    }
}

/// `200 {name}` with the login cookie when the link's token confirms the address; 400 `{"error": "invalid_link"}`
/// for a token that is broken or expired, 409 `{"error": "already_confirmed"}` when the address already was
/// confirmed (a link logs in only once).
async fn confirm(State(state): State<Arc<AppState>>, Json(l): Json<ConfirmationLink>) -> Result<Response, StatusCode> {
    let Some(claims) = state.jwt.check::<ConfirmationClaims>(&l.token) else {
        return Ok(error_code(StatusCode::BAD_REQUEST, "invalid_link"));
    };
    match db::confirm_email(&state.db, claims.confirm).await.map_err(internal_error)? {
        Some(name) => Ok(logged_in(StatusCode::OK, &state, claims.confirm, name)?.into_response()),
        None => Ok(error_code(StatusCode::CONFLICT, "already_confirmed")),
    }
}

/// Always `204`, so it doesn't tell which e-mails have accounts. Mails a new confirmation link only to an
/// unconfirmed account that got no mail in the last `MAIL_GAP_SECS`.
async fn resend_confirmation(
    State(state): State<Arc<AppState>>,
    Json(e): Json<EmailOnly>,
) -> Result<StatusCode, StatusCode> {
    let to = db::claim_confirmation_mail(&state.db, e.email.trim(), MAIL_GAP_SECS).await.map_err(internal_error)?;
    if let Some(to) = to {
        send_confirmation(&state, &to)?;
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Always `204`, so it doesn't tell which e-mails have accounts. Mails a link that sets a new password to an account
/// that got no mail in the last `MAIL_GAP_SECS`.
async fn forgot_password(State(state): State<Arc<AppState>>, Json(e): Json<EmailOnly>) -> Result<StatusCode, StatusCode> {
    let Some(to) = db::claim_reset_mail(&state.db, e.email.trim(), MAIL_GAP_SECS).await.map_err(internal_error)? else {
        return Ok(StatusCode::NO_CONTENT);
    };
    let Some(hash) = db::password_hash(&state.db, to.id).await.map_err(internal_error)? else {
        return Ok(StatusCode::NO_CONTENT);
    };
    let mail = reset_mail(&state, &to, &hash, chrono::Utc::now().timestamp()).map_err(|e| {
        tracing::error!("{e:#}");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    send_in_background(&state, to.id, mail);
    Ok(StatusCode::NO_CONTENT)
}

/// `200 {name}` with the login cookie once the link's token sets the new password (which also confirms the address);
/// 400 `{"error": "invalid_link"}` for a token that is broken, expired or already used, 400
/// `{"error": "weak_password"}` for a password that breaks `valid_password`.
async fn reset_password(State(state): State<Arc<AppState>>, Json(r): Json<PasswordReset>) -> Result<Response, StatusCode> {
    let Some(claims) = state.jwt.check::<ResetClaims>(&r.token) else {
        return Ok(error_code(StatusCode::BAD_REQUEST, "invalid_link"));
    };
    if !valid_password(&r.password) {
        return Ok(weak_password());
    }
    let stored = db::password_hash(&state.db, claims.reset).await.map_err(internal_error)?;
    let Some(stored) = stored.filter(|hash| hash_salt(hash).as_deref() == Some(claims.salt.as_str())) else {
        return Ok(error_code(StatusCode::BAD_REQUEST, "invalid_link"));
    };
    let hash = blocking(move || hash_password(&r.password)).await?.map_err(|e| {
        tracing::error!("{e:#}");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    match db::reset_password_hash(&state.db, claims.reset, &stored, &hash).await.map_err(internal_error)? {
        Some(name) => Ok(logged_in(StatusCode::OK, &state, claims.reset, name)?.into_response()),
        None => Ok(error_code(StatusCode::BAD_REQUEST, "invalid_link")),
    }
}

async fn logout(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    (StatusCode::NO_CONTENT, [(header::SET_COOKIE, cleared_cookie(state.cookie_secure))])
}

/// The user's name; 401 if the token names a user that no longer exists.
async fn user_name(state: &AppState, user_id: i64) -> Result<String, StatusCode> {
    db::user_name(&state.db, user_id).await.map_err(internal_error)?.ok_or(StatusCode::UNAUTHORIZED)
}

/// `{name, email}`; 401 if the token names a user that no longer exists.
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
    let stored = db::password_hash(&state.db, user_id).await.map_err(internal_error)?;
    let stored = stored.ok_or(StatusCode::UNAUTHORIZED)?;
    let hashed = blocking(move || verify_password(&p.current, &stored).then(|| hash_password(&p.new_password)));
    let Some(hash) = hashed.await? else { return Ok(error_code(StatusCode::UNAUTHORIZED, "wrong_password")) };
    let hash = hash.map_err(|e| {
        tracing::error!("{e:#}");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    let found = db::set_password_hash(&state.db, user_id, &hash).await.map_err(internal_error)?;
    Ok(if found { StatusCode::NO_CONTENT } else { StatusCode::UNAUTHORIZED }.into_response())
}

/// `204`, deleting the player with their games and answers and dropping the login cookie; 400 when
/// `confirm_name` is not their player name (ignoring case).
async fn delete_account(
    State(state): State<Arc<AppState>>,
    AuthUser(user_id): AuthUser,
    Json(d): Json<Deletion>,
) -> Result<impl IntoResponse, StatusCode> {
    let deleted = db::delete_user(&state.db, user_id, d.confirm_name.trim()).await.map_err(internal_error)?;
    if !deleted {
        return Err(StatusCode::BAD_REQUEST);
    }
    Ok((StatusCode::NO_CONTENT, [(header::SET_COOKIE, cleared_cookie(state.cookie_secure))]))
}

async fn profile(State(state): State<Arc<AppState>>, AuthUser(user_id): AuthUser) -> Result<Json<Profile>, StatusCode> {
    let name = user_name(&state, user_id).await?;
    let games = db::list_games(&state.db, user_id).await.map_err(internal_error)?;
    Ok(Json(Profile { name, games }))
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
    fn a_password_verifies_only_against_its_own_hash() {
        let hash = hash_password("tajne hasło").unwrap();
        assert!(hash.starts_with("$argon2id$"), "{hash}");
        assert!(verify_password("tajne hasło", &hash));
        assert!(!verify_password("tajne haslo", &hash));
        assert!(!verify_password("tajne hasło", "not a hash"));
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
    fn an_unknown_email_is_checked_against_the_dummy_hash() {
        let (user, hash) = login_target(None);
        assert!(user.is_none());
        assert_eq!(hash, dummy_hash());
        let ala = UserLogin { id: 7, name: "Ala".into(), password_hash: "h".into(), confirmed: true };
        let (user, hash) = login_target(Some(ala));
        assert_eq!((user.map(|u| u.id), hash.as_str()), (Some(7), "h"));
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

    #[derive(Serialize, Deserialize)]
    struct OtherClaims {
        email: String,
        exp: i64,
    }

    #[test]
    fn one_kind_of_token_never_passes_as_another() {
        let jwt = jwt("secret");
        let exp = chrono::Utc::now().timestamp() + 60;
        let other = jwt.sign(&OtherClaims { email: "ala@example.com".into(), exp }).unwrap();
        assert_eq!(jwt.verify(&other), None);
        assert_eq!(jwt.check::<OtherClaims>(&other).map(|c| c.email).as_deref(), Some("ala@example.com"));
        assert!(jwt.check::<OtherClaims>(&jwt.issue(42).unwrap()).is_none());
    }

    #[test]
    fn a_confirmation_token_never_passes_as_a_login_token_or_the_reverse() {
        let jwt = jwt("secret");
        let exp = chrono::Utc::now().timestamp() + 60;
        let confirmation = jwt.sign(&ConfirmationClaims { confirm: 42, exp }).unwrap();
        assert_eq!(jwt.verify(&confirmation), None);
        assert_eq!(jwt.check::<ConfirmationClaims>(&confirmation).map(|c| c.confirm), Some(42));
        assert!(jwt.check::<ConfirmationClaims>(&jwt.issue(42).unwrap()).is_none());
    }

    #[test]
    fn a_new_hash_of_the_same_password_has_another_salt() {
        let hash = hash_password("sekret12").unwrap();
        let salt = hash_salt(&hash).unwrap();
        assert!(hash.contains(&format!("${salt}$")), "{hash}");
        assert_ne!(hash_salt(&hash_password("sekret12").unwrap()), Some(salt));
        assert_eq!(hash_salt("not a hash"), None);
    }

    #[test]
    fn a_reset_token_passes_as_no_other_kind() {
        let jwt = jwt("secret");
        let exp = chrono::Utc::now().timestamp() + 60;
        let reset = jwt.sign(&ResetClaims { reset: 42, salt: "s".into(), exp }).unwrap();
        assert_eq!(jwt.verify(&reset), None);
        assert!(jwt.check::<ConfirmationClaims>(&reset).is_none());
        assert_eq!(jwt.check::<ResetClaims>(&reset).map(|c| c.reset), Some(42));
        assert!(jwt.check::<ResetClaims>(&jwt.sign(&ConfirmationClaims { confirm: 42, exp }).unwrap()).is_none());
    }

    /// The status of a handler's response and the `error` code in its body, if any.
    async fn status_and_code(response: Result<Response, StatusCode>) -> (StatusCode, Option<String>) {
        let response = response.unwrap_or_else(IntoResponse::into_response);
        let status = response.status();
        let body = axum::body::to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let body: Option<serde_json::Value> = serde_json::from_slice(&body).ok();
        (status, body.and_then(|v| v["error"].as_str().map(str::to_string)))
    }

    /// An unconfirmed account with the password `password`, and its id.
    async fn new_user(pool: &sqlx::PgPool, password: &str) -> i64 {
        db::create_user(pool, "ala@example.com", "Ala", &hash_password(password).unwrap()).await.ok().unwrap()
    }

    fn confirmation_link(state: &AppState, user_id: i64, exp: i64) -> Json<ConfirmationLink> {
        Json(ConfirmationLink { token: state.jwt.sign(&ConfirmationClaims { confirm: user_id, exp }).unwrap() })
    }

    #[sqlx::test]
    async fn a_confirmation_link_logs_in_once(pool: sqlx::PgPool) {
        let state = crate::tests::test_state(pool.clone());
        let id = new_user(&pool, "sekret12").await;
        let exp = chrono::Utc::now().timestamp() + 60;

        let response = confirm(State(state.clone()), confirmation_link(&state, id, exp)).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert!(response.headers()[header::SET_COOKIE].to_str().unwrap().starts_with("mnemozyne_token="));
        assert!(db::find_user_by_email(&pool, "ala@example.com").await.unwrap().unwrap().confirmed);

        let again = confirm(State(state.clone()), confirmation_link(&state, id, exp)).await;
        assert_eq!(status_and_code(again).await, (StatusCode::CONFLICT, Some("already_confirmed".into())));
    }

    #[sqlx::test]
    async fn a_broken_expired_or_foreign_confirmation_link_is_invalid(pool: sqlx::PgPool) {
        let state = crate::tests::test_state(pool.clone());
        let id = new_user(&pool, "sekret12").await;
        let now = chrono::Utc::now().timestamp();
        let invalid = (StatusCode::BAD_REQUEST, Some("invalid_link".to_string()));

        let expired = confirm(State(state.clone()), confirmation_link(&state, id, now - 120)).await;
        assert_eq!(status_and_code(expired).await, invalid);
        let broken = confirm(State(state.clone()), Json(ConfirmationLink { token: "not a token".into() })).await;
        assert_eq!(status_and_code(broken).await, invalid);
        let login_token = Json(ConfirmationLink { token: state.jwt.issue(id).unwrap() });
        assert_eq!(status_and_code(confirm(State(state.clone()), login_token).await).await, invalid);
        assert!(!db::find_user_by_email(&pool, "ala@example.com").await.unwrap().unwrap().confirmed);
    }

    /// A reset link for the account's current password hash.
    async fn reset_link(state: &AppState, user_id: i64, exp: i64, password: &str) -> Json<PasswordReset> {
        let hash = db::password_hash(&state.db, user_id).await.unwrap().unwrap();
        let token = state.jwt.sign(&ResetClaims { reset: user_id, salt: hash_salt(&hash).unwrap(), exp }).unwrap();
        Json(PasswordReset { token, password: password.into() })
    }

    #[sqlx::test]
    async fn a_reset_link_sets_the_password_confirms_the_address_and_works_once(pool: sqlx::PgPool) {
        let state = crate::tests::test_state(pool.clone());
        let id = new_user(&pool, "stare hasło1").await;
        let exp = chrono::Utc::now().timestamp() + 60;
        let link = reset_link(&state, id, exp, "nowe hasło2").await;
        let token = link.token.clone();

        let response = reset_password(State(state.clone()), link).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert!(response.headers()[header::SET_COOKIE].to_str().unwrap().starts_with("mnemozyne_token="));
        let user = db::find_user_by_email(&pool, "ala@example.com").await.unwrap().unwrap();
        assert!(user.confirmed);
        assert!(verify_password("nowe hasło2", &user.password_hash));

        let reused = Json(PasswordReset { token, password: "trzecie hasło3".into() });
        let reused = reset_password(State(state.clone()), reused).await;
        assert_eq!(status_and_code(reused).await, (StatusCode::BAD_REQUEST, Some("invalid_link".into())));
        let user = db::find_user_by_email(&pool, "ala@example.com").await.unwrap().unwrap();
        assert!(verify_password("nowe hasło2", &user.password_hash));
    }

    #[sqlx::test]
    async fn a_reset_link_rejects_a_weak_password_and_dies_when_expired(pool: sqlx::PgPool) {
        let state = crate::tests::test_state(pool.clone());
        let id = new_user(&pool, "stare hasło1").await;
        let now = chrono::Utc::now().timestamp();

        let weak = reset_password(State(state.clone()), reset_link(&state, id, now + 60, "krótkie").await).await;
        assert_eq!(status_and_code(weak).await, (StatusCode::BAD_REQUEST, Some("weak_password".into())));
        let expired = reset_link(&state, id, now - 120, "nowe hasło2").await;
        let expired = reset_password(State(state.clone()), expired).await;
        assert_eq!(status_and_code(expired).await, (StatusCode::BAD_REQUEST, Some("invalid_link".into())));
        let user = db::find_user_by_email(&pool, "ala@example.com").await.unwrap().unwrap();
        assert!(verify_password("stare hasło1", &user.password_hash));
        assert!(!user.confirmed);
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
