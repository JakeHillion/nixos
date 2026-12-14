mod view;

pub use view::RepoView;

use crate::bot::{Jump, JumpResult};
use crate::gitea::{Repo, RepoName, api_url, append, repo_url};
use crate::webhook::Deliveries;
use anyhow::Result;
use axum::{
    Form, Router,
    body::Body,
    extract::{FromRequest, Query, Request, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode, header},
    response::{IntoResponse, Redirect, Response},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use futures_util::{StreamExt, stream};
use reqwest::{Client, Url, redirect::Policy};
use ring::digest::{SHA256, digest};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, HashMap},
    sync::{Arc, Mutex, RwLock},
    time::{Duration, Instant},
};
use subtle::ConstantTimeEq;
use tokio::{
    net::TcpListener,
    sync::{mpsc, oneshot},
};

const LOGIN_TTL: Duration = Duration::from_secs(600);
const SESSION_TTL: Duration = Duration::from_secs(12 * 3600);
const ACCESS_TTL: Duration = Duration::from_secs(60);
const MAX_LOGINS: usize = 4096;
const MAX_SESSIONS: usize = 4096;
const MAX_CACHED_REPOS: usize = 512;
const MAX_WEBHOOK_BODY: usize = 10 << 20;

// Public, immutable assets: the only responses exempt from `no-store`. They are
// built from nixpkgs' Roboto packages, embedded in the binary and served from
// fixed paths, nothing else.
macro_rules! font {
    ($file:literal) => {
        include_bytes!(concat!(env!("MERGE_BOT_FONTS"), "/", $file))
    };
}
const FONT_TYPE: HeaderValue = HeaderValue::from_static("font/woff2");
const FONT_CACHE: HeaderValue = HeaderValue::from_static("public, max-age=31536000, immutable");
const NO_STORE: HeaderValue = HeaderValue::from_static("no-store");

fn font_path(path: &str) -> Option<&'static [u8]> {
    match path {
        "/fonts/roboto-400.woff2" => Some(font!("roboto-400.woff2")),
        "/fonts/roboto-500.woff2" => Some(font!("roboto-500.woff2")),
        "/fonts/roboto-700.woff2" => Some(font!("roboto-700.woff2")),
        "/fonts/roboto-mono.woff2" => Some(font!("roboto-mono.woff2")),
        _ => None,
    }
}

pub type Snapshots = Arc<RwLock<BTreeMap<RepoName, Arc<RepoView>>>>;

pub struct OAuth {
    pub public_url: Url,
    pub client_id: String,
    pub client_secret: String,
}

struct Web {
    gitea: Url,
    oauth: OAuth,
    redirect_uri: Url,
    csp: HeaderValue,
    client: Client,
    snapshots: Snapshots,
    jumps: mpsc::Sender<Jump>,
    deliveries: Deliveries,
    auth: Mutex<Auth>,
    cookies: Cookies,
}

struct Cookies {
    pre_login: &'static str,
    session: &'static str,
    secure: bool,
}

impl Cookies {
    fn new(secure: bool) -> Self {
        // On HTTPS, sibling subdomains must not be able to plant login cookies.
        let (pre_login, session) = if secure {
            ("__Host-mergebot_login", "__Host-mergebot_session")
        } else {
            ("mergebot_login", "mergebot_session")
        };
        Self {
            pre_login,
            session,
            secure,
        }
    }

    fn set(&self, response: &mut Response, name: &str, value: &str, ttl: Duration) {
        let secure = if self.secure { "; Secure" } else { "" };
        response.headers_mut().append(
            header::SET_COOKIE,
            HeaderValue::from_str(&format!(
                "{name}={value}; Max-Age={}; Path=/; HttpOnly; SameSite=Lax{secure}",
                ttl.as_secs()
            ))
            .expect("cookie consists of fixed attributes and base64url"),
        );
    }
}

#[derive(Default)]
struct Auth {
    pending: HashMap<String, PreLogin>,
    sessions: HashMap<String, Arc<Session>>,
}

struct PreLogin {
    state: String,
    verifier: String,
    expires: Instant,
}

struct Session {
    token: String,
    login: String,
    csrf: String,
    expires: Instant,
    access: Mutex<HashMap<RepoName, (Instant, bool)>>,
}

