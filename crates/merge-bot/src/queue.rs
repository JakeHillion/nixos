use crate::engine::Strategy;
use crate::gitea::{PullRequest, Status};
use globset::GlobMatcher;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Entry {
    pub number: u64,
    pub head: String,
    pub base: String,
    pub user_id: u64,
    pub username: String,
    pub strategy: Strategy,
    pub command: u64,
    pub built: Option<Built>,
    #[serde(flatten)]
    pub journey: Journey,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr: Option<PrInfo>,
    /// The PR whose head branch is this PR's base, for a stacked PR.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<Parent>,
    /// Why the entry must leave: the PR it is stacked on left without landing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orphaned: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Parent {
    pub number: u64,
    /// The parent's head when this PR was queued: this PR adds what lies past it.
    pub head: String,
}

/// Indices of the entries ahead of `index` that it is stacked on, front first.
pub fn ancestors(entries: &[Entry], index: usize) -> Vec<usize> {
    let mut found = Vec::new();
    let mut current = index;
    while let Some(parent) = &entries[current].parent
        && let Some(position) = entries[..current]
            .iter()
            .position(|e| e.number == parent.number)
    {
        found.push(position);
        current = position;
    }
    found.reverse();
    found
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Journey {
    pub requested_at: Option<u64>,
    pub queued_at: Option<u64>,
    pub position: Option<usize>,
    pub head_checks: Option<CheckReport>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub moves: Vec<QueueMove>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct QueueMove {
    pub at: u64,
    pub user: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PrInfo {
    pub title: String,
    pub author: String,
    pub html_url: String,
}

impl From<&PullRequest> for PrInfo {
    fn from(pr: &PullRequest) -> Self {
        Self {
            title: pr.title.clone(),
            author: pr.user.login.clone(),
            html_url: pr.html_url.clone(),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Built {
    pub parent: String,
    pub sha: String,
    /// Unix time the queue commit was built, when its checks were first expected.
    #[serde(default)]
    pub at: Option<u64>,
    pub checks: Option<CheckReport>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct CheckReport {
    pub sha: String,
    pub at: u64,
    pub state: CheckState,
    pub statuses: Vec<CheckStatus>,
    pub missing: Vec<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckState {
    Pending,
    Passed,
    Failed,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct CheckStatus {
    pub status: Status,
    pub started_at: Option<u64>,
}

impl CheckReport {
    pub fn new(sha: &str, check: &Check, statuses: &[Status], at: u64) -> Self {
        let mut contexts = BTreeMap::<_, Vec<_>>::new();
        for status in statuses {
            contexts.entry(&status.context).or_default().push(status);
        }
        let statuses = contexts
            .into_values()
            .map(|mut history| {
                history.sort_unstable_by_key(|s| std::cmp::Reverse(s.id));
                let latest = history[0];
                // Gitea appends statuses; only use pending updates from this attempt.
                let started_at = history[1..]
                    .iter()
                    .take_while(|s| is_running(&s.status))
                    .filter_map(|s| timestamp(&s.created_at))
                    .chain(
                        is_running(&latest.status)
                            .then(|| timestamp(&latest.created_at))
                            .flatten(),
                    )
                    .min();
                CheckStatus {
                    status: latest.clone(),
                    started_at,
                }
            })
            .collect();
        Self {
            sha: sha.to_owned(),
            at,
            state: match check {
                Check::Passed => CheckState::Passed,
                Check::Failed(_) => CheckState::Failed,
                _ => CheckState::Pending,
            },
            statuses,
            missing: match check {
                Check::Missing(contexts) => contexts.clone(),
                _ => Vec::new(),
            },
        }
    }
}

pub fn is_running(status: &str) -> bool {
    matches!(status, "pending" | "running")
}

pub fn timestamp(value: &Option<String>) -> Option<u64> {
    chrono::DateTime::parse_from_rfc3339(value.as_deref()?)
        .ok()?
        .timestamp()
        .try_into()
        .ok()
}

#[derive(Debug, PartialEq, Eq)]
pub enum Check {
    Waiting,
    /// No status matched these required contexts; empty when nothing reported at all.
    Missing(Vec<String>),
    Passed,
    Failed(Failure),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub reason: String,
    pub target_url: Option<String>,
}

impl From<String> for Failure {
    fn from(reason: String) -> Self {
        Self {
            reason,
            target_url: None,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    Wait,
    LandFirst,
    Eject(usize, Failure),
}

pub fn decide(checks: &[Check]) -> Action {
    for (index, check) in checks.iter().enumerate() {
        if let Check::Failed(reason) = check {
            return Action::Eject(index, reason.clone());
        }
    }
    if checks.first() == Some(&Check::Passed) {
        Action::LandFirst
    } else {
        Action::Wait
    }
}

pub fn failure(status: &Status) -> Failure {
    Failure {
        reason: format!("required check `{}` {}", status.context, status.status),
        target_url: (!status.target_url.is_empty()).then(|| status.target_url.clone()),
    }
}

pub fn latest_statuses(statuses: &[Status]) -> BTreeMap<&str, &Status> {
    let mut latest = BTreeMap::<&str, &Status>::new();
    for status in statuses {
        if latest
            .get(status.context.as_str())
            .is_none_or(|old| old.id < status.id)
        {
            latest.insert(&status.context, status);
        }
    }
    latest
}

pub fn required_checks(patterns: &[GlobMatcher], statuses: &[Status]) -> Check {
    let latest = latest_statuses(statuses);
    let mut passed = true;
    let mut missing = Vec::new();
    for pattern in patterns {
        let mut matched = false;
        for (context, status) in &latest {
            if !pattern.is_match(context) {
                continue;
            }
            matched = true;
            match status.status.as_str() {
                "error" | "failure" => return Check::Failed(failure(status)),
                // A job its triggers or conditions ruled out; GitHub and Gitea pass these too.
                "success" | "skipped" => {}
                _ => passed = false,
            }
        }
        if !matched {
            missing.push(pattern.glob().glob().to_owned());
        }
        passed &= matched;
    }
    if passed {
        Check::Passed
    } else if !missing.is_empty() {
        Check::Missing(missing)
    } else {
        Check::Waiting
    }
}

pub const MISSING_TIMEOUT: Duration = Duration::from_secs(12 * 60 * 60);

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Fails a check whose required statuses have not appeared within [`MISSING_TIMEOUT`] of
/// `built`, and otherwise treats missing statuses as still pending.
pub fn expire(check: Check, built: u64, now: u64) -> Check {
    match check {
        Check::Missing(contexts) if now.saturating_sub(built) >= MISSING_TIMEOUT.as_secs() => {
            let hours = MISSING_TIMEOUT.as_secs() / 3600;
            Check::Failed(
                (if contexts.is_empty() {
                    format!("no checks reported within {hours} hours")
                } else {
                    let contexts: Vec<String> = contexts.iter().map(|c| format!("`{c}`")).collect();
                    format!(
                        "required checks {} never reported within {hours} hours",
                        contexts.join(", ")
                    )
                })
                .into(),
            )
        }
        Check::Missing(_) => Check::Waiting,
        check => check,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use globset::Glob;

    #[test]
    fn only_a_passing_prefix_can_land_and_a_later_failure_can_eject() {
        assert_eq!(decide(&[Check::Waiting, Check::Passed]), Action::Wait);
        assert_eq!(
            decide(&[Check::Passed, Check::Waiting, Check::Passed]),
            Action::LandFirst
        );
        assert_eq!(
            decide(&[
                Check::Waiting,
                Check::Failed("ci/test".to_owned().into()),
                Check::Passed
            ]),
            Action::Eject(1, "ci/test".to_owned().into())
        );
        assert_eq!(decide(&[]), Action::Wait);
    }

    #[test]
    fn required_patterns_wait_for_a_match_pass_skips_and_take_latest_status_per_context() {
        fn status(id: u64, context: &str, status: &str) -> Status {
            Status {
                id,
                context: context.into(),
                status: status.into(),
                target_url: "https://ci.example.test".into(),
                ..Status::default()
            }
        }
        let compile = |p| Glob::new(p).unwrap().compile_matcher();
        let required = [compile("ci/*"), compile("review")];
        let mut statuses = vec![
            status(2, "ci/tests", "success"),
            status(1, "ci/tests", "failure"),
            status(1, "unrelated", "error"),
        ];
        assert_eq!(
            required_checks(&required, &statuses),
            Check::Missing(vec!["review".into()])
        );
        statuses.push(status(1, "review", "skipped"));
        assert_eq!(required_checks(&required, &statuses), Check::Passed);
        statuses.push(status(3, "ci/tests", "error"));
        assert_eq!(
            required_checks(&required, &statuses),
            Check::Failed(Failure {
                reason: "required check `ci/tests` error".into(),
                target_url: Some("https://ci.example.test".into()),
            })
        );
    }

    #[test]
    fn missing_checks_fail_only_after_the_timeout() {
        let limit = MISSING_TIMEOUT.as_secs();
        let missing = || Check::Missing(vec!["ci/*".into()]);
        assert_eq!(expire(missing(), 100, 100 + limit - 1), Check::Waiting);
        assert_eq!(
            expire(missing(), 100, 100 + limit),
            Check::Failed(
                "required checks `ci/*` never reported within 12 hours"
                    .to_owned()
                    .into()
            )
        );
        assert_eq!(
            expire(Check::Missing(Vec::new()), 0, limit),
            Check::Failed("no checks reported within 12 hours".to_owned().into())
        );
        assert_eq!(expire(Check::Waiting, 0, limit), Check::Waiting);
        assert_eq!(expire(Check::Passed, 0, limit), Check::Passed);
    }
}
