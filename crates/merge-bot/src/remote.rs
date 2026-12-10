use crate::engine::Git;
use crate::gitea::{Api, RepoName, User};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use std::collections::BTreeMap;
use std::path::Path;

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
                "+refs/pull/*/head:refs/remotes/merge-bot/pulls/*",
            ],
        )?;
        self.git.text(&[
            "rev-parse",
            "--verify",
            "refs/remotes/merge-bot/main^{commit}",
        ])
    }

    pub fn queue_refs(&self) -> Result<BTreeMap<u64, String>> {
        let refs = self.git.text(&[
            "for-each-ref",
            "--format=%(refname:lstrip=4) %(objectname)",
            "refs/remotes/merge-bot/queue/",
        ])?;
        refs.lines()
            .filter_map(|line| {
                let (name, sha) = line.split_once(' ')?;
                let number = name.parse::<u64>().ok()?;
                if number.to_string() != name {
                    return None;
                }
                Some(Ok((number, sha.to_owned())))
            })
            .collect()
    }

    pub fn sync_queue(
        &self,
        old: &BTreeMap<u64, String>,
        new: &BTreeMap<u64, String>,
    ) -> Result<bool> {
        let mut leases = Vec::new();
        let mut refspecs = Vec::new();
        for number in old
            .keys()
            .chain(new.keys().filter(|n| !old.contains_key(n)))
        {
            let before = old.get(number);
            let after = new.get(number);
            if before == after {
                continue;
            }
            let r = format!("refs/heads/merge-queue/{number}");
            let before = before.map_or("", String::as_str);
            let after = after.map_or("", String::as_str);
            leases.push(format!("--force-with-lease={r}:{before}"));
            refspecs.push(format!("{after}:{r}"));
        }
        if refspecs.is_empty() {
            return Ok(false);
        }
        let mut args = vec!["--atomic", "--no-follow-tags"];
        args.extend(leases.iter().map(String::as_str));
        args.push(&self.url);
        args.extend(refspecs.iter().map(String::as_str));
        self.run("push", &args).context("publish queue branches")?;
        Ok(true)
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