impl Session {
    fn valid_csrf(&self, token: Option<&str>) -> bool {
        token.is_some_and(|token| bool::from(self.csrf.as_bytes().ct_eq(token.as_bytes())))
    }
}

#[derive(Deserialize)]
struct JumpForm {
    csrf: Option<String>,
}

#[derive(Deserialize)]
struct Callback {
    code: String,
    state: String,
}

#[derive(Deserialize)]
struct Token {
    access_token: String,
    expires_in: Option<u64>,
}

#[derive(Deserialize)]
struct Viewer {
    login: String,
}

pub async fn serve(
    listener: TcpListener,
    gitea: Url,
    oauth: OAuth,
    snapshots: Snapshots,
    jumps: mpsc::Sender<Jump>,
    deliveries: Deliveries,
) -> Result<()> {
    let web = Web::new(gitea, oauth, snapshots, jumps, deliveries)?;
    axum::serve(
        listener,
        Router::new().fallback(handle).with_state(Arc::new(web)),
    )
    .await?;
    Ok(())
}

impl Web {
    fn new(
        gitea: Url,
        oauth: OAuth,
        snapshots: Snapshots,
        jumps: mpsc::Sender<Jump>,
        deliveries: Deliveries,
    ) -> Result<Self> {
        let gitea_origin = gitea.origin().ascii_serialization();
        Ok(Self {
            gitea,
            redirect_uri: append(&oauth.public_url, &["oauth", "callback"]),
            cookies: Cookies::new(oauth.public_url.scheme() == "https"),
            oauth,
            csp: HeaderValue::from_str(&format!(
                "default-src 'none'; style-src 'unsafe-inline'; font-src 'self'; form-action 'self' {gitea_origin}; frame-ancestors 'none'; base-uri 'none'"
            ))?,
            client: Client::builder()
                .redirect(Policy::none())
                .timeout(Duration::from_secs(10))
                .build()?,
            snapshots,
            jumps,
            deliveries,
            auth: Mutex::default(),
        })
    }
}

async fn handle(State(web): State<Arc<Web>>, request: Request) -> Response {
    let now = Instant::now();
    let browser = request.headers();
    let path = request.uri().path();
    let pre_login = cookie(browser, web.cookies.pre_login);
    let id = cookie(browser, web.cookies.session);
    let (session, pending) = {
        let mut auth = web.auth.lock().unwrap();
        auth.pending.retain(|_, login| login.expires > now);
        auth.sessions.retain(|_, session| session.expires > now);
        let session = id.and_then(|id| auth.sessions.get(id)).cloned();
        let pending = if request.method() == Method::GET && path == "/oauth/callback" {
            pre_login.and_then(|id| auth.pending.remove(id))
        } else {
            None
        };
        (session, pending)
    };
    let font = (request.method() == Method::GET)
        .then(|| font_path(path))
        .flatten();
    let callback_path = path == "/oauth/callback";
    let mut response = match (request.method(), path, session, parse_path(path)) {
        (&Method::GET, "/login", _, _) => web.login(pre_login),
        (&Method::GET, "/oauth/callback", _, _) => {
            let callback = Query::<Callback>::try_from_uri(request.uri()).ok();
            web.callback(pending, callback.map(|q| q.0), id).await
        }
        _ if font.is_some() => font_response(font.unwrap()),
        (&Method::POST, "/webhook", _, _) => web.webhook(request).await,
        (&Method::POST, _, Some(session), Some((name, RepoPage::Jump(number)))) => {
            web.jump(&session, name, number, request).await
        }
        (_, _, _, Some((_, RepoPage::Jump(_)))) => not_found(),
        (_, _, None, _) => view::sign_in(),
        (&Method::POST, "/logout", Some(_), _) => {
            if browser.get(header::ORIGIN).is_some_and(|origin| {
                origin.as_bytes()
                    != web
                        .oauth
                        .public_url
                        .origin()
                        .ascii_serialization()
                        .as_bytes()
            }) {
                error(StatusCode::FORBIDDEN, "Invalid logout request.")
            } else {
                if let Some(id) = id {
                    web.auth.lock().unwrap().sessions.remove(id);
                }
                let mut response = Redirect::to("/").into_response();
                web.cookies
                    .set(&mut response, web.cookies.session, "", Duration::ZERO);
                response
            }
        }
        (&Method::GET, "/", Some(session), _) => web.home(&session).await,
        (&Method::GET, _, Some(session), Some((name, page))) => {
            web.repo_page(&session, &name, page).await
        }
        _ => not_found(),
    };
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_SECURITY_POLICY, web.csp.clone());
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static(if callback_path {
            "no-referrer"
        } else {
            "same-origin"
        }),
    );
    headers.insert(
        header::CACHE_CONTROL,
        if font.is_some() { FONT_CACHE } else { NO_STORE },
    );
    response
}

