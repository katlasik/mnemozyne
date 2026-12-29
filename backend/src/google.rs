//! Login with Google through the Cognito user pool's OAuth endpoints (ADR 0035): `/api/auth/google/start` sends the
//! player to Cognito's `/oauth2/authorize` with `identity_provider=Google`, so they never see Cognito's own page, and
//! `/api/auth/google/callback` exchanges the code (with PKCE) for the account and sets the usual login cookie.
//! `/api/auth/providers` tells the login page whether to show the button.

use std::sync::Arc;

use anyhow::Context;
use axum::{
    extract::{Query, State},
    http::{header, HeaderMap},
    response::{IntoResponse, Redirect, Response},
    routing::get,
    Json, Router,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{auth, config, db, db::NewUserError, AppState};

/// Where Cognito sends the login back; the app client's callback URL (`infra/envs/test/accounts.tf`) must match.
const CALLBACK_PATH: &str = "/api/auth/google/callback";
/// The cookie that carries `state` and the PKCE verifier from the start to the callback.
const FLOW_COOKIE: &str = "mnemozyne_google";
/// How long a player may take on Google's pages.
const FLOW_LIFETIME_SECS: u32 = 10 * 60;
/// Random bytes in `state` and in the PKCE verifier.
const RANDOM_BYTES: usize = 32;
/// The name of a new Google player whose Google name doesn't fit the rules for names.
const FALLBACK_NAME: &str = "Gracz";
/// How many numbered names (`Ala2`, `Ala3`…) a new Google player tries before giving up.
const MAX_NAME_TRIES: u32 = 100;
/// Where the login page shows why a Google login failed (`LoginPage.tsx`, `GOOGLE_ERRORS`).
const LOGIN_PAGE: &str = "/login";

/// The pool's OAuth endpoints and the app client.
pub struct GoogleLogin {
    cognito_domain: String,
    public_url: String,
    client_id: String,
}

impl GoogleLogin {
    pub fn new(google: &config::Google, client_id: &str) -> Self {
        let config::Google { cognito_domain, public_url } = google;
        Self { cognito_domain: cognito_domain.clone(), public_url: public_url.clone(), client_id: client_id.to_string() }
    }

    fn redirect_uri(&self) -> String {
        format!("{}{CALLBACK_PATH}", self.public_url)
    }

    /// Cognito's authorize URL for a login with `state` and the PKCE `challenge`.
    fn authorize_url(&self, state: &str, challenge: &str) -> anyhow::Result<String> {
        let authorize = format!("{}/oauth2/authorize", self.cognito_domain);
        let mut url = reqwest::Url::parse(&authorize).context("check COGNITO_DOMAIN")?;
        url.query_pairs_mut()
            .append_pair("response_type", "code")
            .append_pair("client_id", &self.client_id)
            .append_pair("redirect_uri", &self.redirect_uri())
            .append_pair("identity_provider", "Google")
            .append_pair("scope", "openid email profile")
            .append_pair("state", state)
            .append_pair("code_challenge", challenge)
            .append_pair("code_challenge_method", "S256");
        Ok(url.into())
    }

    /// The Cognito user behind the code from the callback. The answers come straight from Cognito over TLS, so the
    /// tokens need no signature check of their own.
    async fn user(&self, http: &reqwest::Client, code: &str, verifier: &str) -> anyhow::Result<UserInfo> {
        let redirect_uri = self.redirect_uri();
        let form = [
            ("grant_type", "authorization_code"),
            ("client_id", &self.client_id),
            ("code", code),
            ("redirect_uri", &redirect_uri),
            ("code_verifier", verifier),
        ];
        let tokens: Tokens = http
            .post(format!("{}/oauth2/token", self.cognito_domain))
            .form(&form)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .context("Cognito token request failed")?
            .json()
            .await
            .context("Cognito token reply")?;
        http.get(format!("{}/oauth2/userInfo", self.cognito_domain))
            .bearer_auth(tokens.access_token)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .context("Cognito userInfo request failed")?
            .json()
            .await
            .context("Cognito userInfo reply")
    }
}

#[derive(Deserialize)]
struct Tokens {
    access_token: String,
}

#[derive(Deserialize)]
struct UserInfo {
    /// Cognito's username for the account, e.g. `google_1234`.
    username: String,
    email: String,
    name: Option<String>,
}

#[derive(Serialize)]
struct Providers {
    google: bool,
}

/// What Cognito sends to the callback: the code, or an error when the player cancelled.
#[derive(Deserialize)]
struct Callback {
    code: Option<String>,
    state: Option<String>,
}

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/auth/providers", get(providers))
        .route("/api/auth/google/start", get(start))
        .route(CALLBACK_PATH, get(callback))
}

