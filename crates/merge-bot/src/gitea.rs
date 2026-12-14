use anyhow::{Context, Result, bail, ensure};
use reqwest::{Client, Method, Response, StatusCode, Url, header};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::time::Duration;

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct RepoName {
    pub owner: String,
    pub name: String,
}

impl RepoName {
    pub fn parse(name: &str) -> Result<Self> {
        let (owner, name) = name.split_once('/').context("expected owner/name")?;
        for part in [owner, name] {
            ensure!(
                !part.is_empty()
                    && part != "."
                    && part != ".."
                    && part
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)),
                "invalid repository name"
            );
        }
        Ok(Self {
            owner: owner.to_ascii_lowercase(),
            name: name.to_ascii_lowercase(),
        })
    }

    pub fn git_url(&self, base: &Url) -> Url {
        append(base, &[&self.owner, &format!("{}.git", self.name)])
    }
}

impl std::fmt::Display for RepoName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}", self.owner, self.name)
    }
}

pub fn append(base: &Url, parts: &[&str]) -> Url {
    let mut url = base.clone();
    url.path_segments_mut()
        .expect("validated URL")
        .pop_if_empty()
        .extend(parts);
    url
}

pub fn api_url(base: &Url, parts: &[&str]) -> Url {
    append(&append(base, &["api", "v1"]), parts)
}

pub fn repo_url(base: &Url, name: &RepoName) -> Url {
    api_url(base, &["repos", &name.owner, &name.name])
}

pub struct Api {
    pub base: Url,
    pub token: String,
    client: Client,
}

