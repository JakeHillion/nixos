use crate::engine::Git;
use crate::gitea::{Api, RepoName, User};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// Queue branches and the commits they are built on, by PR number.
#[derive(Debug, Default)]
pub struct Queue {
    pub heads: BTreeMap<u64, String>,
    pub bases: BTreeMap<u64, String>,
    /// PR numbers from the front of the queue.
    pub order: Vec<u64>,
}

/// A ref to move from `before` to `after`, where an empty sha means absent.
#[derive(Debug, PartialEq)]
struct Update {
    name: String,
    before: String,
    after: String,
}

/// The ref updates from `old` to `new`, one group per queue entry: its branch
/// and base ref. Entries leaving the queue go first, then the rest in queue order.
fn updates(old: &Queue, new: &Queue) -> Vec<Vec<Update>> {
    let mut numbers: Vec<u64> = [&old.heads, &old.bases, &new.heads, &new.bases]
        .into_iter()
        .flat_map(BTreeMap::keys)
        .filter(|n| !new.order.contains(n))
        .copied()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    numbers.extend(&new.order);
    let refs = [
        (&old.heads, &new.heads, "refs/heads/merge-queue/", ""),
        (&old.bases, &new.bases, "refs/merge-queue/", "/base"),
    ];
    numbers
        .into_iter()
        .map(|number| {
            refs.iter()
                .filter_map(|(old, new, prefix, suffix)| {
                    let before = old.get(&number);
                    let after = new.get(&number);
                    (before != after).then(|| Update {
                        name: format!("{prefix}{number}{suffix}"),
                        before: before.cloned().unwrap_or_default(),
                        after: after.cloned().unwrap_or_default(),
                    })
                })
                .collect::<Vec<_>>()
        })
        .filter(|group| !group.is_empty())
        .collect()
}

pub struct Remote {
    pub git: Git,
    url: String,
    authorization: String,
}

impl Remote {
    pub fn open(path: &Path, api: &Api, repo: &RepoName, user: &User) -> Result<Self> {
        let git = Git::open(path, user.login.clone(), email(user))?;
        let url = repo.git_url(&api.base).to_string();
        let authorization = format!(
            "Authorization: Basic {}",
            STANDARD.encode(format!("{}:{}", user.login, api.token))
        );
        Ok(Self {
            git,
            url,
            authorization,
        })
    }

    fn run(&self, operation: &str, args: &[&str]) -> Result<()> {
        let output = self
            .git
            .command()
            .env("GIT_CONFIG_COUNT", "6")
            .env("GIT_CONFIG_KEY_0", "http.extraHeader")
            .env("GIT_CONFIG_VALUE_0", &self.authorization)
            .env("GIT_CONFIG_KEY_1", "http.followRedirects")
            .env("GIT_CONFIG_VALUE_1", "false")
            .env("GIT_CONFIG_KEY_2", "credential.helper")
            .env("GIT_CONFIG_VALUE_2", "")
            .env("GIT_CONFIG_KEY_3", "http.lowSpeedLimit")
            .env("GIT_CONFIG_VALUE_3", "1")
            .env("GIT_CONFIG_KEY_4", "http.lowSpeedTime")
            .env("GIT_CONFIG_VALUE_4", "30")
            .env("GIT_CONFIG_KEY_5", "protocol.allow")
            .env("GIT_CONFIG_VALUE_5", "never")
            .env("GIT_ALLOW_PROTOCOL", "http:https")
            .arg(operation)
            .args(args)
            .output()?;
        // Remote-controlled diagnostics may echo authentication data.
        ensure!(
            output.status.success(),
            "git {operation} failed ({})",
            output.status
        );
        Ok(())
    }

    pub fn fetch(&self, branch: &str) -> Result<String> {
        ensure!(
            !branch.starts_with("merge-queue/"),
            "default branch is in the reserved merge-queue namespace"
        );
        self.git
            .text(&["check-ref-format", &format!("refs/heads/{branch}")])?;
        self.run(
            "fetch",
            &[
                "--atomic",
                "--no-tags",
                "--prune",
                "--no-recurse-submodules",
                &self.url,
                &format!("+refs/heads/{branch}:refs/remotes/merge-bot/main"),
                "+refs/heads/merge-queue/*:refs/remotes/merge-bot/queue/*",
                "+refs/merge-queue/*:refs/remotes/merge-bot/queue-base/*",
                "+refs/pull/*/head:refs/remotes/merge-bot/pulls/*",
            ],
        )?;
        self.git.text(&[
            "rev-parse",
            "--verify",
            "refs/remotes/merge-bot/main^{commit}",
        ])
    }

