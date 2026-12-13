use crate::engine::{Applied, Pull, Strategy};
use crate::gitea::{
    Api, Branch, CombinedStatus, Comment, PullRequest, Repo, RepoName, Status, User, append,
};
use crate::policy::{self, Config, Rules};
use crate::queue::{self, Action, Built, Check, Entry, Failure};
use crate::remote::{Queue, Remote, email};
use crate::state::{Ack, Notice, Outcome, Pending, State};
use crate::web::{ChecksView, RepoView, Snapshots};
use anyhow::{Context, Result, bail, ensure};
use serde_json::json;
use std::collections::BTreeMap;
use std::{path::PathBuf, sync::Arc};

pub struct Bot {
    pub api: Api,
    pub user: User,
    pub root: PathBuf,
    pub cache: PathBuf,
    pub public_url: Option<reqwest::Url>,
    pub snapshots: Option<Snapshots>,
}

struct Poll<'a> {
    bot: &'a Bot,
    name: &'a RepoName,
    remote: Remote,
    path: PathBuf,
    state: State,
    branch: Option<String>,
    checks: BTreeMap<u64, ChecksView>,
}

impl Bot {
    pub async fn discover(&self) -> Result<Vec<RepoName>> {
        let repos: Vec<Repo> = self.api.list(self.api.url(&["user", "repos"])).await?;
        let mut names = Vec::new();
        for repo in repos {
            if !repo.permissions.push || repo.archived || repo.mirror {
                continue;
            }
            let name = RepoName::parse(&repo.full_name)?;
            let mut url = self
                .api
                .repo(&name, &["contents", ".gitea", "merge-bot.toml"]);
            url.query_pairs_mut()
                .append_pair("ref", &repo.default_branch);
            match self.api.optional::<serde_json::Value>(url).await {
                Ok(Some(_)) => names.push(name),
                Ok(None) => {}
                Err(error) => {
                    tracing::warn!(repo = %name, %error, "cannot check repository opt-in")
                }
            }
        }
        Ok(names)
    }

    pub async fn poll(&self, name: &RepoName) -> Result<()> {
        let dir = self.root.join(&name.owner).join(&name.name);
        std::fs::create_dir_all(&dir)?;
        let path = dir.join("queue.json");
        let remote = Remote::open(
            &self.cache.join(&name.owner).join(&name.name),
            &self.api,
            name,
            &self.user,
        )?;
        let mut poll = Poll {
            bot: self,
            name,
            remote,
            state: State::load(&path)?.unwrap_or_default(),
            path,
            branch: None,
            checks: BTreeMap::new(),
        };
        let result = poll.run().await;
        if let Some(snapshots) = &self.snapshots
            && let Some(branch) = poll
                .branch
                .or_else(|| poll.state.base.map(|(branch, _)| branch))
        {
            let view = RepoView {
                branch,
                entries: poll.state.entries,
                history: poll.state.history,
                checks: poll.checks,
            };
            snapshots
                .write()
                .unwrap()
                .insert(name.clone(), Arc::new(view));
        }
        result
    }
}

