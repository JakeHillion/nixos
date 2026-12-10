use crate::engine::Strategy;
use crate::gitea::Status;
use globset::GlobMatcher;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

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
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Built {
    pub parent: String,
    pub sha: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Check {
    Waiting,
    Passed,
    Failed(String),
}

#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    Wait,
    LandFirst,
    Eject(usize, String),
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

pub fn failure(status: &Status) -> String {
    let mut message = format!("required check `{}` {}", status.context, status.status);
    if !status.target_url.is_empty() {
        message.push_str(&format!(" ({})", status.target_url));
    }
    message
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
    for pattern in patterns {
        let mut matched = false;
        for (context, status) in &latest {
            if !pattern.is_match(context) {
                continue;
            }
            matched = true;
            match status.status.as_str() {
                "error" | "failure" => return Check::Failed(failure(status)),
                "success" => {}
                _ => passed = false,
            }
        }
        passed &= matched;
    }
    if passed {
        Check::Passed
    } else {
        Check::Waiting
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
                Check::Failed("ci/test".into()),
                Check::Passed
            ]),
            Action::Eject(1, "ci/test".into())
        );
        assert_eq!(decide(&[]), Action::Wait);
    }

    #[test]
    fn required_patterns_wait_for_a_match_and_take_latest_status_per_context() {
        fn status(id: u64, context: &str, status: &str) -> Status {
            Status {
                id,
                context: context.into(),
                status: status.into(),
                target_url: "https://ci.example.test".into(),
            }
        }
        let compile = |p| Glob::new(p).unwrap().compile_matcher();
        let required = [compile("ci/*"), compile("review")];
        let mut statuses = vec![
            status(2, "ci/tests", "success"),
            status(1, "ci/tests", "failure"),
            status(1, "unrelated", "error"),
        ];
        assert_eq!(required_checks(&required, &statuses), Check::Waiting);
        statuses.push(status(1, "review", "success"));
        assert_eq!(required_checks(&required, &statuses), Check::Passed);
        statuses.push(status(3, "ci/tests", "error"));
        assert_eq!(
            required_checks(&required, &statuses),
            Check::Failed("required check `ci/tests` error (https://ci.example.test)".into())
        );
    }
}
