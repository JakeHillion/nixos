use crate::engine::{Git, Strategy};
use crate::gitea::{
    Api, Branch, FileContents, Permission, Protection, PullRequest, Repo, RepoName, Review, Team,
    User,
};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use globset::{Glob, GlobMatcher};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub strategies: Vec<Strategy>,
    #[serde(default = "default_limit")]
    pub max_speculative: usize,
}

fn default_limit() -> usize {
    5
}

pub async fn config(api: &Api, repo: &RepoName, git_ref: &str) -> Result<Config> {
    let mut url = api.repo(repo, &["contents", ".gitea", "merge-bot.toml"]);
    url.query_pairs_mut().append_pair("ref", git_ref);
    let file: FileContents = api
        .optional(url)
        .await?
        .context("missing .gitea/merge-bot.toml on the default branch")?;
    ensure!(
        file.kind == "file" && file.encoding == "base64",
        "invalid .gitea/merge-bot.toml: expected a regular file"
    );
    let bytes = STANDARD
        .decode(file.content.split_ascii_whitespace().collect::<String>())
        .context("invalid config encoding")?;
    let config = std::str::from_utf8(&bytes).context("invalid config encoding")?;
    let config: Config = toml::from_str(config)
        .map_err(|e| anyhow::anyhow!("invalid .gitea/merge-bot.toml: {}", e.message()))?;
    ensure!(
        config.max_speculative > 0,
        "invalid config: max_speculative must be positive"
    );
    ensure!(
        !config.strategies.is_empty(),
        "invalid config: strategies must not be empty"
    );
    Ok(config)
}

pub fn check_strategy(config: &Config, repo: &Repo, strategy: Strategy) -> Result<()> {
    ensure!(
        config.strategies.contains(&strategy),
        "strategy is disallowed by .gitea/merge-bot.toml"
    );
    ensure!(
        !repo.archived && !repo.mirror && repo.allow_manual_merge,
        "repository is archived, mirrored, or does not allow manual merges"
    );
    Ok(())
}

pub struct Rules {
    protection: Option<Protection>,
    pub checks: Option<Vec<GlobMatcher>>,
    pub bot_can_merge: bool,
}

impl Rules {
    pub async fn load(api: &Api, repo: &RepoName, base: &str) -> Result<Self> {
        let all: Vec<Protection> = api.get(api.repo(repo, &["branch_protections"])).await?;
        let branch: Branch = api.get(api.repo(repo, &["branches", base])).await?;
        ensure!(
            branch.name == base,
            "Gitea returned protection for a different branch"
        );
        let protection = if branch.protected {
            Some(
                all.into_iter()
                    .find(|rule| rule.rule_name == branch.effective_branch_protection_name)
                    .context("Gitea's effective branch protection was not found in the ruleset")?,
            )
        } else {
            ensure!(
                branch.effective_branch_protection_name.is_empty(),
                "inconsistent branch protection metadata"
            );
            None
        };
        let mut checks = None;
        if let Some(rule) = &protection {
            ensure!(
                !rule.require_signed_commits,
                "required signed commits are unsupported"
            );
            ensure!(
                rule.protected_file_patterns.is_empty()
                    && rule.unprotected_file_patterns.is_empty(),
                "protected file patterns are unsupported"
            );
            ensure!(
                !rule.block_on_codeowner_reviews,
                "required code-owner reviews are unsupported"
            );
            for key in rule.other.keys() {
                ensure!(
                    matches!(
                        key.as_str(),
                        "approvals_whitelist_teams"
                            | "approvals_whitelist_username"
                            | "block_admin_merge_override"
                            | "branch_name"
                            | "bypass_allowlist_teams"
                            | "bypass_allowlist_usernames"
                            | "created_at"
                            | "dismiss_stale_approvals"
                            | "enable_approvals_whitelist"
                            | "enable_bypass_allowlist"
                            | "enable_force_push"
                            | "enable_force_push_allowlist"
                            | "enable_push"
                            | "enable_push_whitelist"
                            | "force_push_allowlist_deploy_keys"
                            | "force_push_allowlist_teams"
                            | "force_push_allowlist_usernames"
                            | "ignore_stale_approvals"
                            | "priority"
                            | "push_whitelist_deploy_keys"
                            | "push_whitelist_teams"
                            | "push_whitelist_usernames"
                            | "updated_at"
                    ),
                    "unknown branch protection field {key}"
                );
            }
            if rule.enable_status_check && !rule.status_check_contexts.is_empty() {
                checks = Some(
                    rule.status_check_contexts
                        .iter()
                        .map(|p| {
                            Ok(Glob::new(p)
                                .context("invalid required status glob")?
                                .compile_matcher())
                        })
                        .collect::<Result<_>>()?,
                );
            }
        }
        Ok(Self {
            protection,
            checks,
            bot_can_merge: branch.user_can_merge,
        })
    }