impl Api {
    pub fn new(base: Url, token: String) -> Result<Self> {
        let mut auth = header::HeaderValue::from_str(&format!("token {token}"))?;
        auth.set_sensitive(true);
        let mut headers = header::HeaderMap::new();
        headers.insert(header::AUTHORIZATION, auth);
        let client = Client::builder()
            .default_headers(headers)
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(20))
            .build()?;
        Ok(Self {
            base,
            token,
            client,
        })
    }

    pub fn url(&self, parts: &[&str]) -> Url {
        api_url(&self.base, parts)
    }

    pub fn repo(&self, name: &RepoName, parts: &[&str]) -> Url {
        append(&repo_url(&self.base, name), parts)
    }

    async fn request(
        &self,
        method: Method,
        url: Url,
        body: Option<Value>,
    ) -> Result<Option<Response>> {
        let label = format!("{method} {}", url.path());
        let mut req = self.client.request(method, url);
        if let Some(body) = body {
            req = req.json(&body);
        }
        let response = req
            .send()
            .await
            .map_err(|e| e.without_url())
            .with_context(|| label.clone())?;
        match response.status() {
            StatusCode::NOT_FOUND => Ok(None),
            status if status.is_success() => Ok(Some(response)),
            status => bail!("{label}: HTTP {status}"),
        }
    }

    pub async fn optional<T: DeserializeOwned>(&self, url: Url) -> Result<Option<T>> {
        let label = format!("GET {}", url.path());
        let Some(response) = self.request(Method::GET, url, None).await? else {
            return Ok(None);
        };
        Ok(Some(
            response
                .json()
                .await
                .map_err(|e| e.without_url())
                .with_context(|| label)?,
        ))
    }

    pub async fn get<T: DeserializeOwned>(&self, url: Url) -> Result<T> {
        let label = format!("GET {}", url.path());
        self.optional(url)
            .await?
            .with_context(|| format!("{label}: HTTP 404"))
    }

    pub async fn list<T: DeserializeOwned>(&self, url: Url) -> Result<Vec<T>> {
        let mut result = Vec::new();
        for page in 1.. {
            let mut next = url.clone();
            next.query_pairs_mut()
                .append_pair("page", &page.to_string())
                .append_pair("limit", "50");
            let items: Vec<T> = self.get(next).await?;
            if items.is_empty() {
                return Ok(result);
            }
            result.extend(items);
            ensure!(
                page < 10_000,
                "pagination did not terminate for {}",
                url.path()
            );
        }
        unreachable!()
    }

    pub async fn delete(&self, url: Url) -> Result<()> {
        self.request(Method::DELETE, url, None).await?;
        Ok(())
    }

    pub async fn post(&self, url: Url, body: Value) -> Result<()> {
        self.send(Method::POST, url, body).await
    }

    pub async fn patch(&self, url: Url, body: Value) -> Result<()> {
        self.send(Method::PATCH, url, body).await
    }

    async fn send(&self, method: Method, url: Url, body: Value) -> Result<()> {
        let label = format!("{method} {}", url.path());
        self.request(method, url, Some(body))
            .await?
            .with_context(|| format!("{label}: HTTP 404"))?;
        Ok(())
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct User {
    pub id: u64,
    pub login: String,
    #[serde(default)]
    pub full_name: String,
    #[serde(default)]
    pub email: String,
}

#[derive(Deserialize)]
pub struct Repo {
    pub full_name: String,
    pub default_branch: String,
    pub archived: bool,
    pub mirror: bool,
    pub allow_manual_merge: bool,
    pub default_delete_branch_after_merge: bool,
    pub permissions: Permissions,
}

#[derive(Deserialize)]
pub struct Permissions {
    pub push: bool,
    #[serde(default)]
    pub admin: bool,
}

#[derive(Deserialize)]
pub struct Branch {
    pub name: String,
    pub protected: bool,
    pub effective_branch_protection_name: String,
    pub user_can_merge: bool,
    pub commit: BranchCommit,
}

#[derive(Deserialize)]
pub struct BranchCommit {
    pub id: String,
}

#[derive(Deserialize)]
pub struct PullRequest {
    #[serde(default)]
    pub number: u64,
    pub state: String,
    pub merged: bool,
    pub draft: bool,
    pub mergeable: bool,
    pub title: String,
    #[serde(default)]
    pub html_url: String,
    pub body: String,
    pub base: PrRef,
    pub head: PrRef,
    pub user: User,
    #[serde(default, deserialize_with = "null_list")]
    pub requested_reviewers: Vec<User>,
    #[serde(default, deserialize_with = "null_list")]
    pub requested_reviewers_teams: Vec<Team>,
    #[serde(default)]
    pub merge_commit_sha: Option<String>,
}

impl PullRequest {
    pub fn open(&self) -> bool {
        self.state == "open" && !self.merged
    }
}

#[derive(Deserialize)]
pub struct PrRef {
    pub sha: String,
    #[serde(rename = "ref")]
    pub branch: String,
    pub repo_id: u64,
}

#[derive(Deserialize)]
pub struct Comment {
    pub id: u64,
    pub user: Option<User>,
    pub body: String,
    pub issue_url: String,
    pub pull_request_url: String,
    pub html_url: String,
    pub created_at: String,
    pub updated_at: String,
}

impl Comment {
    pub fn item(&self) -> Result<(u64, bool)> {
        // The repository-wide endpoint can leave issue_url empty in Gitea 28.4.
        [&self.pull_request_url, &self.html_url, &self.issue_url]
            .into_iter()
            .find_map(|url| {
                let url = Url::parse(url).ok()?;
                let mut path = url.path_segments()?.rev();
                let number = path.next()?.parse().ok()?;
                match path.next()? {
                    "issues" => Some((number, false)),
                    "pulls" => Some((number, true)),
                    _ => None,
                }
            })
            .context("Gitea comment has no issue or PR number")
    }
}

#[derive(Deserialize)]
pub struct FileContents {
    #[serde(rename = "type")]
    pub kind: String,
    pub encoding: String,
    pub content: String,
}

#[derive(Deserialize)]
pub struct Permission {
    pub permission: String,
    pub user: User,
}

#[derive(Deserialize)]
pub struct Review {
    pub id: u64,
    pub user: Option<User>,
    pub team: Option<Team>,
    pub state: String,
    pub official: bool,
    pub stale: bool,
    pub dismissed: bool,
}

#[derive(Deserialize)]
pub struct Team {
    pub id: u64,
}

#[derive(Deserialize)]
pub struct CombinedStatus {
    pub sha: String,
    pub state: String,
    pub total_count: usize,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Status {
    pub id: u64,
    pub context: String,
    pub status: String,
    #[serde(default)]
    pub target_url: String,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
}

#[derive(Deserialize)]
pub struct Protection {
    pub rule_name: String,
    pub enable_merge_whitelist: bool,
    #[serde(deserialize_with = "null_list")]
    pub merge_whitelist_usernames: Vec<String>,
    #[serde(deserialize_with = "null_list")]
    pub merge_whitelist_teams: Vec<String>,
    pub required_approvals: usize,
    pub block_on_rejected_reviews: bool,
    pub block_on_official_review_requests: bool,
    pub block_on_outdated_branch: bool,
    pub block_on_codeowner_reviews: bool,
    pub require_signed_commits: bool,
    pub protected_file_patterns: String,
    pub unprotected_file_patterns: String,
    pub enable_status_check: bool,
    #[serde(deserialize_with = "null_list")]
    pub status_check_contexts: Vec<String>,
    #[serde(flatten)]
    pub other: std::collections::BTreeMap<String, Value>,
}

fn null_list<'de, D, T>(d: D) -> Result<Vec<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Ok(Option::<Vec<T>>::deserialize(d)?.unwrap_or_default())
}