fn font_response(body: &'static [u8]) -> Response {
    let mut response = Response::new(Body::from(body));
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, FONT_TYPE);
    response
}

impl Web {
    fn login(&self, old_login: Option<&str>) -> Response {
        let (Some(id), Some(state), Some(verifier)) = (random_id(), random_id(), random_id())
        else {
            return error(
                StatusCode::SERVICE_UNAVAILABLE,
                "Sign-in is unavailable. Try again later.",
            );
        };
        let mut authorize = append(&self.gitea, &["login", "oauth", "authorize"]);
        authorize.query_pairs_mut().extend_pairs([
            ("client_id", self.oauth.client_id.as_str()),
            ("redirect_uri", self.redirect_uri.as_str()),
            ("response_type", "code"),
            ("scope", "read:repository read:user"),
            ("state", &state),
            ("code_challenge", &challenge(&verifier)),
            ("code_challenge_method", "S256"),
        ]);
        let mut auth = self.auth.lock().unwrap();
        if let Some(old_login) = old_login {
            auth.pending.remove(old_login);
        }
        if auth.pending.len() >= MAX_LOGINS
            && let Some(oldest) = auth
                .pending
                .iter()
                .min_by_key(|(_, login)| login.expires)
                .map(|(id, _)| id.clone())
        {
            auth.pending.remove(&oldest);
        }
        auth.pending.insert(
            id.clone(),
            PreLogin {
                state,
                verifier,
                expires: Instant::now() + LOGIN_TTL,
            },
        );
        let mut response = Redirect::to(authorize.as_str()).into_response();
        self.cookies
            .set(&mut response, self.cookies.pre_login, &id, LOGIN_TTL);
        response
    }

    async fn callback(
        &self,
        pending: Option<PreLogin>,
        query: Option<Callback>,
        old_id: Option<&str>,
    ) -> Response {
        let mut response = match (pending, query) {
            (Some(pending), Some(query))
                if pending.expires > Instant::now()
                    && bool::from(pending.state.as_bytes().ct_eq(query.state.as_bytes()))
                    && !query.code.is_empty() =>
            {
                match self.exchange(&query.code, &pending.verifier).await {
                    Some((id, session, ttl)) => {
                        let mut auth = self.auth.lock().unwrap();
                        if let Some(old_id) = old_id {
                            auth.sessions.remove(old_id);
                        }
                        if auth.sessions.len() >= MAX_SESSIONS {
                            error(
                                StatusCode::SERVICE_UNAVAILABLE,
                                "Sign-in is unavailable. Try again later.",
                            )
                        } else {
                            auth.sessions.insert(id.clone(), Arc::new(session));
                            let mut response = Redirect::to("/").into_response();
                            self.cookies
                                .set(&mut response, self.cookies.session, &id, ttl);
                            response
                        }
                    }
                    None => error(
                        StatusCode::BAD_GATEWAY,
                        "Gitea sign-in failed. Start again from the home page.",
                    ),
                }
            }
            _ => error(
                StatusCode::BAD_REQUEST,
                "Invalid or expired sign-in. Start again from the home page.",
            ),
        };
        self.cookies
            .set(&mut response, self.cookies.pre_login, "", Duration::ZERO);
        response
    }

    async fn exchange(&self, code: &str, verifier: &str) -> Option<(String, Session, Duration)> {
        let token: Token = self
            .client
            .post(append(&self.gitea, &["login", "oauth", "access_token"]))
            .form(&[
                ("grant_type", "authorization_code"),
                ("client_id", &self.oauth.client_id),
                ("client_secret", &self.oauth.client_secret),
                ("redirect_uri", self.redirect_uri.as_str()),
                ("code", code),
                ("code_verifier", verifier),
            ])
            .send()
            .await
            .ok()?
            .error_for_status()
            .ok()?
            .json()
            .await
            .ok()?;
        let ttl = token.expires_in.map_or(SESSION_TTL, |secs| {
            Duration::from_secs(secs).min(SESSION_TTL)
        });
        if ttl.is_zero() || token.access_token.is_empty() {
            return None;
        }
        let expires = Instant::now() + ttl;
        let viewer: Viewer = self
            .client
            .get(api_url(&self.gitea, &["user"]))
            .bearer_auth(&token.access_token)
            .send()
            .await
            .ok()?
            .error_for_status()
            .ok()?
            .json()
            .await
            .ok()?;
        Some((
            random_id()?,
            Session {
                token: token.access_token,
                login: viewer.login,
                csrf: random_id()?,
                expires,
                access: Mutex::default(),
            },
            expires.checked_duration_since(Instant::now())?,
        ))
    }

