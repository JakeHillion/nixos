use crate::gitea::{RepoName, append};
use anyhow::{Result, anyhow};
use reqwest::Url;
use ring::{digest, hmac};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};
use subtle::ConstantTimeEq;
use tokio::sync::Notify;

// Gitea sends comments on PRs as `pull_request_comment`; commands only apply to PRs.
const EVENTS: [&str; 5] = [
    "pull_request",
    "pull_request_comment",
    "pull_request_sync",
    "push",
    "status",
];
// In a request, `pull_request` selects every `pull_request_*` event and
// `pull_request_only` the event the hook API then lists as `pull_request`.
const REQUEST_EVENTS: [&str; 5] = [
    "pull_request_only",
    "pull_request_comment",
    "pull_request_sync",
    "push",
    "status",
];

pub fn url(public_url: &Url) -> Url {
    append(public_url, &["webhook"])
}

pub fn load_secret(dir: &Path) -> Result<String> {
    let path = dir.join("webhook-secret");
    match fs::read_to_string(&path) {
        Ok(secret) => return Ok(secret),
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|e| anyhow!("generate webhook secret: {e}"))?;
    let secret = hex(&bytes);
    let temporary = path.with_extension("tmp");
    let mut file = File::create(&temporary)?;
    file.write_all(secret.as_bytes())?;
    file.sync_all()?;
    fs::rename(temporary, path)?;
    File::open(dir)?.sync_all()?;
    Ok(secret)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn verify(secret: &str, body: &[u8], signature: Option<&[u8]>) -> bool {
    let key = hmac::Key::new(hmac::HMAC_SHA256, secret.as_bytes());
    let expected = hex(hmac::sign(&key, body).as_ref());
    signature.is_some_and(|signature| bool::from(expected.as_bytes().ct_eq(signature)))
}

fn repository(body: &[u8]) -> Option<RepoName> {
    #[derive(Deserialize)]
    struct Payload {
        repository: Repository,
    }
    #[derive(Deserialize)]
    struct Repository {
        full_name: String,
    }
    let payload: Payload = serde_json::from_slice(body).ok()?;
    RepoName::parse(&payload.repository.full_name).ok()
}

/// Repositories with deliveries not yet acted on. Repeated deliveries for a
/// repository collapse into one entry until the poll loop takes it.
#[derive(Default)]
pub struct Wakeups {
    pending: Mutex<BTreeSet<RepoName>>,
    notify: Notify,
}

impl Wakeups {
    pub fn wake(&self, repo: RepoName) {
        self.pending.lock().unwrap().insert(repo);
        self.notify.notify_one();
    }

    /// Forgets a delivery for a repository that is about to be polled anyway.
    pub fn take(&self, repo: &RepoName) {
        self.pending.lock().unwrap().remove(repo);
    }

    /// Waits for deliveries from any of `repos` and returns those
    /// repositories, discarding deliveries from all others.
    pub async fn wait(&self, repos: &BTreeSet<RepoName>) -> Vec<RepoName> {
        loop {
            let woken: Vec<_> = std::mem::take(&mut *self.pending.lock().unwrap())
                .into_iter()
                .filter(|repo| repos.contains(repo))
                .collect();
            if !woken.is_empty() {
                return woken;
            }
            self.notify.notified().await;
        }
    }
}

pub struct Deliveries {
    pub secret: String,
    pub wakeups: Arc<Wakeups>,
}

impl Deliveries {
    /// Wakes the poll loop for a delivery's repository; false if the
    /// signature is invalid. Only the repository is read from the payload.
    pub fn receive(&self, signature: Option<&[u8]>, event: &str, body: &[u8]) -> bool {
        if !verify(&self.secret, body, signature) {
            tracing::warn!(event, "rejected webhook delivery with an invalid signature");
            return false;
        }
        match repository(body) {
            Some(repo) => {
                tracing::info!(%repo, event, "received webhook");
                self.wakeups.wake(repo);
            }
            None => tracing::warn!(event, "received webhook without a repository"),
        }
        true
    }
}

#[derive(Debug, Deserialize)]
pub struct Hook {
    pub id: u64,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub name: String,
    pub config: BTreeMap<String, String>,
    pub events: Vec<String>,
    pub active: bool,
    #[serde(default)]
    pub branch_filter: String,
}

pub struct Wanted {
    secret: String,
    name: String,
    branch: String,
}

impl Wanted {
    pub fn new(secret: &str, branch: String) -> Self {
        // Gitea neither returns a hook's secret nor lets the hook API change it,
        // so the name carries a fingerprint of the secret, and a hook with
        // another fingerprint is replaced.
        let fingerprint = hex(&digest::digest(&digest::SHA256, secret.as_bytes()).as_ref()[..8]);
        Self {
            secret: secret.to_owned(),
            name: format!("merge-bot {fingerprint}"),
            branch,
        }
    }

    fn current(&self, hook: &Hook) -> bool {
        hook.kind == "gitea" && hook.name == self.name
    }

    fn drifted(&self, hook: &Hook) -> bool {
        let events: BTreeSet<&str> = hook.events.iter().map(String::as_str).collect();
        hook.config.get("content_type").map(String::as_str) != Some("json")
            || events != BTreeSet::from(EVENTS)
            || !hook.active
            || hook.branch_filter != self.branch
    }

    fn edit(&self, url: &str) -> Value {
        json!({
            "name": self.name,
            "active": true,
            "branch_filter": self.branch,
            "events": REQUEST_EVENTS,
            "config": {"url": url, "content_type": "json"},
        })
    }

    fn create(&self, url: &str) -> Value {
        json!({
            "type": "gitea",
            "name": self.name,
            "active": true,
            "branch_filter": self.branch,
            "events": REQUEST_EVENTS,
            "config": {"url": url, "content_type": "json", "secret": self.secret},
        })
    }
}

#[derive(Debug, PartialEq)]
pub enum Change {
    Create(Value),
    Edit(u64, Value),
    Delete(u64),
}

/// The changes that leave exactly one hook delivering to `url` as `wanted`
/// describes, or none without `wanted`. Hooks to other URLs are not touched.
pub fn plan(hooks: &[Hook], url: &str, wanted: Option<&Wanted>) -> Vec<Change> {
    let mut changes = Vec::new();
    let mut kept = false;
    for hook in hooks {
        if hook.config.get("url").map(String::as_str) != Some(url) {
            continue;
        }
        match wanted {
            Some(wanted) if !kept && wanted.current(hook) => {
                kept = true;
                if wanted.drifted(hook) {
                    changes.push(Change::Edit(hook.id, wanted.edit(url)));
                }
            }
            _ => changes.push(Change::Delete(hook.id)),
        }
    }
    if let Some(wanted) = wanted
        && !kept
    {
        changes.push(Change::Create(wanted.create(url)));
    }
    changes
}

#[cfg(test)]
mod tests {
    use super::*;

    const URL: &str = "https://queue.example.test/webhook";

    fn sign(secret: &str, body: &[u8]) -> String {
        hex(hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, secret.as_bytes()), body).as_ref())
    }

    #[test]
    fn signature_must_be_the_bodys_hmac_under_the_secret() {
        let body = br#"{"repository":{"full_name":"owner/repo"}}"#;
        let signature = sign("secret", body);
        assert!(verify("secret", body, Some(signature.as_bytes())));
        assert!(!verify("secret", body, None));
        assert!(!verify("secret", body, Some(b"")));
        assert!(!verify("other", body, Some(signature.as_bytes())));
        assert!(!verify("secret", b"{}", Some(signature.as_bytes())));
        assert!(!verify(
            "secret",
            body,
            Some(signature.to_uppercase().as_bytes())
        ));
        assert!(!verify(
            "secret",
            body,
            Some(&signature.as_bytes()[..signature.len() - 1])
        ));
        assert!(!verify(
            "secret",
            body,
            Some(format!("sha256={signature}").as_bytes())
        ));
    }

    // RFC 4231 test case 2, hex-encoded as Gitea sends it.
    #[test]
    fn signature_matches_rfc_4231() {
        assert!(verify(
            "Jefe",
            b"what do ya want for nothing?",
            Some(b"5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843")
        ));
    }

    #[test]
    fn secret_is_generated_once_and_kept_across_restarts() {
        let dir = tempfile::tempdir().unwrap();
        let secret = load_secret(dir.path()).unwrap();
        assert_eq!(secret.len(), 64);
        assert!(secret.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_eq!(load_secret(dir.path()).unwrap(), secret);
        assert_eq!(
            fs::read_to_string(dir.path().join("webhook-secret")).unwrap(),
            secret
        );
        assert!(!dir.path().join("webhook-secret.tmp").exists());
        let other = tempfile::tempdir().unwrap();
        assert_ne!(load_secret(other.path()).unwrap(), secret);
    }

    fn deliveries() -> Deliveries {
        Deliveries {
            secret: "secret".into(),
            wakeups: Arc::default(),
        }
    }

    fn repo(name: &str) -> RepoName {
        RepoName::parse(name).unwrap()
    }

    fn pending(wakeups: &Wakeups) -> Vec<String> {
        wakeups
            .pending
            .lock()
            .unwrap()
            .iter()
            .map(ToString::to_string)
            .collect()
    }

    #[test]
    fn only_signed_deliveries_wake_their_repository() {
        let deliveries = deliveries();
        let body = br#"{"action":"created","repository":{"full_name":"Owner/Repo","id":1}}"#;
        assert!(!deliveries.receive(Some(sign("other", body).as_bytes()), "push", body));
        assert!(!deliveries.receive(None, "push", body));
        assert!(pending(&deliveries.wakeups).is_empty());
        assert!(deliveries.receive(Some(sign("secret", body).as_bytes()), "push", body));
        assert_eq!(pending(&deliveries.wakeups), ["owner/repo"]);
    }

    #[test]
    fn signed_deliveries_without_a_valid_repository_wake_nothing() {
        let deliveries = deliveries();
        for body in [
            &b"{}"[..],
            b"not json",
            br#"{"repository":{"full_name":"../x"}}"#,
        ] {
            assert!(deliveries.receive(Some(sign("secret", body).as_bytes()), "push", body));
        }
        assert!(pending(&deliveries.wakeups).is_empty());
    }

    #[tokio::test]
    async fn wait_returns_coalesced_served_repositories_and_drops_the_rest() {
        let wakeups = Arc::new(Wakeups::default());
        let served = BTreeSet::from([repo("owner/a"), repo("owner/b")]);
        for name in ["owner/a", "owner/a", "other/x", "owner/b", "owner/a"] {
            wakeups.wake(repo(name));
        }
        assert_eq!(
            wakeups.wait(&served).await,
            [repo("owner/a"), repo("owner/b")]
        );
        assert!(pending(&wakeups).is_empty());

        // A stale permit with nothing pending must not end the wait.
        wakeups.wake(repo("other/x"));
        let waiter = tokio::spawn({
            let wakeups = wakeups.clone();
            async move { wakeups.wait(&served).await }
        });
        tokio::task::yield_now().await;
        assert!(!waiter.is_finished());
        wakeups.wake(repo("owner/b"));
        assert_eq!(waiter.await.unwrap(), [repo("owner/b")]);
    }

    #[tokio::test]
    async fn a_repository_polled_anyway_is_not_woken_again() {
        let wakeups = Wakeups::default();
        let served = BTreeSet::from([repo("owner/a"), repo("owner/b")]);
        wakeups.wake(repo("owner/a"));
        wakeups.wake(repo("owner/b"));
        wakeups.take(&repo("owner/a"));
        assert_eq!(wakeups.wait(&served).await, [repo("owner/b")]);
    }

    fn hook(id: u64, url: &str, wanted: &Wanted) -> Hook {
        Hook {
            id,
            kind: "gitea".into(),
            name: wanted.name.clone(),
            config: BTreeMap::from([
                ("url".into(), url.into()),
                ("content_type".into(), "json".into()),
            ]),
            events: EVENTS.iter().rev().map(|e| e.to_string()).collect(),
            active: true,
            branch_filter: wanted.branch.clone(),
        }
    }

    fn wanted() -> Wanted {
        Wanted::new("secret", "main".into())
    }

    #[test]
    fn missing_hook_is_created_with_the_secret() {
        let wanted = wanted();
        let other = hook(1, "https://ci.example.test/hook", &wanted);
        let [Change::Create(body)] = &plan(&[other], URL, Some(&wanted))[..] else {
            panic!("expected a single create");
        };
        assert_eq!(
            *body,
            json!({
                "type": "gitea",
                "name": wanted.name,
                "active": true,
                "branch_filter": "main",
                "events": ["pull_request_only", "pull_request_comment", "pull_request_sync", "push", "status"],
                "config": {"url": URL, "content_type": "json", "secret": "secret"},
            })
        );
    }

    #[test]
    fn matching_hook_is_left_alone() {
        let wanted = wanted();
        assert_eq!(plan(&[hook(3, URL, &wanted)], URL, Some(&wanted)), []);
    }

    #[test]
    fn drifted_hook_is_corrected_in_place() {
        let wanted = wanted();
        let drifts: [fn(&mut Hook); 5] = [
            |h| h.active = false,
            |h| h.branch_filter = "*".into(),
            |h| h.events.retain(|e| e != "status"),
            |h| h.events.push("issues".into()),
            |h| {
                h.config.insert("content_type".into(), "form".into());
            },
        ];
        for drift in drifts {
            let mut hook = hook(4, URL, &wanted);
            drift(&mut hook);
            assert_eq!(
                plan(&[hook], URL, Some(&wanted)),
                [Change::Edit(
                    4,
                    json!({
                        "name": wanted.name,
                        "active": true,
                        "branch_filter": "main",
                        "events": ["pull_request_only", "pull_request_comment", "pull_request_sync", "push", "status"],
                        "config": {"url": URL, "content_type": "json"},
                    })
                )]
            );
        }
    }

    #[test]
    fn hook_with_another_secret_is_replaced() {
        let wanted = wanted();
        let old = hook(5, URL, &Wanted::new("old", "main".into()));
        let [Change::Delete(5), Change::Create(body)] = &plan(&[old], URL, Some(&wanted))[..]
        else {
            panic!("expected the hook to be replaced");
        };
        assert_eq!(body["config"]["secret"], "secret");
        let mut renamed = hook(6, URL, &wanted);
        renamed.kind = "slack".into();
        assert!(matches!(
            &plan(&[renamed], URL, Some(&wanted))[..],
            [Change::Delete(6), Change::Create(_)]
        ));
    }

    #[test]
    fn duplicates_are_removed_and_other_hooks_untouched() {
        let wanted = wanted();
        let hooks = [
            hook(1, "https://ci.example.test/hook", &wanted),
            hook(2, URL, &Wanted::new("old", "main".into())),
            hook(3, URL, &wanted),
            hook(4, URL, &wanted),
            hook(5, "https://queue.example.test/webhook/", &wanted),
        ];
        assert_eq!(
            plan(&hooks, URL, Some(&wanted)),
            [Change::Delete(2), Change::Delete(4)]
        );
    }

    #[test]
    fn hooks_are_removed_when_the_repository_is_no_longer_served() {
        let wanted = wanted();
        let hooks = [
            hook(1, "https://ci.example.test/hook", &wanted),
            hook(2, URL, &wanted),
        ];
        assert_eq!(plan(&hooks, URL, None), [Change::Delete(2)]);
        assert_eq!(plan(&hooks[..1], URL, None), []);
    }

    #[test]
    fn hooks_parse_from_the_gitea_api() {
        let hooks: Vec<Hook> = serde_json::from_str(
            r#"[{"id":7,"name":"","type":"gitea","branch_filter":"main","config":{"content_type":"json","url":"https://queue.example.test/webhook"},"events":["status","push"],"authorization_header":"","active":true,"updated_at":"2026-01-01T00:00:00Z","created_at":"2026-01-01T00:00:00Z"}]"#,
        )
        .unwrap();
        assert_eq!(hooks[0].id, 7);
        assert_eq!(hooks[0].config["url"], URL);
    }

    #[test]
    fn hook_url_is_under_the_public_origin() {
        assert_eq!(
            url(&Url::parse("https://queue.example.test").unwrap()).as_str(),
            URL
        );
    }
}
