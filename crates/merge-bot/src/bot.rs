use crate::engine::{Applied, Pull, Strategy};
use crate::gitea::{
    Api, Branch, CombinedStatus, Comment, PullRequest, Repo, RepoName, Status, User, append,
};
use crate::policy::{self, Config, Rules};
use crate::queue::{
    self, Action, Built, Check, CheckReport, CheckState, Entry, Failure, Journey, Parent,
};
use crate::remote::{Queue, Remote, email};
use crate::state::{Ack, Active, Landing, Notice, Outcome, Pending, Stack, State};
use crate::web::{RepoView, Snapshots};
use crate::webhook::{self, Change, Hook, Wanted};
use anyhow::{Context, Result, bail, ensure};
use serde_json::json;
use std::collections::BTreeMap;
use std::{path::PathBuf, sync::Arc};
use tokio::sync::oneshot;

pub struct Jump {
    pub repo: RepoName,
    pub number: u64,
    pub user: String,
    pub reply: oneshot::Sender<JumpResult>,
}

pub enum JumpResult {
    Done,
    NotFound,
    Failed,
}

pub struct Bot {
    pub api: Api,
    pub user: User,
    pub root: PathBuf,
    pub cache: PathBuf,
    pub public_url: Option<reqwest::Url>,
    pub snapshots: Option<Snapshots>,
    pub webhook_secret: Option<String>,
}

struct Poll<'a> {
    bot: &'a Bot,
    name: &'a RepoName,
    remote: Remote,
    path: PathBuf,
    state: State,
    repo: Option<(String, String)>,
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

    /// Creates or corrects the bot's webhook on a served repository.
    pub async fn register_hook(&self, name: &RepoName) -> Result<()> {
        let Some(secret) = &self.webhook_secret else {
            return Ok(());
        };
        let repo: Repo = self.api.get(self.api.repo(name, &[])).await?;
        self.reconcile_hook(name, Some(&Wanted::new(secret, repo.default_branch)))
            .await
    }

    /// Deletes the bot's webhook from a repository it no longer serves.
    pub async fn unregister_hook(&self, name: &RepoName) -> Result<()> {
        self.reconcile_hook(name, None).await
    }

    async fn reconcile_hook(&self, name: &RepoName, wanted: Option<&Wanted>) -> Result<()> {
        let Some(public_url) = &self.public_url else {
            return Ok(());
        };
        let url = webhook::url(public_url);
        let hooks_url = self.api.repo(name, &["hooks"]);
        let hooks: Vec<Hook> = self.api.list(hooks_url.clone()).await?;
        for change in webhook::plan(&hooks, url.as_str(), wanted) {
            match change {
                Change::Create(body) => {
                    self.api.post(hooks_url.clone(), body).await?;
                    tracing::info!(repo = %name, "created webhook");
                }
                Change::Edit(id, body) => {
                    let hook = append(&hooks_url, &[&id.to_string()]);
                    self.api.patch(hook, body).await?;
                    tracing::info!(repo = %name, hook = id, "corrected webhook");
                }
                Change::Delete(id) => {
                    self.api
                        .delete(append(&hooks_url, &[&id.to_string()]))
                        .await?;
                    tracing::info!(repo = %name, hook = id, "deleted webhook");
                }
            }
        }
        Ok(())
    }

    pub async fn poll(&self, name: &RepoName) -> Result<()> {
        let mut poll = Poll::open(self, name)?;
        let result = poll.run().await;
        poll.publish();
        result
    }

    pub async fn jump(&self, name: &RepoName, number: u64, user: String) -> Result<bool> {
        let mut poll = Poll::open(self, name)?;
        poll.flush().await?;
        let Some((ack, ahead)) = poll.state.jump(number, user.clone(), queue::now()) else {
            return Ok(false);
        };
        let text = if ahead.is_empty() {
            format!("Moved to the front of the merge queue by {user}.")
        } else {
            let ahead: Vec<_> = ahead.iter().map(|n| format!("#{n}")).collect();
            format!(
                "Moved to the front of the merge queue by {user}, along with {}, which it is stacked on.",
                ahead.join(", ")
            )
        };
        poll.state.notice = Some(Notice::new(number, &ack, &text)?);
        poll.save()?;
        poll.publish();
        Ok(true)
    }
}