    async fn readable(&self, session: &Session, name: &RepoName) -> bool {
        let now = Instant::now();
        if now >= session.expires {
            return false;
        }
        if let Some(&(expires, allowed)) = session.access.lock().unwrap().get(name)
            && now < expires
        {
            return allowed;
        }
        let allowed = self
            .client
            .get(repo_url(&self.gitea, name))
            .bearer_auth(&session.token)
            .send()
            .await
            .is_ok_and(|res| res.status() == StatusCode::OK);
        let mut access = session.access.lock().unwrap();
        access.retain(|_, (expires, _)| *expires > now);
        if access.len() < MAX_CACHED_REPOS {
            access.insert(name.clone(), (now + ACCESS_TTL, allowed));
        }
        allowed && Instant::now() < session.expires
    }

    async fn home(&self, session: &Session) -> Response {
        let names: Vec<_> = self.snapshots.read().unwrap().keys().cloned().collect();
        let mut repos: Vec<_> = stream::iter(names)
            .map(|name| async move {
                if !self.readable(session, &name).await {
                    return None;
                }
                let snapshot = self.snapshots.read().unwrap().get(&name).cloned()?;
                Some((name, snapshot))
            })
            .buffer_unordered(8)
            .filter_map(std::future::ready)
            .collect()
            .await;
        repos.sort_by(|(a, va), (b, vb)| (va.is_idle(), a).cmp(&(vb.is_idle(), b)));
        view::home(&session.login, &repos)
    }

    async fn repo_page(&self, session: &Session, name: &RepoName, page: RepoPage) -> Response {
        if !self.readable(session, name).await {
            return not_found();
        }
        let Some(repo) = self.snapshots.read().unwrap().get(name).cloned() else {
            return not_found();
        };
        match page {
            RepoPage::Queue => {
                let csrf = (repo.entries.len() > 1 && self.admin(session, name).await)
                    .then_some(session.csrf.as_str());
                view::repo(&session.login, name, &repo, csrf)
            }
            RepoPage::History => view::history(&session.login, name, &repo),
            RepoPage::Pull(number) => {
                view::pull(&session.login, name, &repo, number, crate::queue::now())
            }
            RepoPage::Jump(_) => not_found(),
        }
    }

    async fn admin(&self, session: &Session, name: &RepoName) -> bool {
        let Ok(response) = self
            .client
            .get(repo_url(&self.gitea, name))
            .bearer_auth(&session.token)
            .send()
            .await
        else {
            return false;
        };
        response.status() == StatusCode::OK
            && response
                .json::<Repo>()
                .await
                .is_ok_and(|repo| repo.permissions.admin)
            && Instant::now() < session.expires
    }