    pub async fn authorize(
        &self,
        api: &Api,
        repo: &RepoName,
        pr_number: u64,
        pr: &PullRequest,
        user: &User,
    ) -> Result<()> {
        require_write(api, repo, user).await?;
        let Some(rule) = &self.protection else {
            return Ok(());
        };
        if rule.enable_merge_whitelist
            && !rule
                .merge_whitelist_usernames
                .iter()
                .any(|name| name.eq_ignore_ascii_case(&user.login))
        {
            let mut allowed = false;
            for team in &rule.merge_whitelist_teams {
                let team: Team = api
                    .get(api.repo(repo, &["teams", team]))
                    .await
                    .context("cannot resolve a merge whitelist team")?;
                if let Some(member) = api
                    .optional::<User>(api.url(&[
                        "teams",
                        &team.id.to_string(),
                        "members",
                        &user.login,
                    ]))
                    .await?
                {
                    ensure!(
                        member.id == user.id,
                        "merge whitelist team lookup returned a different user"
                    );
                    allowed = true;
                    break;
                }
            }
            ensure!(allowed, "commenter is not on the merge whitelist");
        }
        if rule.required_approvals > 0
            || rule.block_on_rejected_reviews
            || rule.block_on_official_review_requests
        {
            let reviews: Vec<Review> = api
                .list(api.repo(repo, &["pulls", &pr_number.to_string(), "reviews"]))
                .await?;
            check_reviews(rule, pr, reviews)?;
        }
        Ok(())
    }

    pub fn check_outdated(&self, git: &Git, main: &str, pr: &PullRequest) -> Result<()> {
        if self
            .protection
            .as_ref()
            .is_some_and(|rule| rule.block_on_outdated_branch)
        {
            ensure!(
                git.ancestor(main, &pr.head.sha)?,
                "PR is outdated: its head does not contain the default branch tip"
            );
        }
        Ok(())
    }
}

pub async fn require_write(api: &Api, repo: &RepoName, user: &User) -> Result<()> {
    let permission: Permission = api
        .optional(api.repo(repo, &["collaborators", &user.login, "permission"]))
        .await?
        .context("commenter lacks write access (Gitea could not find a permission)")?;
    ensure!(
        permission.user.id == user.id,
        "commenter's Gitea identity no longer matches"
    );
    ensure!(
        matches!(permission.permission.as_str(), "write" | "admin" | "owner"),
        "commenter lacks write access"
    );
    Ok(())
}

fn check_reviews(rule: &Protection, pr: &PullRequest, reviews: Vec<Review>) -> Result<()> {
    if rule.block_on_official_review_requests {
        let requests: Vec<_> = reviews
            .iter()
            .filter(|r| r.state == "REQUEST_REVIEW" && !r.dismissed)
            .collect();
        ensure!(
            !requests.iter().any(|r| r.official),
            "an official review request is blocking the PR"
        );
        // Do not infer an outstanding request is unofficial just because the reviews endpoint omitted it.
        ensure!(
            pr.requested_reviewers.iter().all(|user| requests
                .iter()
                .any(|r| r.user.as_ref().is_some_and(|u| u.id == user.id)))
                && pr.requested_reviewers_teams.iter().all(|team| requests
                    .iter()
                    .any(|r| r.team.as_ref().is_some_and(|t| t.id == team.id))),
            "could not verify whether an outstanding review request is official"
        );
    }
    let mut latest = BTreeMap::<u64, Review>::new();
    for review in reviews {
        match review.state.as_str() {
            "APPROVED" | "REQUEST_CHANGES" => {
                let id = review.user.as_ref().context("review has no author")?.id;
                if latest.get(&id).is_none_or(|old| old.id < review.id) {
                    latest.insert(id, review);
                }
            }
            "PENDING" | "COMMENT" | "REQUEST_REVIEW" => {}
            other => bail!("unknown review state {other}"),
        }
    }
    let mut approvals = 0;
    for review in latest.values().filter(|r| r.official && !r.dismissed) {
        if review.state == "REQUEST_CHANGES" && rule.block_on_rejected_reviews {
            bail!("a rejected review is blocking the PR");
        }
        if review.state == "APPROVED" && !review.stale {
            approvals += 1;
        }
    }
    ensure!(
        approvals >= rule.required_approvals,
        "not enough approvals ({approvals}/{})",
        rule.required_approvals
    );
    Ok(())
}