async fn providers(State(state): State<Arc<AppState>>) -> Json<Providers> {
    Json(Providers { google: state.google.is_some() })
}

fn random_string() -> String {
    URL_SAFE_NO_PAD.encode(rand::random::<[u8; RANDOM_BYTES]>())
}

/// The S256 PKCE challenge of `verifier`.
fn challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

/// The flow cookie's attributes: `Lax`, because Cognito's redirect to the callback is a cross-site navigation that
/// would not carry a `Strict` cookie, and only sent to the callback.
fn flow_cookie(value: &str, max_age: u32, secure: bool) -> String {
    let secure = if secure { "; Secure" } else { "" };
    format!("{FLOW_COOKIE}={value}; HttpOnly; SameSite=Lax; Path={CALLBACK_PATH}; Max-Age={max_age}{secure}")
}

/// The login page with `error` for it to show.
fn login_page_with(error: &str) -> Redirect {
    Redirect::to(&format!("{LOGIN_PAGE}?error={error}"))
}

/// Sends the player to Google through Cognito; 404 when Google login is off.
async fn start(State(state): State<Arc<AppState>>) -> Response {
    let Some(google) = &state.google else { return axum::http::StatusCode::NOT_FOUND.into_response() };
    let (flow, verifier) = (random_string(), random_string());
    match google.authorize_url(&flow, &challenge(&verifier)) {
        Ok(url) => {
            let cookie = flow_cookie(&format!("{flow}.{verifier}"), FLOW_LIFETIME_SECS, state.cookie_secure);
            ([(header::SET_COOKIE, cookie)], Redirect::to(&url)).into_response()
        }
        Err(e) => {
            tracing::error!("{e:#}");
            login_page_with("google_failed").into_response()
        }
    }
}

/// The player behind the Google account, created on the first login with Google's name (numbered when taken); `Err`
/// with the login page's error when that can't be done.
async fn player(state: &AppState, user: &UserInfo) -> Result<db::Player, &'static str> {
    if let Some(player) = db::player(&state.db, &user.username).await.map_err(|e| failed(e.into()))? {
        return Ok(player);
    }
    let base = user.name.as_deref().map(str::trim).filter(|n| auth::valid_name(n)).unwrap_or(FALLBACK_NAME);
    for n in 1..=MAX_NAME_TRIES {
        let name = numbered(base, n);
        match db::create_google_user(&state.db, &user.username, &user.email, &name).await {
            Ok(id) => return Ok(db::Player { id, name }),
            Err(NewUserError::NameTaken) => continue,
            Err(NewUserError::EmailTaken) => {
                // a player registered this e-mail with a password; Cognito keeps the two apart, so drop the new one
                if let Err(e) = state.accounts.delete(&user.username).await {
                    tracing::error!("cannot delete Google account {}: {e:#}", user.username);
                }
                return Err("google_email_taken");
            }
            Err(NewUserError::Db(e)) => return Err(failed(e.into())),
        }
    }
    Err(failed(anyhow::anyhow!("no free name for Google account {}", user.username)))
}

/// The `n`th name to try for `base`: `base` itself first, then `base2`, `base3`…, cut so the number still fits in
/// `MAX_NAME_CHARS`.
fn numbered(base: &str, n: u32) -> String {
    if n == 1 {
        return base.to_string();
    }
    let suffix = n.to_string();
    let kept: String = base.chars().take(auth::MAX_NAME_CHARS - suffix.len()).collect();
    format!("{kept}{suffix}")
}

fn failed(e: anyhow::Error) -> &'static str {
    tracing::error!("Google login failed: {e:#}");
    "google_failed"
}

