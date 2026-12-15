//! Accounts and saved games: JWT in a cookie, password hashing, the user extractor and the
//! `/api/auth/*`, `/api/me`, `/api/account*`, `/api/profile` and `/api/games*` routes. Signing in with Google
//! (and linking it to an account) is in `google.rs`.

use std::{env, sync::Arc, sync::OnceLock};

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

use crate::{
    db::{self, Account, GameDetail, GameSummary, NewUserError, UserLogin},
    internal_error, AppState,
};

/// Name of the cookie that carries the JWT.
const COOKIE_NAME: &str = "mnemozyne_token";
/// How long a token (and its cookie) is valid; the player logs in again after that.
const TOKEN_LIFETIME_SECS: i64 = 2 * 60 * 60;
const MAX_NAME_CHARS: usize = 50;
/// The longest address SMTP allows.
const MAX_EMAIL_CHARS: usize = 254;
const MIN_PASSWORD_CHARS: usize = 6;
/// Bytes of the secret generated when JWT_SECRET is unset.
const GENERATED_SECRET_LEN: usize = 32;

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/auth/register", post(register))
        .route("/api/auth/login", post(login))
        .route("/api/auth/logout", post(logout))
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

    /// The secret from JWT_SECRET, or a random one (with a warning) when it is unset.
    pub fn from_env() -> anyhow::Result<Self> {
        match env::var("JWT_SECRET") {
            Ok(secret) if !secret.is_empty() => Jwt::new(secret.as_bytes()).context("check JWT_SECRET"),
            _ => {
                eprintln!("JWT_SECRET is not set — using a random secret; every login ends when the server restarts");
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

/// `Set-Cookie` value that stores `token` for the token's lifetime.
pub fn session_cookie(token: &str) -> String {
    format!("{COOKIE_NAME}={token}; HttpOnly; SameSite=Strict; Path=/; Max-Age={TOKEN_LIFETIME_SECS}")
}

/// `Set-Cookie` value that makes the browser drop the token.
fn cleared_cookie() -> String {
    format!("{COOKIE_NAME}=; HttpOnly; SameSite=Strict; Path=/; Max-Age=0")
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

/// PHC string of `password` with a random salt.
fn hash_password(password: &str) -> anyhow::Result<String> {
    Ok(Argon2::default().hash_password(password.as_bytes()).map_err(|e| anyhow!("cannot hash password: {e}"))?.to_string())
}

/// False also when `hash` is not a valid PHC string.
fn verify_password(password: &str, hash: &str) -> bool {
    PasswordHash::new(hash).is_ok_and(|h| Argon2::default().verify_password(password.as_bytes(), &h).is_ok())
}

/// A hash checked when the e-mail is unknown, so that a login takes as long as with a wrong password.
fn dummy_hash() -> &'static str {
    static HASH: OnceLock<String> = OnceLock::new();
    HASH.get_or_init(|| hash_password("dummy password").unwrap_or_default())
}

/// Argon2 is deliberately slow; keep it off the async workers.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T, StatusCode> {
    tokio::task::spawn_blocking(f).await.map_err(|e| {
        eprintln!("password task failed: {e}");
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
struct NewName {
    name: String,
}

#[derive(Deserialize)]
struct PasswordChange {
    /// Required when the account already has a password.
    current: Option<String>,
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
fn logged_in(status: StatusCode, jwt: &Jwt, user_id: i64, name: String) -> Result<impl IntoResponse, StatusCode> {
    let token = jwt.issue(user_id).map_err(|e| {
        eprintln!("{e:#}");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    Ok((status, [(header::SET_COOKIE, session_cookie(&token))], Json(NameResponse { name })))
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

/// `201 {name}` with the login cookie for a new account, or 409 `{"error": "email_taken" | "name_taken"}`
/// when another account has the e-mail or the name.
pub fn created_user(created: Result<i64, NewUserError>, jwt: &Jwt, name: String) -> Response {
    match created {
        Ok(id) => match logged_in(StatusCode::CREATED, jwt, id, name) {
            Ok(response) => response.into_response(),
            Err(status) => status.into_response(),
        },
        Err(NewUserError::EmailTaken) => error_code(StatusCode::CONFLICT, "email_taken"),
        Err(NewUserError::NameTaken) => error_code(StatusCode::CONFLICT, "name_taken"),
        Err(NewUserError::Db(e)) => internal_error(e).into_response(),
    }
}

/// 400 for an implausible e-mail, an empty or too long name or a short password; 409 as in `created_user`.
async fn register(State(state): State<Arc<AppState>>, Json(r): Json<Registration>) -> Result<Response, StatusCode> {
    let email = r.email.trim().to_string();
    let name = r.name.trim().to_string();
    if !plausible_email(&email) || !valid_name(&name) || r.password.chars().count() < MIN_PASSWORD_CHARS {
        return Err(StatusCode::BAD_REQUEST);
    }
    let hash = blocking(move || hash_password(&r.password)).await?.map_err(|e| {
        eprintln!("{e:#}");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    Ok(created_user(db::create_user(&state.db, &email, &name, &hash).await, &state.jwt, name))
}

/// The user to log in if the password matches, and the hash to check it against. An unknown e-mail and an
/// account without a password (made through Google) check the dummy hash, so they take as long and never match.
fn login_target(user: Option<UserLogin>) -> (Option<(i64, String)>, String) {
    match user {
        Some(UserLogin { id, name, password_hash: Some(hash) }) => (Some((id, name)), hash),
        _ => (None, dummy_hash().to_string()),
    }
}

/// The same 401 for an unknown e-mail, an account without a password and a wrong password.
async fn login(State(state): State<Arc<AppState>>, Json(c): Json<Credentials>) -> Result<impl IntoResponse, StatusCode> {
    let user = db::find_user_by_email(&state.db, c.email.trim()).await.map_err(internal_error)?;
    let (user, hash) = login_target(user);
    let password_ok = blocking(move || verify_password(&c.password, &hash)).await?;
    match user {
        Some((id, name)) if password_ok => logged_in(StatusCode::OK, &state.jwt, id, name),
        _ => Err(StatusCode::UNAUTHORIZED),
    }
}

async fn logout() -> impl IntoResponse {
    (StatusCode::NO_CONTENT, [(header::SET_COOKIE, cleared_cookie())])
}

/// The user's name; 401 if the token names a user that no longer exists.
async fn user_name(state: &AppState, user_id: i64) -> Result<String, StatusCode> {
    db::user_name(&state.db, user_id).await.map_err(internal_error)?.ok_or(StatusCode::UNAUTHORIZED)
}

/// `{name, email, has_password, google_linked}`; 401 if the token names a user that no longer exists.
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
            eprintln!("renaming user {user_id} broke the e-mail index");
            Err(StatusCode::INTERNAL_SERVER_ERROR)
        }
        Err(NewUserError::Db(e)) => Err(internal_error(e)),
    }
}

/// Whether a password change may go ahead: an account with a password needs the right current one,
/// an account without one (made through Google) needs none.
fn current_password_ok(stored_hash: Option<&str>, current: Option<&str>) -> bool {
    match stored_hash {
        Some(hash) => current.is_some_and(|c| verify_password(c, hash)),
        None => true,
    }
}

/// `204`; 400 for a short new password, 401 `{"error": "wrong_password"}` when the current one is wrong or missing.
async fn change_password(
    State(state): State<Arc<AppState>>,
    AuthUser(user_id): AuthUser,
    Json(p): Json<PasswordChange>,
) -> Result<Response, StatusCode> {
    if p.new_password.chars().count() < MIN_PASSWORD_CHARS {
        return Err(StatusCode::BAD_REQUEST);
    }
    let stored = db::password_hash(&state.db, user_id).await.map_err(internal_error)?;
    let stored = stored.ok_or(StatusCode::UNAUTHORIZED)?;
    let hashed = blocking(move || {
        current_password_ok(stored.as_deref(), p.current.as_deref()).then(|| hash_password(&p.new_password))
    });
    let Some(hash) = hashed.await? else { return Ok(error_code(StatusCode::UNAUTHORIZED, "wrong_password")) };
    let hash = hash.map_err(|e| {
        eprintln!("{e:#}");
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
    Ok((StatusCode::NO_CONTENT, [(header::SET_COOKIE, cleared_cookie())]))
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
    fn password_login_never_matches_an_account_without_a_password() {
        let google_user = UserLogin { id: 7, name: "Ala".into(), password_hash: None };
        let (user, hash) = login_target(Some(google_user));
        assert!(user.is_none());
        assert_eq!(hash, dummy_hash());
        let (user, hash) = login_target(Some(UserLogin { id: 7, name: "Ala".into(), password_hash: Some("h".into()) }));
        assert_eq!((user, hash.as_str()), (Some((7, "Ala".to_string())), "h"));
        assert!(login_target(None).0.is_none());
    }

    #[test]
    fn a_new_password_needs_the_current_one_only_when_there_is_one() {
        let hash = hash_password("stare hasło").unwrap();
        assert!(current_password_ok(Some(&hash), Some("stare hasło")));
        assert!(!current_password_ok(Some(&hash), Some("złe hasło")));
        assert!(!current_password_ok(Some(&hash), None));
        // an account made through Google sets its first password
        assert!(current_password_ok(None, None));
        assert!(current_password_ok(None, Some("cokolwiek")));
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
    fn cookies_are_http_only_strict_and_expire_with_the_token() {
        assert_eq!(session_cookie("t.o.k"), "mnemozyne_token=t.o.k; HttpOnly; SameSite=Strict; Path=/; Max-Age=7200");
        assert_eq!(cleared_cookie(), "mnemozyne_token=; HttpOnly; SameSite=Strict; Path=/; Max-Age=0");
    }
}