    async fn jump(
        &self,
        session: &Session,
        name: RepoName,
        number: u64,
        request: Request,
    ) -> Response {
        if !self.readable(session, &name).await
            || !self.snapshots.read().unwrap().contains_key(&name)
            || !self.admin(session, &name).await
        {
            return not_found();
        }
        let origin = self.oauth.public_url.origin().ascii_serialization();
        if request
            .headers()
            .get_all(header::ORIGIN)
            .iter()
            .any(|value| value.as_bytes() != origin.as_bytes())
            || !Form::<JumpForm>::from_request(request, &())
                .await
                .is_ok_and(|form| session.valid_csrf(form.csrf.as_deref()))
        {
            return error(StatusCode::FORBIDDEN, "Invalid move request.");
        }
        let (reply, result) = oneshot::channel();
        let location = format!("/{name}");
        if self
            .jumps
            .try_send(Jump {
                repo: name,
                number,
                user: session.login.clone(),
                reply,
            })
            .is_ok()
        {
            match result.await {
                Ok(JumpResult::Done) => return Redirect::to(&location).into_response(),
                Ok(JumpResult::NotFound) => return not_found(),
                Ok(JumpResult::Failed) | Err(_) => {}
            }
        }
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "Could not move PR. Try again later.",
        )
    }

    async fn webhook(&self, request: Request) -> Response {
        let signature = request.headers().get("x-gitea-signature").cloned();
        let event = request
            .headers()
            .get("x-gitea-event")
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_owned();
        let Ok(body) = axum::body::to_bytes(request.into_body(), MAX_WEBHOOK_BODY).await else {
            return error(StatusCode::PAYLOAD_TOO_LARGE, "Payload too large.");
        };
        if self
            .deliveries
            .receive(signature.as_ref().map(HeaderValue::as_bytes), &event, &body)
        {
            StatusCode::NO_CONTENT.into_response()
        } else {
            error(StatusCode::FORBIDDEN, "Invalid signature.")
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum RepoPage {
    Queue,
    History,
    Pull(u64),
    Jump(u64),
}

fn parse_path(path: &str) -> Option<(RepoName, RepoPage)> {
    let mut parts = path.strip_prefix('/')?.split('/');
    let owner = parts.next()?;
    let repo = parts.next()?;
    let page = match parts.next() {
        None => RepoPage::Queue,
        Some("history") if parts.next().is_none() => RepoPage::History,
        Some(route @ ("pulls" | "jump")) => {
            let number = parts.next()?;
            if !number.bytes().all(|b| b.is_ascii_digit()) || parts.next().is_some() {
                return None;
            }
            let number = number.parse::<std::num::NonZeroU64>().ok()?.get();
            if route == "jump" {
                RepoPage::Jump(number)
            } else {
                RepoPage::Pull(number)
            }
        }
        _ => return None,
    };
    if owner.len() > 100 || repo.len() > 100 {
        return None;
    }
    Some((RepoName::parse(&format!("{owner}/{repo}")).ok()?, page))
}

fn random_id() -> Option<String> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).ok()?;
    Some(URL_SAFE_NO_PAD.encode(bytes))
}

fn challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(digest(&SHA256, verifier.as_bytes()))
}

fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(key, _)| *key == name)
        .map(|(_, value)| value)
        .filter(|value| {
            value.len() == 43
                && value
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
        })
}

fn error(status: StatusCode, message: &'static str) -> Response {
    (status, message).into_response()
}