    pub fn queue_refs(&self) -> Result<Queue> {
        Ok(Queue {
            heads: self.numbered_refs("refs/remotes/merge-bot/queue/", "")?,
            bases: self.numbered_refs("refs/remotes/merge-bot/queue-base/", "/base")?,
            ..Queue::default()
        })
    }

    fn numbered_refs(&self, prefix: &str, suffix: &str) -> Result<BTreeMap<u64, String>> {
        let refs = self
            .git
            .text(&["for-each-ref", "--format=%(refname) %(objectname)", prefix])?;
        refs.lines()
            .filter_map(|line| {
                let (name, sha) = line.split_once(' ')?;
                let name = name.strip_prefix(prefix)?.strip_suffix(suffix)?;
                let number = name.parse::<u64>().ok()?;
                if number.to_string() != name {
                    return None;
                }
                Some(Ok((number, sha.to_owned())))
            })
            .collect()
    }

    /// Moves the queue branches, and the `refs/merge-queue/N/base` ref naming the commit
    /// each is built on, from `old` to `new`.
    ///
    /// Each entry is its own push. Entries leaving the queue go first, then the
    /// rest front first, so each push brings only that entry's new commit and CI
    /// sees every branch's commit as new.
    pub fn sync_queue(&self, old: &Queue, new: &Queue) -> Result<bool> {
        let updates = updates(old, new);
        for group in &updates {
            let mut args = vec!["--atomic".to_owned(), "--no-follow-tags".to_owned()];
            args.extend(
                group
                    .iter()
                    .map(|u| format!("--force-with-lease={}:{}", u.name, u.before)),
            );
            args.push(self.url.clone());
            args.extend(group.iter().map(|u| format!("{}:{}", u.after, u.name)));
            let args: Vec<_> = args.iter().map(String::as_str).collect();
            self.run("push", &args).context("publish queue branches")?;
        }
        Ok(!updates.is_empty())
    }

    pub fn push_main(&self, branch: &str, base: &str, sha: &str) -> Result<()> {
        ensure!(
            self.git.ancestor(base, sha)? && base != sha,
            "queue tip does not advance the default branch"
        );
        self.run(
            "push",
            &[
                "--no-follow-tags",
                &self.url,
                &format!("{sha}:refs/heads/{branch}"),
            ],
        )
        .context("fast-forward the default branch")
    }
}

pub fn email(user: &User) -> String {
    if user.email.is_empty() {
        format!("{}+{}@users.noreply", user.id, user.login)
    } else {
        user.email.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn queue(entries: &[(u64, &str, &str)]) -> Queue {
        let mut queue = Queue::default();
        for &(number, base, head) in entries {
            queue.bases.insert(number, base.into());
            queue.heads.insert(number, head.into());
            queue.order.push(number);
        }
        queue
    }

    fn update(name: &str, before: &str, after: &str) -> Update {
        Update {
            name: name.into(),
            before: before.into(),
            after: after.into(),
        }
    }

    #[test]
    fn updates_push_removals_then_each_entry_in_queue_order() {
        let old = queue(&[(1538, "m0", "a0"), (1537, "a0", "b0")]);
        let new = queue(&[(1540, "m1", "c1"), (1538, "c1", "a1"), (1541, "a1", "d1")]);
        assert_eq!(
            updates(&old, &new),
            vec![
                vec![
                    update("refs/heads/merge-queue/1537", "b0", ""),
                    update("refs/merge-queue/1537/base", "a0", ""),
                ],
                vec![
                    update("refs/heads/merge-queue/1540", "", "c1"),
                    update("refs/merge-queue/1540/base", "", "m1"),
                ],
                vec![
                    update("refs/heads/merge-queue/1538", "a0", "a1"),
                    update("refs/merge-queue/1538/base", "m0", "c1"),
                ],
                vec![
                    update("refs/heads/merge-queue/1541", "", "d1"),
                    update("refs/merge-queue/1541/base", "", "a1"),
                ],
            ]
        );
    }

    #[test]
    fn updates_skip_unchanged_entries_and_refs() {
        let old = queue(&[(1, "m", "a"), (2, "a", "b")]);
        let mut new = queue(&[(1, "m", "a"), (2, "a", "c")]);
        assert_eq!(
            updates(&old, &new),
            vec![vec![update("refs/heads/merge-queue/2", "b", "c")]]
        );
        new = queue(&[(1, "m", "a"), (2, "a", "b")]);
        assert!(updates(&old, &new).is_empty());
    }
}