impl Poll<'_> {
    async fn run(&mut self) -> Result<()> {
        let comments = self.comments().await?;
        if !self.path.exists() {
            self.state = State::recover(&comments, self.bot.user.id)?;
            self.save()?;
        }
        self.flush().await?;
        let repo = self.repo().await;
        let base = match &repo {
            Ok(repo) => {
                self.branch = Some(repo.default_branch.clone());
                self.remote.fetch(&repo.default_branch)
            }
            Err(error) => Err(anyhow::anyhow!("cannot read Gitea repository: {error:#}")),
        };
        if let (Ok(repo), Ok(base)) = (&repo, &base) {
            self.finish_pending(repo, base).await?;
        }
        for comment in comments {
            if comment.id <= self.state.cursor {
                continue;
            }
            if !self.state.recovered_commands.contains(&comment.id) {
                self.command(
                    &comment,
                    repo.as_ref().ok(),
                    base.as_ref().ok().map(String::as_str),
                )
                .await?;
            }
            self.state.advance(&comment)?;
            // Commit the cursor and command's effects before posting the acknowledgement.
            if self.state.notice.is_some() {
                self.save()?;
                self.flush().await?;
            }
        }
        self.save()?;
        self.reconcile(&repo?, &base?).await
    }

    fn notice(&self, number: u64, ack: &Ack, text: &str) -> Result<Notice> {
        if let Some(base) = &self.bot.public_url
            && !matches!(ack, Ack::Refuse { .. })
        {
            let url = append(
                base,
                &[
                    &self.name.owner,
                    &self.name.name,
                    "pulls",
                    &number.to_string(),
                ],
            );
            return Notice::new(
                number,
                ack,
                &format!("{text}\n\n[View in the merge queue](<{url}>)"),
            );
        }
        Notice::new(number, ack, text)
    }

    fn api(&self) -> &Api {
        &self.bot.api
    }
    fn save(&self) -> Result<()> {
        self.state.save(&self.path)
    }

    async fn comments(&self) -> Result<Vec<Comment>> {
        let mut url = self.api().repo(self.name, &["issues", "comments"]);
        if let Some(since) = &self.state.since {
            url.query_pairs_mut().append_pair("since", since);
        }
        let mut comments: Vec<Comment> = self.api().list(url).await?;
        comments.sort_by_key(|c| c.id);
        comments.dedup_by_key(|c| c.id);
        Ok(comments)
    }

    async fn repo(&self) -> Result<Repo> {
        self.api().get(self.api().repo(self.name, &[])).await
    }

    async fn pull(&self, number: u64) -> Result<Option<PullRequest>> {
        self.api()
            .optional(self.api().repo(self.name, &["pulls", &number.to_string()]))
            .await
    }

    async fn flush(&mut self) -> Result<()> {
        if let Some(notice) = &self.state.notice {
            let url = self.api().repo(
                self.name,
                &["issues", &notice.number.to_string(), "comments"],
            );
            let comments: Vec<Comment> = self.api().get(url.clone()).await?;
            if !comments
                .iter()
                .any(|c| notice.already_sent(c, self.bot.user.id))
            {
                self.api().post(url, json!({"body": notice.body})).await?;
            }
            self.state.notice = None;
            self.save()?;
        }
        Ok(())
    }

    async fn command(
        &mut self,
        comment: &Comment,
        repo: Option<&Repo>,
        base: Option<&str>,
    ) -> Result<()> {
        let Some(user) = &comment.user else {
            return Ok(());
        };
        if user.id == self.bot.user.id || comment.updated_at != comment.created_at {
            return Ok(());
        }
        let mut words = comment.body.split_whitespace();
        let Some(mention) = words.next().and_then(|word| word.strip_prefix('@')) else {
            return Ok(());
        };
        if !mention.eq_ignore_ascii_case(&self.bot.user.login) {
            return Ok(());
        }
        let verb = words.next().unwrap_or_default();
        let (number, is_pr) = comment.item()?;
        tracing::info!(
            repo = %self.name,
            pr = number,
            comment = comment.id,
            user = user.login,
            command = verb,
            "received command"
        );
        let pr = match self.pull(number).await {
            Ok(Some(pr)) => pr,
            Ok(None) => return Ok(()),
            Err(error) if is_pr => {
                tracing::info!(repo = %self.name, pr = number, comment = comment.id, error = %format!("{error:#}"), "refused command");
                self.state.notice = Some(Notice::new(
                    number,
                    &Ack::Refuse {
                        command: comment.id,
                    },
                    &format!("Refused: could not check the PR: {error:#}."),
                )?);
                return Ok(());
            }
            Err(error) => return Err(error),
        };
        if !pr.open() {
            return Ok(());
        }
        let result = if words.next().is_some() {
            Err(anyhow::anyhow!("expected exactly one strategy or `cancel`"))
        } else if verb == "cancel" {
            self.cancel(user, number, comment.id, &pr).await
        } else {
            self.enqueue(Enqueue {
                verb,
                number,
                command: comment.id,
                pr: &pr,
                user,
                repo,
                base,
            })
            .await
        };
        let (ack, text) = match result {
            Ok(reply) => reply,
            Err(error) => {
                tracing::info!(repo = %self.name, pr = number, comment = comment.id, error = %format!("{error:#}"), "refused command");
                (
                    Ack::Refuse {
                        command: comment.id,
                    },
                    format!("Refused: {error:#}."),
                )
            }
        };
        self.state.notice = Some(self.notice(number, &ack, &text)?);
        Ok(())
    }

    async fn cancel(
        &mut self,
        user: &User,
        number: u64,
        command: u64,
        pr: &PullRequest,
    ) -> Result<(Ack, String)> {
        policy::require_write(self.api(), self.name, user).await?;
        let index = self
            .state
            .entries
            .iter()
            .position(|e| e.number == number)
            .context("PR is not queued")?;
        self.state.entries[index].pr = Some(pr.into());
        self.state.finish(
            index,
            Outcome::Cancelled,
            format!("Cancelled by {}", user.login),
            None,
        );
        tracing::info!(repo = %self.name, pr = number, user = user.login, "cancelled PR");
        Ok((
            Ack::Remove {
                key: command,
                command: Some(command),
            },
            "Cancelled: removed from the merge queue.".into(),
        ))
    }

    async fn enqueue(&mut self, request: Enqueue<'_>) -> Result<(Ack, String)> {
        let Enqueue {
            verb,
            number,
            command,
            pr,
            user,
            repo,
            base,
        } = request;
        let strategy = match verb {
            "merge" => Strategy::Merge,
            "rebase" => Strategy::Rebase,
            "rebase-merge" => Strategy::RebaseMerge,
            "squash" => Strategy::Squash,
            _ => bail!("unknown strategy; use merge, rebase, rebase-merge, squash or cancel"),
        };
        let repo = repo.context("could not read Gitea repository settings")?;
        let base = base.context("could not fetch the default branch")?;
        let config = policy::config(self.api(), self.name, base).await?;
        policy::check_strategy(&config, repo, strategy)?;
        policy::check_pull(pr, &repo.default_branch)?;
        let rules = Rules::load(self.api(), self.name, &repo.default_branch).await?;
        rules
            .authorize(self.api(), self.name, number, pr, user)
            .await?;
        rules.check_outdated(&self.remote.git, base, pr)?;
        ensure!(
            !self.state.entries.iter().any(|e| e.number == number),
            "PR is already queued; cancel before changing strategy"
        );
        validate_sha(&pr.head.sha)?;
        let entry = Entry {
            number,
            head: pr.head.sha.clone(),
            base: pr.base.branch.clone(),
            user_id: user.id,
            username: user.login.clone(),
            strategy,
            command,
            built: None,
            queued_at: Some(queue::now()),
            pr: None,
        };
        self.state.entries.push(Entry {
            pr: Some(pr.into()),
            ..entry.clone()
        });
        tracing::info!(repo = %self.name, pr = number, strategy = verb, "queued PR");
        Ok((
            Ack::Enqueue {
                entry: Box::new(entry),
            },
            format!("Queued with strategy `{verb}`."),
        ))
    }

    async fn eject(&mut self, index: usize, reason: &str, open: bool) -> Result<()> {
        self.remove(index, reason, None, open).await
    }

    async fn reject_checks(&mut self, index: usize, failure: Failure, open: bool) -> Result<()> {
        self.remove(index, &failure.reason, failure.target_url, open)
            .await
    }

    async fn remove(
        &mut self,
        index: usize,
        reason: &str,
        target_url: Option<String>,
        open: bool,
    ) -> Result<()> {
        let entry = &self.state.entries[index];
        tracing::info!(repo = %self.name, pr = entry.number, reason, "removed PR from queue");
        if open {
            let target = target_url
                .as_ref()
                .map_or_else(String::new, |url| format!(" ({url})"));
            self.state.notice = Some(self.notice(
                entry.number,
                &Ack::Remove {
                    key: entry.command,
                    command: None,
                },
                &format!("Removed from the merge queue: {reason}{target}."),
            )?);
        }
        self.state
            .finish(index, Outcome::Removed, reason.to_owned(), target_url);
        self.save()?;
        self.flush().await
    }

    async fn reconcile(&mut self, repo: &Repo, base: &str) -> Result<()> {
        ensure!(
            self.state.pending.is_none(),
            "previous landing has not been finalized"
        );
        let old = self.remote.queue_refs()?;
        let mut pulls = BTreeMap::new();
        let mut i = 0;
        while let Some(entry) = self.state.entries.get(i) {
            let Some(pr) = self.pull(entry.number).await? else {
                self.eject(i, "PR no longer exists", false).await?;
                continue;
            };
            self.state.entries[i].pr = Some((&pr).into());
            let entry = &self.state.entries[i];
            let reason = if !pr.open() {
                Some("PR was closed or merged")
            } else if pr.head.sha != entry.head {
                Some("PR head changed; enqueue again after review")
            } else if pr.base.branch != entry.base || pr.base.branch != repo.default_branch {
                Some("PR base changed")
            } else {
                None
            };
            if let Some(reason) = reason {
                self.eject(i, reason, pr.open()).await?;
                continue;
            }
            pulls.insert(entry.number, pr);
            i += 1;
        }
        let origin = (repo.default_branch.clone(), base.to_owned());
        if self.state.base.as_ref() != Some(&origin) {
            for entry in &mut self.state.entries {
                entry.built = None;
            }
            self.state.base = Some(origin);
        }
        if self.state.entries.is_empty() {
            self.remote.sync_queue(&old, &Queue::default())?;
            return self.save();
        }
        let config = match policy::config(self.api(), self.name, base).await {
            Ok(config) => config,
            Err(error) => {
                self.eject(
                    0,
                    &format!("cannot read queue configuration: {error:#}"),
                    true,
                )
                .await?;
                return Ok(());
            }
        };
        let mut i = 0;
        let mut tip = base.to_owned();
        let mut new = Queue::default();
        while i < self.state.entries.len().min(config.max_speculative) {
            let entry = &self.state.entries[i];
            let parent = tip.clone();
            if let Err(error) = policy::check_strategy(&config, repo, entry.strategy) {
                self.eject(i, &error.to_string(), true).await?;
                continue;
            }
            if let Some(built) = &entry.built
                && built.parent == tip
                && old.heads.get(&entry.number) == Some(&built.sha)
            {
                tip.clone_from(&built.sha);
                if let Some(built) = &mut self.state.entries[i].built {
                    built.at.get_or_insert_with(queue::now);
                }
            } else {
                let pr = &pulls[&entry.number];
                let email = email(&pr.user);
                let name = if pr.user.full_name.is_empty() {
                    &pr.user.login
                } else {
                    &pr.user.full_name
                };
                let input = Pull {
                    number: entry.number,
                    title: &pr.title,
                    body: &pr.body,
                    branch: &pr.head.branch,
                    base: &entry.base,
                    head: &entry.head,
                    author_name: name,
                    author_email: &email,
                };
                match self.remote.git.apply(entry.strategy, &tip, &input)? {
                    Applied::Commit(sha) => {
                        self.state.entries[i].built = Some(Built {
                            parent: tip,
                            sha: sha.clone(),
                            at: Some(queue::now()),
                        });
                        tip = sha;
                    }
                    Applied::Rejected(reason) => {
                        self.eject(i, &reason, true).await?;
                        continue;
                    }
                }
            }
            let number = self.state.entries[i].number;
            new.bases.insert(number, parent);
            new.heads.insert(number, tip.clone());
            new.order.push(number);
            i += 1;
        }
        for entry in &mut self.state.entries[i..] {
            entry.built = None;
        }
        self.save()?;
        if self.remote.sync_queue(&old, &new)? {
            tracing::info!(repo = %self.name, branches = ?new.heads, bases = ?new.bases, "published queue branches");
            return Ok(());
        }
        let rules = match Rules::load(self.api(), self.name, &repo.default_branch).await {
            Ok(rules) => rules,
            Err(error) => {
                self.eject(
                    0,
                    &format!("cannot check branch protection: {error:#}"),
                    true,
                )
                .await?;
                return Ok(());
            }
        };
        let now = queue::now();
        let mut checks = Vec::new();
        for entry in &self.state.entries[..i] {
            let built = entry.built.as_ref().and_then(|b| b.at).unwrap_or(now);
            let sha = &new.heads[&entry.number];
            let (check, statuses) = self.checks(&rules, sha).await?;
            if self.bot.snapshots.is_some() {
                self.checks
                    .insert(entry.number, ChecksView::new(sha, &check, &statuses));
            }
            checks.push(queue::expire(check, built, now));
        }
        match queue::decide(&checks) {
            Action::Wait => Ok(()),
            Action::Eject(i, failure) => self.reject_checks(i, failure, true).await,
            Action::LandFirst => self.land(repo, base).await,
        }
    }

    async fn checks(&self, rules: &Rules, sha: &str) -> Result<(Check, Vec<Status>)> {
        let statuses = || async {
            let mut statuses = self
                .api()
                .list::<Status>(self.api().repo(self.name, &["commits", sha, "statuses"]))
                .await?;
            // Gitea Actions links its runs relative to Gitea.
            for status in &mut statuses {
                if !status.target_url.is_empty()
                    && let Ok(url) = self.api().base.join(&status.target_url)
                {
                    status.target_url = url.into();
                }
            }
            Result::<_>::Ok(statuses)
        };
        if let Some(required) = &rules.checks {
            let mut statuses = statuses().await?;
            let check = queue::required_checks(required, &statuses);
            statuses.retain(|s| required.iter().any(|p| p.is_match(&s.context)));
            return Ok((check, statuses));
        }
        let combined: CombinedStatus = self
            .api()
            .get(self.api().repo(self.name, &["commits", sha, "status"]))
            .await?;
        ensure!(
            combined.sha == sha,
            "Gitea returned status for a different commit"
        );
        if combined.total_count == 0 {
            return Ok((Check::Missing(Vec::new()), Vec::new()));
        }
        let failed = matches!(combined.state.as_str(), "failure" | "error");
        let statuses = if failed {
            statuses().await?
        } else if self.bot.snapshots.is_some() {
            // Display data must not turn a passing check into a failed landing re-check.
            statuses().await.unwrap_or_default()
        } else {
            Vec::new()
        };
        let check = match combined.state.as_str() {
            "success" => Check::Passed,
            "failure" | "error" => {
                let latest = queue::latest_statuses(&statuses);
                Check::Failed(
                    latest
                        .values()
                        .find(|s| matches!(s.status.as_str(), "failure" | "error"))
                        .map_or_else(
                            || format!("combined status was {}", combined.state).into(),
                            |s| queue::failure(s),
                        ),
                )
            }
            _ => Check::Waiting,
        };
        Ok((check, statuses))
    }

    async fn land(&mut self, repo: &Repo, base: &str) -> Result<()> {
        let entry = &self.state.entries[0];
        let sha = entry
            .built
            .as_ref()
            .context("missing queue commit")?
            .sha
            .clone();
        let latest = self.repo().await?;
        if latest.default_branch != repo.default_branch
            || self.remote.fetch(&latest.default_branch)? != base
            || self.remote.queue_refs()?.heads.get(&entry.number) != Some(&sha)
        {
            return Ok(());
        }
        let pr = match self.pull(entry.number).await {
            Ok(Some(pr)) => pr,
            Ok(None) => return self.eject(0, "PR no longer exists", false).await,
            Err(error) => {
                return self
                    .eject(
                        0,
                        &format!("landing re-check could not refresh the PR: {error:#}"),
                        true,
                    )
                    .await;
            }
        };
        let recheck = async {
            ensure!(
                entry.head == pr.head.sha && entry.base == pr.base.branch,
                "PR head or base changed"
            );
            policy::check_pull(&pr, &latest.default_branch)?;
            let config: Config = policy::config(self.api(), self.name, base).await?;
            policy::check_strategy(&config, &latest, entry.strategy)?;
            let rules = Rules::load(self.api(), self.name, &latest.default_branch).await?;
            let user = User {
                id: entry.user_id,
                login: entry.username.clone(),
                full_name: String::new(),
                email: String::new(),
            };
            rules
                .authorize(self.api(), self.name, entry.number, &pr, &user)
                .await?;
            ensure!(
                rules.bot_can_merge,
                "the bot cannot mark PRs merged on the default branch"
            );
            self.checks(&rules, &sha).await
        }
        .await;
        match recheck {
            Ok((Check::Passed, _)) => {}
            Ok((Check::Waiting | Check::Missing(_), _)) => return Ok(()),
            Ok((Check::Failed(failure), _)) => {
                return self.reject_checks(0, failure, pr.open()).await;
            }
            Err(error) => {
                return self
                    .eject(0, &format!("landing re-check failed: {error:#}"), pr.open())
                    .await;
            }
        }
        self.state.pending = Some(Pending {
            number: entry.number,
            command: entry.command,
            branch: latest.default_branch.clone(),
            base: base.into(),
            sha: sha.clone(),
        });
        self.save()?;
        self.remote.push_main(&latest.default_branch, base, &sha)?;
        self.finish_pending(&latest, &sha).await
    }

    async fn finish_pending(&mut self, repo: &Repo, base: &str) -> Result<()> {
        let Some(pending) = &self.state.pending else {
            return Ok(());
        };
        let tip = if pending.branch == repo.default_branch {
            base.to_owned()
        } else {
            self.remote.fetch(&pending.branch)?
        };
        if !self.remote.git.ancestor(&pending.sha, &tip)? {
            self.state.pending = None;
            return self.save();
        }
        let number = pending.number;
        let pr = self
            .pull(number)
            .await?
            .context("landed PR disappeared from Gitea")?;
        if !pr.merged {
            self.api()
                .post(
                    self.api()
                        .repo(self.name, &["pulls", &number.to_string(), "merge"]),
                    json!({"do": "manually-merged", "merge_commit_id": pending.sha}),
                )
                .await?;
        } else {
            ensure!(
                pr.merge_commit_sha.as_deref() == Some(&pending.sha),
                "Gitea marked PR merged with an unexpected commit"
            );
        }
        // Gitea skips its own delete-after-merge for manually merged PRs.
        if repo.default_delete_branch_after_merge
            && let Err(error) = self.delete_branch(repo, &pr).await
        {
            tracing::warn!(repo = %self.name, pr = number, branch = pr.head.branch, error = %format!("{error:#}"), "cannot delete PR branch");
        }
        self.state.notice = Some(self.notice(
            number,
            &Ack::Remove {
                key: pending.command,
                command: None,
            },
            &format!("Landed in `{}`.", pending.sha),
        )?);
        tracing::info!(repo = %self.name, pr = number, sha = pending.sha, "landed PR");
        let reason = format!("Landed in {}", pending.sha);
        self.state.base = Some((pending.branch.clone(), pending.sha.clone()));
        if let Some(index) = self.state.entries.iter().position(|e| e.number == number) {
            self.state.entries[index].pr = Some((&pr).into());
            self.state.finish(index, Outcome::Landed, reason, None);
        }
        self.state.pending = None;
        self.save()?;
        self.flush().await
    }

    async fn delete_branch(&self, repo: &Repo, pr: &PullRequest) -> Result<()> {
        let url = self.api().repo(self.name, &["branches", &pr.head.branch]);
        let Some(branch) = self.api().optional::<Branch>(url.clone()).await? else {
            return Ok(());
        };
        let mut pulls = self.api().repo(self.name, &["pulls"]);
        pulls.query_pairs_mut().append_pair("state", "open");
        let open: Vec<PullRequest> = self.api().list(pulls).await?;
        if let Err(reason) = policy::check_branch_deletion(repo, pr, &branch, &open) {
            tracing::info!(repo = %self.name, branch = pr.head.branch, %reason, "kept PR branch");
            return Ok(());
        }
        self.api().delete(url).await?;
        tracing::info!(repo = %self.name, branch = pr.head.branch, "deleted PR branch");
        Ok(())
    }
}

struct Enqueue<'a> {
    verb: &'a str,
    number: u64,
    command: u64,
    pr: &'a PullRequest,
    user: &'a User,
    repo: Option<&'a Repo>,
    base: Option<&'a str>,
}

fn validate_sha(sha: &str) -> Result<()> {
    ensure!(
        (sha.len() == 40 || sha.len() == 64) && sha.bytes().all(|b| b.is_ascii_hexdigit()),
        "Gitea returned an invalid PR head SHA"
    );
    Ok(())
}