fn not_found() -> Response {
    error(StatusCode::NOT_FOUND, "Not found.")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::webhook::Wakeups;

    fn session(csrf: String) -> Session {
        Session {
            token: "test".into(),
            login: "test".into(),
            csrf,
            expires: Instant::now() + SESSION_TTL,
            access: Mutex::default(),
        }
    }

    #[test]
    fn csrf_requires_the_current_sessions_token() {
        let csrf = random_id().unwrap();
        let viewer = session(csrf.clone());
        let other = session(random_id().unwrap());
        let wrong = format!(
            "{}{}",
            if csrf.starts_with('A') { 'B' } else { 'A' },
            &csrf[1..]
        );
        assert!(viewer.valid_csrf(Some(&csrf)));
        assert!(!viewer.valid_csrf(Some(&wrong)));
        assert!(!viewer.valid_csrf(None));
        assert!(!viewer.valid_csrf(Some(&other.csrf)));
    }

    fn web(jumps: mpsc::Sender<Jump>, wakeups: Arc<Wakeups>) -> Web {
        Web::new(
            Url::parse("https://git.example.test").unwrap(),
            OAuth {
                public_url: Url::parse("https://queue.example.test").unwrap(),
                client_id: "test".into(),
                client_secret: "test".into(),
            },
            Snapshots::default(),
            jumps,
            Deliveries {
                secret: "secret".into(),
                wakeups,
            },
        )
        .unwrap()
    }

    #[tokio::test]
    async fn get_on_the_jump_route_is_rejected() {
        let (jumps, mut requests) = mpsc::channel(1);
        let web = web(jumps, Arc::default());
        let id = random_id().unwrap();
        web.auth
            .lock()
            .unwrap()
            .sessions
            .insert(id.clone(), Arc::new(session(random_id().unwrap())));
        let request = Request::builder()
            .method(Method::GET)
            .uri("/owner/repo/jump/2")
            .header(header::COOKIE, format!("{}={id}", web.cookies.session))
            .body(Body::empty())
            .unwrap();
        let web = Arc::new(web);
        assert_eq!(
            handle(State(web.clone()), request).await.status(),
            StatusCode::NOT_FOUND
        );
        assert!(matches!(
            requests.try_recv(),
            Err(mpsc::error::TryRecvError::Empty)
        ));
    }

    #[tokio::test]
    async fn signed_webhook_deliveries_wake_the_poll_loop_without_a_session() {
        let wakeups = Arc::new(Wakeups::default());
        let web = Arc::new(web(mpsc::channel(1).0, wakeups.clone()));
        let body = r#"{"repository":{"full_name":"owner/repo"}}"#;
        let key = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, b"secret");
        let signature: String = ring::hmac::sign(&key, body.as_bytes())
            .as_ref()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let deliver = |method: Method, signature: Option<&str>, body: Body| {
            let mut request = Request::builder().method(method).uri("/webhook");
            if let Some(signature) = signature {
                request = request.header("X-Gitea-Signature", signature);
            }
            handle(State(web.clone()), request.body(body).unwrap())
        };
        assert_eq!(
            deliver(Method::POST, Some("0".repeat(64).as_str()), body.into())
                .await
                .status(),
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            deliver(Method::POST, None, body.into()).await.status(),
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            deliver(
                Method::POST,
                Some(&signature),
                vec![b' '; MAX_WEBHOOK_BODY + 1].into()
            )
            .await
            .status(),
            StatusCode::PAYLOAD_TOO_LARGE
        );
        assert_eq!(
            deliver(Method::GET, Some(&signature), body.into())
                .await
                .status(),
            StatusCode::OK
        );
        let served = [RepoName::parse("owner/repo").unwrap()].into();
        let woken = tokio::time::timeout(Duration::from_millis(10), wakeups.wait(&served));
        assert!(woken.await.is_err());
        assert_eq!(
            deliver(Method::POST, Some(&signature), body.into())
                .await
                .status(),
            StatusCode::NO_CONTENT
        );
        assert_eq!(
            wakeups.wait(&served).await,
            [RepoName::parse("owner/repo").unwrap()]
        );
    }

    #[test]
    fn pkce_rfc_7636_appendix_b() {
        assert_eq!(
            challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn https_cookies_are_secure_and_host_only() {
        let mut response = ().into_response();
        let cookies = Cookies::new(true);
        cookies.set(&mut response, cookies.session, "test", SESSION_TTL);
        assert_eq!(
            response.headers()[header::SET_COOKIE],
            "__Host-mergebot_session=test; Max-Age=43200; Path=/; HttpOnly; SameSite=Lax; Secure"
        );
    }

    #[test]
    fn font_routes_serve_only_the_built_fonts() {
        for font in ["roboto-400", "roboto-500", "roboto-700", "roboto-mono"] {
            assert!(
                font_path(&format!("/fonts/{font}.woff2")).is_some(),
                "{font}"
            );
        }
        for path in [
            "/fonts/",
            "/fonts/roboto.woff2",
            "/fonts/roboto-400.woff2/",
            "/fonts/roboto-400.ttf",
            "/fonts/other.woff2",
            "/fonts/../secrets",
            "/",
        ] {
            assert!(font_path(path).is_none(), "{path}");
        }
    }

    #[test]
    fn repository_routes_accept_only_gitea_name_segments() {
        let (name, number) = parse_path("/Owner/repo-1.0/pulls/42").unwrap();
        assert_eq!(name.to_string(), "owner/repo-1.0");
        assert_eq!(number, RepoPage::Pull(42));
        assert_eq!(
            parse_path("/owner/repo/history").unwrap().1,
            RepoPage::History
        );
        assert_eq!(
            parse_path("/owner/repo/jump/42").unwrap().1,
            RepoPage::Jump(42)
        );
        for path in [
            "/owner/..",
            "/owner/%2f",
            "//owner/repo",
            "/owner/repo/",
            "/owner/repo/pulls/+1",
            "/owner/repo/pulls/1/extra",
            "/owner/repo/history/extra",
            "/owner/repo/jump/0",
            "/owner/repo/jump/+1",
            "/owner/repo/jump/1/extra",
        ] {
            assert!(parse_path(path).is_none(), "{path}");
        }
    }
}