pub fn check_pull(pr: &PullRequest, base: &str) -> Result<()> {
    ensure!(pr.open(), "PR is closed or merged");
    ensure!(
        pr.base.branch == base,
        "PR is not targeting the default branch"
    );
    ensure!(
        !pr.draft && pr.mergeable,
        "PR is not mergeable (draft, conflicting or not yet checked by Gitea)"
    );
    Ok(())
}

/// Gitea's own conditions for deleting a merged PR's head branch.
pub fn check_branch_deletion(
    repo: &Repo,
    pr: &PullRequest,
    branch: &Branch,
    open: &[PullRequest],
) -> Result<()> {
    ensure!(pr.head.repo_id == pr.base.repo_id, "PR is from a fork");
    ensure!(
        pr.head.branch != repo.default_branch,
        "branch is the default branch"
    );
    ensure!(!branch.protected, "branch is protected");
    ensure!(
        branch.commit.id == pr.head.sha,
        "branch has moved since the PR was landed"
    );
    ensure!(
        !open
            .iter()
            .any(|other| other.head.repo_id == pr.head.repo_id
                && other.head.branch == pr.head.branch),
        "another open PR uses the branch"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, from_value, json};

    fn pull(head_repo: u64, branch: &str) -> Value {
        json!({
            "state": "open",
            "merged": false,
            "draft": false,
            "mergeable": true,
            "title": "Feature",
            "body": "",
            "base": {"ref": "main", "sha": "base", "repo_id": 1},
            "head": {"ref": branch, "sha": "head", "repo_id": head_repo},
            "user": {"id": 1, "login": "alice"},
        })
    }

    #[test]
    fn branch_deletion_follows_gitea() {
        let repo: Repo = from_value(json!({
            "full_name": "admin/queue",
            "default_branch": "main",
            "archived": false,
            "mirror": false,
            "allow_manual_merge": true,
            "default_delete_branch_after_merge": true,
            "permissions": {"push": true},
        }))
        .unwrap();
        let branch = |name: &str, protected: bool, sha: &str| -> Branch {
            from_value(json!({
                "name": name,
                "protected": protected,
                "effective_branch_protection_name": "",
                "user_can_merge": true,
                "commit": {"id": sha},
            }))
            .unwrap()
        };
        let check = |pr: Value, branch: &Branch, open: &[Value]| {
            let open: Vec<PullRequest> = open
                .iter()
                .map(|p| from_value(p.clone()).unwrap())
                .collect();
            check_branch_deletion(&repo, &from_value(pr).unwrap(), branch, &open)
                .map_err(|e| e.to_string())
        };
        let feature = branch("feature", false, "head");
        assert_eq!(check(pull(1, "feature"), &feature, &[]), Ok(()));
        assert_eq!(
            check(
                pull(1, "feature"),
                &feature,
                &[pull(2, "feature"), pull(1, "other")]
            ),
            Ok(())
        );
        assert_eq!(
            check(pull(2, "feature"), &feature, &[]),
            Err("PR is from a fork".into())
        );
        assert_eq!(
            check(pull(1, "main"), &branch("main", false, "head"), &[]),
            Err("branch is the default branch".into())
        );
        assert_eq!(
            check(pull(1, "feature"), &branch("feature", true, "head"), &[]),
            Err("branch is protected".into())
        );
        assert_eq!(
            check(pull(1, "feature"), &branch("feature", false, "newer"), &[]),
            Err("branch has moved since the PR was landed".into())
        );
        assert_eq!(
            check(pull(1, "feature"), &feature, &[pull(1, "feature")]),
            Err("another open PR uses the branch".into())
        );
    }
}