impl<'a> Poll<'a> {
    fn open(bot: &'a Bot, name: &'a RepoName) -> Result<Self> {
        let dir = bot.root.join(&name.owner).join(&name.name);
        std::fs::create_dir_all(&dir)?;
        let path = dir.join("queue.json");
        let remote = Remote::open(
            &bot.cache.join(&name.owner).join(&name.name),
            &bot.api,
            name,
            &bot.user,
        )?;
        Ok(Self {
            bot,
            name,
            remote,
            state: State::load(&path)?.unwrap_or_default(),
            path,
            repo: None,
        })
    }

    fn publish(self) {
        let Some(snapshots) = &self.bot.snapshots else {
            return;
        };
        let mut snapshots = snapshots.write().unwrap();
        let Some((full_name, branch)) = self.repo.or_else(|| {
            self.state.base.map(|(branch, _)| {
                let full_name = snapshots
                    .get(self.name)
                    .map_or_else(|| self.name.to_string(), |view| view.full_name.clone());
                (full_name, branch)
            })
        }) else {
            return;
        };
        snapshots.insert(
            self.name.clone(),
            Arc::new(RepoView {
                gitea: self.bot.api.base.clone(),
                full_name,
                branch,
                entries: self.state.entries,
                waiting: self.state.waiting,
                history: self.state.history,
            }),
        );
    }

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
                self.repo = Some((repo.full_name.clone(), repo.default_branch.clone()));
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
        let (repo, base) = (repo?, base?);
        self.admit(&repo).await?;
        self.reconcile(&repo, &base).await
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
        let active = self.state.find(number).context("PR is not queued")?;
        let entry = self.state.entry_mut(active);
        entry.pr = Some(pr.into());
        let key = entry.command;
        let event = self.state.finish(
            active,
            Outcome::Cancelled,
            format!("Cancelled by {}", user.login),
            None,
            None,
        );
        tracing::info!(repo = %self.name, pr = number, user = user.login, "cancelled PR");
        let text = match active {
            Active::Waiting(_) => "Cancelled: stopped waiting for PR checks.",
            Active::Queued(_) => "Cancelled: removed from the merge queue.",
        };
        Ok((
            Ack::Finish {
                key,
                command: Some(command),
                event: Box::new(event),
            },
            text.into(),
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
        let parent = if pr.base.branch == repo.default_branch {
            None
        } else {
            Some(self.parent(pr, repo, strategy).await?)
        };
        policy::check_pull(pr, &pr.base.branch, true)?;
        let rules = Rules::load(self.api(), self.name, &repo.default_branch).await?;
        rules
            .authorize(self.api(), self.name, number, pr, user)
            .await?;
        if parent.is_none() {
            rules.check_outdated(&self.remote.git, base, pr)?;
        }
        ensure!(
            self.state.find(number).is_none(),
            "PR is already queued; cancel before changing strategy"
        );
        validate_sha(&pr.head.sha)?;
        let behind = parent.as_ref().map_or_else(String::new, |parent| {
            format!(" behind #{}, which it is stacked on", parent.number)
        });
        let entry = Entry {
            number,
            head: pr.head.sha.clone(),
            base: pr.base.branch.clone(),
            user_id: user.id,
            username: user.login.clone(),
            strategy,
            command,
            built: None,
            journey: Journey {
                requested_at: Some(queue::now()),
                ..Journey::default()
            },
            pr: Some(pr.into()),
            parent,
            orphaned: None,
        };
        self.state.waiting.push(entry.clone());
        tracing::info!(repo = %self.name, pr = number, strategy = verb, "waiting for PR checks");
        Ok((
            Ack::Waiting {
                entry: Box::new(entry),
            },
            format!(
                "Queued with strategy `{verb}`. Waiting for PR checks before joining the merge queue{behind}."
            ),
        ))
    }

    /// The PR a stacked PR is stacked on, which it must be built on as it is now.
    async fn parent(&self, pr: &PullRequest, repo: &Repo, strategy: Strategy) -> Result<Parent> {
        ensure!(
            repo.default_delete_branch_after_merge,
            "stacked PRs need the repository to delete branches after merge, so Gitea retargets them once the PR they are stacked on lands"
        );
        let mut url = self.api().repo(self.name, &["pulls"]);
        url.query_pairs_mut().append_pair("state", "open");
        let open: Vec<PullRequest> = self.api().list(url).await?;
        let parent = policy::parent(pr, &open, &repo.default_branch)?;
        validate_sha(&parent.head.sha)?;
        ensure!(
            self.remote.git.ancestor(&parent.head.sha, &pr.head.sha)?,
            "PR is not based on the head of #{}, which it is stacked on; rebase it onto `{}`",
            parent.number,
            parent.head.branch
        );
        if let Some(active) = self.state.find(parent.number) {
            let theirs = match active {
                Active::Waiting(i) => &self.state.waiting[i],
                Active::Queued(i) => &self.state.entries[i],
            };
            policy::check_stacked_strategy(strategy, parent.number, theirs.strategy)?;
        }
        Ok(Parent {
            number: parent.number,
            head: parent.head.sha.clone(),
        })
    }

    async fn stack(&self, parent: &Parent, default: &str) -> Result<Stack> {
        let pr = match self.state.find(parent.number) {
            Some(_) => None,
            None => self.pull(parent.number).await?,
        };
        Ok(self.state.stack(parent, pr.as_ref(), default))
    }

    async fn admit(&mut self, repo: &Repo) -> Result<()> {
        if self.state.waiting.is_empty() {
            return Ok(());
        }
        let rules = Rules::load(self.api(), self.name, &repo.default_branch).await;
        if let Err(error) = &rules {
            tracing::warn!(repo = %self.name, %error, "cannot load required PR checks");
        }
        let mut i = 0;
        while let Some(entry) = self.state.waiting.get(i) {
            let number = entry.number;
            let active = Active::Waiting(i);
            let pr = match self.pull(number).await {
                Ok(Some(pr)) => pr,
                Ok(None) => {
                    self.remove(active, "PR no longer exists", None, false)
                        .await?;
                    continue;
                }
                Err(error) => {
                    tracing::warn!(repo = %self.name, pr = number, %error, "cannot refresh waiting PR");
                    i += 1;
                    continue;
                }
            };
            self.state.entry_mut(active).pr = Some((&pr).into());
            let entry = &self.state.waiting[i];
            if let Some(reason) = entry.orphaned.clone() {
                self.remove(active, &reason, None, pr.open()).await?;
                continue;
            }
            let stack = match entry.parent.clone() {
                None => None,
                Some(parent) => match self.stack(&parent, &repo.default_branch).await {
                    Ok(Stack::Reject(reason)) => {
                        self.remove(active, &reason, None, pr.open()).await?;
                        continue;
                    }
                    Ok(stack) => Some(stack),
                    Err(error) => {
                        tracing::warn!(repo = %self.name, pr = number, %error, "cannot refresh the PR it is stacked on");
                        i += 1;
                        continue;
                    }
                },
            };
            let landed = stack == Some(Stack::Landed);
            if let Some(reason) = changed(&self.state.waiting[i], &pr, repo, landed) {
                self.remove(active, reason, None, pr.open()).await?;
                continue;
            }
            let ready = stack != Some(Stack::Wait);
            let sha = self.state.waiting[i].head.clone();
            if let Ok(rules) = &rules {
                match self.checks(rules, &sha).await {
                    Ok((check, statuses)) => {
                        let report = CheckReport::new(&sha, &check, &statuses, queue::now());
                        if let Some(ack) = self.state.join(i, report, ready) {
                            let position = self.state.entries.len();
                            tracing::info!(repo = %self.name, pr = number, position, "joined the merge queue");
                            self.state.notice = Some(self.notice(number, &ack, &format!(
                                "PR checks passed: joined the merge queue at position {position}."
                            ))?);
                            self.save()?;
                            self.flush().await?;
                            continue;
                        }
                        if let Check::Failed(failure) = check {
                            self.remove(active, &failure.reason, failure.target_url, true)
                                .await?;
                            continue;
                        }
                    }
                    Err(error) => {
                        tracing::warn!(repo = %self.name, pr = number, %error, "cannot check PR head")
                    }
                }
            }
            i += 1;
        }
        self.save()
    }

    async fn eject(&mut self, index: usize, reason: &str, open: bool) -> Result<()> {
        self.remove(Active::Queued(index), reason, None, open).await
    }

    async fn reject_checks(&mut self, index: usize, failure: Failure, open: bool) -> Result<()> {
        self.remove(
            Active::Queued(index),
            &failure.reason,
            failure.target_url,
            open,
        )
        .await
    }

    async fn remove(
        &mut self,
        active: Active,
        reason: &str,
        target_url: Option<String>,
        open: bool,
    ) -> Result<()> {
        let entry = self.state.entry_mut(active);
        let (number, key) = (entry.number, entry.command);
        let (outcome, label) = match active {
            Active::Waiting(_) => (
                Outcome::TurnedAway,
                "Turned away before entering the merge queue",
            ),
            Active::Queued(_) => (Outcome::Removed, "Removed from the merge queue"),
        };
        tracing::info!(repo = %self.name, pr = number, reason, "{label}");
        let target = target_url
            .as_ref()
            .map_or_else(String::new, |url| format!(" ({url})"));
        let event = self
            .state
            .finish(active, outcome, reason.to_owned(), target_url, None);
        if open {
            self.state.notice = Some(self.notice(
                number,
                &Ack::Finish {
                    key,
                    command: None,
                    event: Box::new(event),
                },
                &format!("{label}: {reason}{target}."),
            )?);
        }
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
            if let Some(reason) = entry.orphaned.clone() {
                self.eject(i, &reason, pr.open()).await?;
                continue;
            }
            let landed = match entry.parent.clone() {
                None => false,
                Some(parent) => match self.stack(&parent, &repo.default_branch).await? {
                    Stack::Queued => false,
                    Stack::Landed => true,
                    Stack::Wait => {
                        let reason = format!(
                            "stacked on #{}, which left the merge queue without landing",
                            parent.number
                        );
                        self.eject(i, &reason, pr.open()).await?;
                        continue;
                    }
                    Stack::Reject(reason) => {
                        self.eject(i, &reason, pr.open()).await?;
                        continue;
                    }
                },
            };
            let entry = &self.state.entries[i];
            if let Some(reason) = changed(entry, &pr, repo, landed) {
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
                    base: &repo.default_branch,
                    head: &entry.head,
                    since: entry.parent.as_ref().map(|parent| parent.head.as_str()),
                    author_name: name,
                    author_email: &email,
                };
                match self.remote.git.apply(entry.strategy, &tip, &input)? {
                    Applied::Commit(sha) => {
                        self.state.entries[i].built = Some(Built {
                            parent: tip,
                            sha: sha.clone(),
                            at: Some(queue::now()),
                            checks: None,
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
        let mut checks = Vec::new();
        for index in 0..i {
            let built = self.state.entries[index].built.as_ref().unwrap();
            let (check, statuses) = self.checks(&rules, &built.sha).await?;
            let now = queue::now();
            let mut report = CheckReport::new(&built.sha, &check, &statuses, now);
            let check = queue::expire(check, built.at.unwrap_or(now), now);
            if matches!(check, Check::Failed(_)) {
                report.state = CheckState::Failed;
            }
            self.record_build(index, report);
            checks.push(check);
        }
        match queue::decide(&checks) {
            Action::Wait => self.save(),
            Action::Eject(i, failure) => self.reject_checks(i, failure, true).await,
            Action::LandFirst => self.land(repo, base).await,
        }
    }

    fn record_build(&mut self, index: usize, mut report: CheckReport) {
        let built = self.state.entries[index].built.as_mut().unwrap();
        if report.state == CheckState::Passed
            && let Some(previous) = &built.checks
            && previous.state == CheckState::Passed
        {
            report.at = previous.at;
        }
        built.checks = Some(report);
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
        } else {
            // Display data must not turn a passing check into a failed landing re-check.
            statuses().await.unwrap_or_default()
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
        if let Some(parent) = &entry.parent
            && pr.open()
            && pr.base.branch == entry.base
        {
            // Gitea only marks a PR merged into its own base. It retargets this one to the
            // default branch in the background once the landed parent's branch is deleted.
            let url = self.api().repo(self.name, &["branches", &entry.base]);
            if self.api().optional::<Branch>(url).await?.is_none() {
                return Ok(());
            }
            let reason = format!(
                "#{} landed but Gitea did not retarget the PR from `{}` to `{}`; retarget it and enqueue again",
                parent.number, entry.base, latest.default_branch
            );
            return self.eject(0, &reason, true).await;
        }
        let recheck = async {
            ensure!(
                entry.head == pr.head.sha
                    && (entry.base == pr.base.branch || entry.parent.is_some()),
                "PR head or base changed"
            );
            policy::check_pull(&pr, &latest.default_branch, entry.parent.is_none())?;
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
        let (check, statuses) = match recheck {
            Ok(result) => result,
            Err(error) => {
                return self
                    .eject(0, &format!("landing re-check failed: {error:#}"), pr.open())
                    .await;
            }
        };
        let (number, command) = (entry.number, entry.command);
        self.record_build(0, CheckReport::new(&sha, &check, &statuses, queue::now()));
        match check {
            Check::Passed => {}
            Check::Waiting | Check::Missing(_) => return self.save(),
            Check::Failed(failure) => return self.reject_checks(0, failure, pr.open()).await,
        }
        self.state.pending = Some(Pending {
            number,
            command,
            branch: latest.default_branch.clone(),
            base: base.into(),
            sha: sha.clone(),
            built: None,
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
        let (key, sha, branch) = (pending.command, pending.sha.clone(), pending.branch.clone());
        let built = pending.built.clone();
        tracing::info!(repo = %self.name, pr = number, sha, "landed PR");
        self.state.base = Some((branch.clone(), sha.clone()));
        let ack = if let Some(active) = self.state.find(number) {
            let entry = self.state.entry_mut(active);
            entry.pr = Some((&pr).into());
            if built.is_some() {
                entry.built = built;
            }
            let event = self.state.finish(
                active,
                Outcome::Landed,
                format!("Landed in {sha}"),
                None,
                Some(Landing {
                    branch,
                    sha: sha.clone(),
                }),
            );
            Ack::Finish {
                key,
                command: None,
                event: Box::new(event),
            }
        } else {
            Ack::Remove { key, command: None }
        };
        self.state.notice = Some(self.notice(number, &ack, &format!("Landed in {sha}."))?);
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

/// Why the PR no longer matches its entry. A stacked PR's base may move from its
/// parent's branch to the default branch once the parent has `landed`.
fn changed(entry: &Entry, pr: &PullRequest, repo: &Repo, landed: bool) -> Option<&'static str> {
    let base = &pr.base.branch;
    let base_ok = if entry.parent.is_some() {
        *base == entry.base || landed && *base == repo.default_branch
    } else {
        *base == entry.base && *base == repo.default_branch
    };
    if !pr.open() {
        Some("PR was closed or merged")
    } else if pr.head.sha != entry.head {
        Some("PR head changed; enqueue again after review")
    } else if !base_ok {
        Some("PR base changed")
    } else {
        None
    }
}

fn validate_sha(sha: &str) -> Result<()> {
    ensure!(
        (sha.len() == 40 || sha.len() == 64) && sha.bytes().all(|b| b.is_ascii_hexdigit()),
        "Gitea returned an invalid PR head SHA"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::from_value;

    fn entry(base: &str, parent: Option<u64>) -> Entry {
        from_value(json!({
            "number": 2, "head": "abc", "base": base, "user_id": 1, "username": "alice",
            "strategy": "rebase", "command": 1, "built": null,
            "parent": parent.map(|number| json!({"number": number, "head": "def"})),
        }))
        .unwrap()
    }

    fn pr(state: &str, head: &str, base: &str) -> PullRequest {
        from_value(json!({
            "number": 2, "state": state, "merged": false, "draft": false, "mergeable": true,
            "title": "Child", "body": "",
            "base": {"ref": base, "sha": "base", "repo_id": 1},
            "head": {"ref": "b", "sha": head, "repo_id": 1},
            "user": {"id": 1, "login": "alice"},
        }))
        .unwrap()
    }

    fn repo() -> Repo {
        from_value(json!({
            "full_name": "admin/queue", "default_branch": "main", "archived": false,
            "mirror": false, "allow_manual_merge": true,
            "default_delete_branch_after_merge": true, "permissions": {"push": true},
        }))
        .unwrap()
    }

    #[test]
    fn a_stacked_pr_may_be_retargeted_to_the_default_branch_once_its_parent_lands() {
        let repo = repo();
        let stacked = entry("a", Some(1));
        for landed in [false, true] {
            assert_eq!(
                changed(&stacked, &pr("open", "abc", "a"), &repo, landed),
                None
            );
            assert_eq!(
                changed(&stacked, &pr("open", "abc", "other"), &repo, landed),
                Some("PR base changed")
            );
        }
        assert_eq!(
            changed(&stacked, &pr("open", "abc", "main"), &repo, false),
            Some("PR base changed")
        );
        assert_eq!(
            changed(&stacked, &pr("open", "abc", "main"), &repo, true),
            None
        );
        assert_eq!(
            changed(&stacked, &pr("open", "new", "main"), &repo, true),
            Some("PR head changed; enqueue again after review")
        );
        assert_eq!(
            changed(&stacked, &pr("closed", "abc", "main"), &repo, true),
            Some("PR was closed or merged")
        );

        let unstacked = entry("main", None);
        assert_eq!(
            changed(&unstacked, &pr("open", "abc", "main"), &repo, false),
            None
        );
        assert_eq!(
            changed(&unstacked, &pr("open", "abc", "a"), &repo, true),
            Some("PR base changed")
        );
        let mut renamed = repo;
        renamed.default_branch = "trunk".into();
        assert_eq!(
            changed(&unstacked, &pr("open", "abc", "main"), &renamed, false),
            Some("PR base changed")
        );
    }
}
