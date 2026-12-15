//! Sign in with Google: the OpenID Connect authorization code flow, done on the server, and the
//! `/api/auth/config` and `/api/auth/google*` routes.
//!
//! `/api/auth/google` sends the browser to Google with a random `state` and `nonce`, kept in a short-lived
//! signed cookie. Google sends it back to `/api/auth/google/callback` with a code, which the server trades for
//! an ID token. A known Google account (or an account with the same e-mail) is logged in; a new player is sent
//! to `/login?google=signup` to pick a player name, which `/api/auth/google/complete` saves.
//!
//! `/api/auth/google?link=1` does the same for a logged-in player, whose id goes into the state cookie (the
//! login cookie is `SameSite=Strict`, so the browser does not send it on the way back from Google); the
//! callback then links the Google account to that player and goes back to the profile.

use std::{env, sync::Arc, time::Duration};

use anyhow::{bail, ensure, Context};
use axum::{
    extract::{Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{AppendHeaders, IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde::{Deserialize, Serialize};

use crate::{
    auth::{self, cookie, AuthUser},
    db::{self, GoogleLink},
    AppState,
};

const AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
/// The `iss` values Google puts in its ID tokens.
const ISSUERS: [&str; 2] = ["accounts.google.com", "https://accounts.google.com"];
const SCOPES: &str = "openid email profile";
/// Path of the callback, appended to the request's origin when GOOGLE_REDIRECT_URL is unset.
const CALLBACK_PATH: &str = "/api/auth/google/callback";
/// The flow's cookies are sent only to the Google routes.
const COOKIE_PATH: &str = "/api/auth/google";
/// Holds a signed token with `FlowClaims` while the player is at Google.
const STATE_COOKIE: &str = "mnemozyne_google_state";
/// Holds a signed token with the Google account while a new player picks a name.
const SIGNUP_COOKIE: &str = "mnemozyne_google_signup";
/// How long the player has to finish at Google, and then to pick a name.
const FLOW_LIFETIME_SECS: i64 = 10 * 60;
/// Random bytes in `state` and `nonce`.
const RANDOM_BYTES: usize = 16;
const GOOGLE_TIMEOUT: Duration = Duration::from_secs(10);
const LOGGED_IN_LOCATION: &str = "/";
const SIGNUP_LOCATION: &str = "/login?google=signup";
const FAILED_LOCATION: &str = "/login?error=google";
const LINKED_LOCATION: &str = "/profile?google=linked";
const LINK_TAKEN_LOCATION: &str = "/profile?error=google_taken";
const LINK_FAILED_LOCATION: &str = "/profile?error=google";

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/auth/config", get(config))
        .route("/api/auth/google", get(start))
        .route("/api/auth/google/callback", get(callback))
        .route("/api/auth/google/complete", post(complete))
}

/// The OAuth client registered in Google Cloud.
pub struct Google {
    client_id: String,
    client_secret: String,
    /// GOOGLE_REDIRECT_URL; `None` builds it from the request's origin.
    redirect_url: Option<String>,
}

impl Google {
    /// `None` (Google sign-in is off) unless both GOOGLE_CLIENT_ID and GOOGLE_CLIENT_SECRET are set.
    pub fn from_env() -> Option<Self> {
        let var = |name| env::var(name).ok().filter(|v: &String| !v.is_empty());
        match (var("GOOGLE_CLIENT_ID"), var("GOOGLE_CLIENT_SECRET")) {
            (Some(client_id), Some(client_secret)) => {
                Some(Google { client_id, client_secret, redirect_url: var("GOOGLE_REDIRECT_URL") })
            }
            (None, None) => None,
            _ => {
                eprintln!("only one of GOOGLE_CLIENT_ID and GOOGLE_CLIENT_SECRET is set — Google sign-in is off");
                None
            }
        }
    }
}

#[derive(Serialize)]
struct AuthConfig {
    google: bool,
}

/// Which ways of logging in the login page offers.
async fn config(State(app): State<Arc<AppState>>) -> Json<AuthConfig> {
    Json(AuthConfig { google: app.google.is_some() })
}

/// The URL Google sends the player back to: GOOGLE_REDIRECT_URL, or the callback on the origin the
/// request came to (the Vite dev server keeps the browser's `Host`). Every value must be registered
/// as a redirect URI of the OAuth client.
fn redirect_uri(google: &Google, headers: &HeaderMap) -> Option<String> {
    if let Some(url) = &google.redirect_url {
        return Some(url.clone());
    }
    let host = headers.get(header::HOST)?.to_str().ok()?;
    let https = headers.get("x-forwarded-proto").and_then(|v| v.to_str().ok()) == Some("https");
    Some(format!("{}://{host}{CALLBACK_PATH}", if https { "https" } else { "http" }))
}

/// Google's sign-in page for this client.
fn auth_url(client_id: &str, redirect_uri: &str, state: &str, nonce: &str) -> anyhow::Result<String> {
    let params = [
        ("client_id", client_id),
        ("redirect_uri", redirect_uri),
        ("response_type", "code"),
        ("scope", SCOPES),
        ("state", state),
        ("nonce", nonce),
    ];
    Ok(reqwest::Url::parse_with_params(AUTH_URL, params)?.into())
}

/// Hex of `RANDOM_BYTES` random bytes.
fn random_token() -> String {
    rand::random::<[u8; RANDOM_BYTES]>().iter().map(|b| format!("{b:02x}")).collect()
}

/// `Set-Cookie` value for one of the flow's cookies. Lax, not Strict: the browser comes back from Google
/// in a top-level cross-site redirect and must send the state cookie with it.
fn flow_cookie(name: &str, value: &str, max_age: i64) -> String {
    format!("{name}={value}; HttpOnly; SameSite=Lax; Path={COOKIE_PATH}; Max-Age={max_age}")
}

/// The state cookie's token: what the callback checks Google's answer against.
#[derive(Serialize, Deserialize)]
struct FlowClaims {
    state: String,
    nonce: String,
    /// The logged-in player linking Google to their account; `None` when signing in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    link_user: Option<i64>,
    exp: i64,
}

/// The claims of a valid, unexpired state cookie.
fn flow_from_cookies(jwt: &auth::Jwt, headers: &HeaderMap) -> Option<FlowClaims> {
    jwt.check(cookie(headers, STATE_COOKIE)?)
}

#[derive(Deserialize)]
struct StartQuery {
    /// `1`: link Google to the logged-in player's account instead of signing in.
    link: Option<String>,
}

fn redirect_to(location: &str) -> Response {
    (StatusCode::FOUND, [(header::LOCATION, location)]).into_response()
}

/// 404 when Google sign-in is off; otherwise a redirect to Google. Linking without being logged in goes to
/// `/login?error=google`.
async fn start(
    State(app): State<Arc<AppState>>,
    headers: HeaderMap,
    user: Option<AuthUser>,
    Query(query): Query<StartQuery>,
) -> Response {
    let Some(google) = &app.google else { return StatusCode::NOT_FOUND.into_response() };
    let link_user = match (query.link.as_deref() == Some("1"), user) {
        (false, _) => None,
        (true, Some(AuthUser(id))) => Some(id),
        (true, None) => return redirect_to(FAILED_LOCATION),
    };
    let (state, nonce) = (random_token(), random_token());
    let exp = chrono::Utc::now().timestamp() + FLOW_LIFETIME_SECS;
    let url = redirect_uri(google, &headers)
        .context("the request has no Host header")
        .and_then(|redirect| auth_url(&google.client_id, &redirect, &state, &nonce))
        .and_then(|url| Ok((url, app.jwt.sign(&FlowClaims { state, nonce, link_user, exp })?)));
    match url {
        Ok((url, flow)) => {
            let state_cookie = flow_cookie(STATE_COOKIE, &flow, FLOW_LIFETIME_SECS);
            (StatusCode::FOUND, AppendHeaders([(header::LOCATION, url), (header::SET_COOKIE, state_cookie)])).into_response()
        }
        Err(e) => {
            eprintln!("Google sign-in failed: {e:#}");
            redirect_to(if link_user.is_some() { LINK_FAILED_LOCATION } else { FAILED_LOCATION })
        }
    }
}

#[derive(Deserialize)]
struct CallbackQuery {
    code: Option<String>,
    state: Option<String>,
    /// Set instead of `code` when the player cancelled or Google refused.
    error: Option<String>,
}

/// Logs the player in (→ `/`), sends a new player to pick a name (→ `/login?google=signup`) or, on any
/// failure, to `/login?error=google`. When linking: → `/profile?google=linked`, `/profile?error=google_taken`
/// (another player has this Google account) or `/profile?error=google`. Always drops the state cookie.
async fn callback(
    State(app): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<CallbackQuery>,
) -> Response {
    let flow = flow_from_cookies(&app.jwt, &headers);
    let linking = flow.as_ref().is_some_and(|f| f.link_user.is_some());
    let mut response = vec![(header::SET_COOKIE, flow_cookie(STATE_COOKIE, "", 0))];
    let location = match sign_in(&app, &headers, flow, query).await {
        Ok((location, cookie)) => {
            response.extend(cookie.map(|c| (header::SET_COOKIE, c)));
            location
        }
        Err(e) => {
            eprintln!("Google sign-in failed: {e:#}");
            if linking { LINK_FAILED_LOCATION } else { FAILED_LOCATION }
        }
    };
    response.push((header::LOCATION, location.to_string()));
    (StatusCode::FOUND, AppendHeaders(response)).into_response()
}

/// Where to send the player next and the cookie to set on the way, if any.
async fn sign_in(
    app: &AppState,
    headers: &HeaderMap,
    flow: Option<FlowClaims>,
    query: CallbackQuery,
) -> anyhow::Result<(&'static str, Option<String>)> {
    let google = app.google.as_ref().context("Google sign-in is off")?;
    if let Some(error) = query.error {
        bail!("Google answered {error:?}");
    }
    let flow = flow.context("no valid state cookie (expired?)")?;
    ensure!(query.state.as_deref() == Some(flow.state.as_str()), "the state does not match the cookie");
    let code = query.code.context("no code from Google")?;
    let redirect = redirect_uri(google, headers).context("the request has no Host header")?;
    let id_token = exchange_code(&app.http, google, &code, &redirect).await?;
    let now = chrono::Utc::now().timestamp();
    let identity = verified_identity(id_claims(&id_token)?, &google.client_id, &flow.nonce, now)?;

    if let Some(user_id) = flow.link_user {
        return match db::link_google_sub(&app.db, user_id, &identity.sub).await? {
            GoogleLink::Linked => Ok((LINKED_LOCATION, None)),
            GoogleLink::Taken => Ok((LINK_TAKEN_LOCATION, None)),
            GoogleLink::Refused => bail!("user {user_id} is gone or linked to another Google account"),
        };
    }
    let user = match db::find_user_by_google_sub(&app.db, &identity.sub).await? {
        Some(user) => Some(user),
        None => db::attach_google_sub(&app.db, &identity.email, &identity.sub).await?,
    };
    if let Some(user) = user {
        return Ok((LOGGED_IN_LOCATION, Some(auth::session_cookie(&app.jwt.issue(user.id)?))));
    }
    if db::find_user_by_email(&app.db, &identity.email).await?.is_some() {
        bail!("user {} is linked to another Google account", identity.email);
    }
    let signup = SignupClaims { google_sub: identity.sub, email: identity.email, exp: now + FLOW_LIFETIME_SECS };
    Ok((SIGNUP_LOCATION, Some(flow_cookie(SIGNUP_COOKIE, &app.jwt.sign(&signup)?, FLOW_LIFETIME_SECS))))
}

#[derive(Deserialize)]
struct TokenResponse {
    id_token: String,
}

/// Trades the authorization code for an ID token at Google's token endpoint.
async fn exchange_code(http: &reqwest::Client, google: &Google, code: &str, redirect: &str) -> anyhow::Result<String> {
    let form = [
        ("code", code),
        ("client_id", &google.client_id),
        ("client_secret", &google.client_secret),
        ("redirect_uri", redirect),
        ("grant_type", "authorization_code"),
    ];
    let res = http.post(TOKEN_URL).timeout(GOOGLE_TIMEOUT).form(&form).send().await.context("cannot reach Google")?;
    let status = res.status();
    if !status.is_success() {
        // Google's error body names the problem (e.g. invalid_grant) and holds no secrets
        bail!("Google's token endpoint answered {status}: {}", res.text().await.unwrap_or_default());
    }
    Ok(res.json::<TokenResponse>().await.context("unexpected answer from Google's token endpoint")?.id_token)
}

/// The ID token's claims that are checked or used.
#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(Serialize))]
struct IdClaims {
    iss: String,
    aud: String,
    exp: i64,
    sub: String,
    email: Option<String>,
    #[serde(default)]
    email_verified: bool,
    nonce: Option<String>,
}

/// The claims of an ID token, without checking its signature. That is allowed (OpenID Connect Core
/// 3.1.3.7) only because the token came straight from Google's token endpoint over TLS.
fn id_claims(id_token: &str) -> anyhow::Result<IdClaims> {
    Ok(jsonwebtoken::dangerous::insecure_decode::<IdClaims>(id_token).context("unreadable ID token")?.claims)
}

/// The Google account a player signed in with.
#[derive(Debug, PartialEq)]
struct Identity {
    /// Google's stable id of the account.
    sub: String,
    email: String,
}

/// The identity in the claims, if they were issued by Google for this client and this sign-in, have not
/// expired and carry an e-mail Google has verified.
fn verified_identity(claims: IdClaims, client_id: &str, nonce: &str, now: i64) -> anyhow::Result<Identity> {
    ensure!(ISSUERS.contains(&claims.iss.as_str()), "ID token from issuer {:?}", claims.iss);
    ensure!(claims.aud == client_id, "ID token for another client");
    ensure!(claims.exp > now, "ID token expired");
    ensure!(claims.nonce.as_deref() == Some(nonce), "ID token nonce does not match");
    ensure!(claims.email_verified, "Google has not verified the e-mail");
    let email = claims.email.filter(|e| !e.is_empty()).context("ID token without an e-mail")?;
    Ok(Identity { sub: claims.sub, email })
}

/// The signup cookie's token: the Google account of a new player who is picking a name.
#[derive(Serialize, Deserialize)]
struct SignupClaims {
    google_sub: String,
    email: String,
    exp: i64,
}

#[derive(Deserialize)]
struct Signup {
    name: String,
}

/// Creates the new player's account: `201 {name}` with the login cookie, dropping the signup cookie.
/// 401 without a valid signup cookie, 400 for an empty or too long name, 409 like register (the signup
/// cookie stays, so the player can pick another name).
async fn complete(
    State(app): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(s): Json<Signup>,
) -> Result<Response, StatusCode> {
    let token = cookie(&headers, SIGNUP_COOKIE).ok_or(StatusCode::UNAUTHORIZED)?;
    let signup = app.jwt.check::<SignupClaims>(token).ok_or(StatusCode::UNAUTHORIZED)?;
    let name = s.name.trim().to_string();
    if !auth::valid_name(&name) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let created = db::create_google_user(&app.db, &signup.email, &name, &signup.google_sub).await;
    let response = auth::created_user(created, &app.jwt, name);
    if response.status() != StatusCode::CREATED {
        return Ok(response);
    }
    Ok((AppendHeaders([(header::SET_COOKIE, flow_cookie(SIGNUP_COOKIE, "", 0))]), response).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn google(redirect_url: Option<&str>) -> Google {
        Google { client_id: "id".into(), client_secret: "secret".into(), redirect_url: redirect_url.map(Into::into) }
    }

    fn headers(pairs: &[(&str, &str)]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for (name, value) in pairs {
            headers.append(header::HeaderName::from_bytes(name.as_bytes()).unwrap(), value.parse().unwrap());
        }
        headers
    }

    #[test]
    fn the_auth_url_asks_for_a_code_with_openid_email_and_profile() {
        let callback = "http://localhost:5173/api/auth/google/callback";
        let url = auth_url("123.apps.googleusercontent.com", callback, "st", "no").unwrap();
        assert!(url.starts_with("https://accounts.google.com/o/oauth2/v2/auth?"), "{url}");
        assert!(url.contains("redirect_uri=http%3A%2F%2Flocalhost%3A5173%2Fapi%2Fauth%2Fgoogle%2Fcallback"), "{url}");
        let parsed = reqwest::Url::parse(&url).unwrap();
        let params: Vec<(String, String)> = parsed.query_pairs().into_owned().collect();
        let expected = [
            ("client_id", "123.apps.googleusercontent.com"),
            ("redirect_uri", callback),
            ("response_type", "code"),
            ("scope", "openid email profile"),
            ("state", "st"),
            ("nonce", "no"),
        ];
        assert_eq!(params, expected.map(|(k, v)| (k.to_string(), v.to_string())));
    }

    #[test]
    fn the_redirect_uri_follows_the_request_origin_unless_configured() {
        let vite = headers(&[("host", "localhost:5173")]);
        let local = "http://localhost:5173/api/auth/google/callback";
        assert_eq!(redirect_uri(&google(None), &vite).as_deref(), Some(local));
        let proxied = headers(&[("host", "quiz.example.com"), ("x-forwarded-proto", "https")]);
        assert_eq!(
            redirect_uri(&google(None), &proxied).as_deref(),
            Some("https://quiz.example.com/api/auth/google/callback")
        );
        let fixed = google(Some("https://quiz.example.com/cb"));
        assert_eq!(redirect_uri(&fixed, &vite).as_deref(), Some("https://quiz.example.com/cb"));
        assert_eq!(redirect_uri(&google(None), &HeaderMap::new()), None);
    }

    fn jwt() -> auth::Jwt {
        auth::Jwt::new(b"secret").unwrap()
    }

    /// The request headers carrying the state cookie with `token`.
    fn state_cookie_with(token: &str) -> HeaderMap {
        headers(&[("cookie", &format!("a=1; {STATE_COOKIE}={token}"))])
    }

    #[test]
    fn the_state_cookie_is_signed_and_carries_the_link_mode() {
        let (state, nonce) = (random_token(), random_token());
        assert_eq!(state.len(), 2 * RANDOM_BYTES);
        assert_ne!(state, nonce);
        let exp = chrono::Utc::now().timestamp() + FLOW_LIFETIME_SECS;
        let jwt = jwt();
        let signing_in = FlowClaims { state: state.clone(), nonce: nonce.clone(), link_user: None, exp };
        let read = flow_from_cookies(&jwt, &state_cookie_with(&jwt.sign(&signing_in).unwrap())).unwrap();
        assert_eq!((read.state, read.nonce, read.link_user), (state.clone(), nonce.clone(), None));
        let linking = jwt.sign(&FlowClaims { state, nonce, link_user: Some(7), exp }).unwrap();
        assert_eq!(flow_from_cookies(&jwt, &state_cookie_with(&linking)).unwrap().link_user, Some(7));
        // a cookie the server did not sign, a login token or no cookie at all is no flow
        assert!(flow_from_cookies(&auth::Jwt::new(b"other").unwrap(), &state_cookie_with(&linking)).is_none());
        assert!(flow_from_cookies(&jwt, &state_cookie_with(&jwt.issue(7).unwrap())).is_none());
        assert!(flow_from_cookies(&jwt, &state_cookie_with("abc.def")).is_none());
        assert!(flow_from_cookies(&jwt, &HeaderMap::new()).is_none());
    }

    fn claims() -> IdClaims {
        IdClaims {
            iss: "https://accounts.google.com".into(),
            aud: "id".into(),
            exp: 1_000,
            sub: "g-1".into(),
            email: Some("ala@example.com".into()),
            email_verified: true,
            nonce: Some("n".into()),
        }
    }

    #[test]
    fn valid_claims_give_the_google_account() {
        let identity = verified_identity(claims(), "id", "n", 999).unwrap();
        assert_eq!(identity, Identity { sub: "g-1".into(), email: "ala@example.com".into() });
        assert!(verified_identity(IdClaims { iss: "accounts.google.com".into(), ..claims() }, "id", "n", 999).is_ok());
    }

    #[test]
    fn claims_for_another_client_issuer_or_sign_in_are_rejected() {
        let rejected = [
            IdClaims { aud: "other".into(), ..claims() },
            IdClaims { iss: "https://evil.example.com".into(), ..claims() },
            IdClaims { nonce: Some("other".into()), ..claims() },
            IdClaims { nonce: None, ..claims() },
            IdClaims { exp: 999, ..claims() },
            IdClaims { email_verified: false, ..claims() },
            IdClaims { email: None, ..claims() },
        ];
        for c in rejected {
            let shown = format!("{c:?}");
            assert!(verified_identity(c, "id", "n", 999).is_err(), "{shown}");
        }
    }

    #[test]
    fn the_id_token_payload_is_read_without_a_key() {
        let key = jsonwebtoken::EncodingKey::from_secret(b"Google's key, unknown here").unwrap();
        let token = jsonwebtoken::encode(&jsonwebtoken::Header::default(), &claims(), &key).unwrap();
        let read = id_claims(&token).unwrap();
        assert_eq!((read.sub.as_str(), read.aud.as_str(), read.email_verified), ("g-1", "id", true));
        assert!(id_claims("not a token").is_err());
    }

    #[test]
    fn the_flow_cookies_are_lax_short_lived_and_scoped_to_the_google_routes() {
        assert_eq!(
            flow_cookie(SIGNUP_COOKIE, "t.o.k", FLOW_LIFETIME_SECS),
            "mnemozyne_google_signup=t.o.k; HttpOnly; SameSite=Lax; Path=/api/auth/google; Max-Age=600"
        );
        assert_eq!(
            flow_cookie(STATE_COOKIE, "", 0),
            "mnemozyne_google_state=; HttpOnly; SameSite=Lax; Path=/api/auth/google; Max-Age=0"
        );
    }
}