/// Finishes the login: the login cookie and the game, or the login page with an error.
async fn callback(State(state): State<Arc<AppState>>, headers: HeaderMap, Query(c): Query<Callback>) -> Response {
    let clear = [(header::SET_COOKIE, flow_cookie("", 0, state.cookie_secure))];
    let Some(google) = &state.google else { return axum::http::StatusCode::NOT_FOUND.into_response() };
    let flow = auth::cookie(&headers, FLOW_COOKIE).and_then(|v| v.split_once('.'));
    let (Some(code), Some((expected, verifier))) = (c.code.as_deref(), flow) else {
        return (clear, login_page_with("google_failed")).into_response();
    };
    if c.state.as_deref() != Some(expected) {
        return (clear, login_page_with("google_failed")).into_response();
    }
    let user = match google.user(&state.http, code, verifier).await {
        Ok(user) => user,
        Err(e) => return (clear, login_page_with(failed(e))).into_response(),
    };
    let player = match player(&state, &user).await {
        Ok(player) => player,
        Err(error) => return (clear, login_page_with(error)).into_response(),
    };
    match auth::session_cookie_for(&state, player.id) {
        Ok(session) => {
            let cookies = [(header::SET_COOKIE, flow_cookie("", 0, state.cookie_secure)), (header::SET_COOKIE, session)];
            (cookies, Redirect::to("/")).into_response()
        }
        Err(e) => (clear, login_page_with(failed(e))).into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn google() -> GoogleLogin {
        let config = config::Google {
            cognito_domain: "https://x.auth.eu-north-1.amazoncognito.com".into(),
            public_url: "https://test.example.com".into(),
        };
        GoogleLogin::new(&config, "client")
    }

    #[test]
    fn the_authorize_url_goes_straight_to_google_with_pkce() {
        let url = reqwest::Url::parse(&google().authorize_url("st", "ch").unwrap()).unwrap();
        assert_eq!(url.as_str().split('?').next(), Some("https://x.auth.eu-north-1.amazoncognito.com/oauth2/authorize"));
        let query: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();
        assert_eq!(query["identity_provider"], "Google");
        assert_eq!(query["redirect_uri"], "https://test.example.com/api/auth/google/callback");
        assert_eq!((query["state"].as_str(), query["code_challenge"].as_str()), ("st", "ch"));
        assert_eq!((query["client_id"].as_str(), query["code_challenge_method"].as_str()), ("client", "S256"));
    }

    #[test]
    fn the_challenge_is_the_rfc_7636_example() {
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        assert_eq!(challenge(verifier), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
    }

    #[test]
    fn the_flow_cookie_is_lax_and_only_for_the_callback() {
        assert_eq!(
            flow_cookie("s.v", 600, true),
            "mnemozyne_google=s.v; HttpOnly; SameSite=Lax; Path=/api/auth/google/callback; Max-Age=600; Secure"
        );
    }

    #[test]
    fn a_numbered_name_still_fits_the_name_rules() {
        assert_eq!((numbered("Ala", 1), numbered("Ala", 2)), ("Ala".to_string(), "Ala2".to_string()));
        let long = "ż".repeat(auth::MAX_NAME_CHARS);
        let name = numbered(&long, MAX_NAME_TRIES);
        assert!(auth::valid_name(&name) && name.ends_with(&MAX_NAME_TRIES.to_string()), "{name}");
    }

    #[sqlx::test]
    async fn a_google_player_gets_a_free_name_and_keeps_their_account(pool: sqlx::PgPool) {
        let state = crate::tests::test_state(pool.clone());
        db::create_user(&pool, "other", "ola@example.com", "Ala").await.unwrap();
        let user = UserInfo { username: "google_1".into(), email: "ala@gmail.com".into(), name: Some(" Ala ".into()) };
        let first = player(&state, &user).await.unwrap();
        assert_eq!(first.name, "Ala2");
        assert!(db::account(&pool, first.id).await.unwrap().unwrap().google, "no password to change");
        assert_eq!(player(&state, &user).await.unwrap(), first);
        let nameless = UserInfo { username: "google_2".into(), email: "b@gmail.com".into(), name: None };
        assert_eq!(player(&state, &nameless).await.unwrap().name, FALLBACK_NAME);
    }

    #[sqlx::test]
    async fn a_google_login_with_a_password_players_e_mail_is_refused(pool: sqlx::PgPool) {
        let state = crate::tests::test_state(pool.clone());
        db::create_user(&pool, "other", "ala@gmail.com", "Ala").await.unwrap();
        let user = UserInfo { username: "google_1".into(), email: "ala@gmail.com".into(), name: Some("Ala".into()) };
        assert_eq!(player(&state, &user).await, Err("google_email_taken"));
    }
}
