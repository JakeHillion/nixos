use anyhow::{Context, Result, anyhow, bail, ensure};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Strategy {
    Merge,
    Rebase,
    RebaseMerge,
    Squash,
}

impl Strategy {
    pub fn name(self) -> &'static str {
        match self {
            Strategy::Merge => "merge",
            Strategy::Rebase => "rebase",
            Strategy::RebaseMerge => "rebase-merge",
            Strategy::Squash => "squash",
        }
    }
}

pub struct Pull<'a> {
    pub number: u64,
    pub title: &'a str,
    pub body: &'a str,
    pub branch: &'a str,
    pub base: &'a str,
    pub head: &'a str,
    /// For a stacked PR, its parent's head: the PR's commits are those past it.
    pub since: Option<&'a str>,
    pub author_name: &'a str,
    pub author_email: &'a str,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Applied {
    Commit(String),
    Rejected(String),
}

pub struct Git {
    path: PathBuf,
    name: String,
    email: String,
}

impl Git {
    pub fn open(path: &Path, name: String, email: String) -> Result<Self> {
        let git = Self {
            path: path.to_owned(),
            name,
            email,
        };
        if !path.join("HEAD").is_file() {
            std::fs::create_dir_all(path)?;
            git.text(&["init", "--bare", "--template="])?;
        }
        Ok(git)
    }

    pub(crate) fn command(&self) -> Command {
        let mut cmd = Command::new("git");
        cmd.current_dir(&self.path)
            .env_clear()
            .envs(std::env::vars_os().filter(|(k, _)| {
                matches!(k.to_str(), Some("PATH" | "SSL_CERT_FILE" | "SSL_CERT_DIR"))
            }))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_COMMITTER_NAME", &self.name)
            .env("GIT_COMMITTER_EMAIL", &self.email)
            .env("GIT_AUTHOR_NAME", &self.name)
            .env("GIT_AUTHOR_EMAIL", &self.email)
            .env("LC_ALL", "C");
        cmd
    }

    fn run(&self, args: &[&str], input: Option<&[u8]>) -> Result<Output> {
        let mut cmd = self.command();
        cmd.args(args);
        if let Some(input) = input {
            let mut child = cmd
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()?;
            let written = child.stdin.take().unwrap().write_all(input);
            let output = child.wait_with_output()?;
            written?;
            Ok(output)
        } else {
            Ok(cmd.output()?)
        }
    }

    fn checked(&self, args: &[&str], input: Option<&[u8]>) -> Result<Vec<u8>> {
        let out = self.run(args, input)?;
        ensure!(
            out.status.success(),
            "git {} failed: {}",
            args[0],
            String::from_utf8_lossy(&out.stderr).trim()
        );
        Ok(out.stdout)
    }

    pub fn text(&self, args: &[&str]) -> Result<String> {
        Ok(String::from_utf8(self.checked(args, None)?)?
            .trim()
            .to_owned())
    }

    pub fn ancestor(&self, base: &str, head: &str) -> Result<bool> {
        match self
            .run(&["merge-base", "--is-ancestor", base, head], None)?
            .status
            .code()
        {
            Some(0) => Ok(true),
            Some(1) => Ok(false),
            code => bail!("git merge-base failed ({code:?})"),
        }
    }

    fn tree(&self, tip: &str, head: &str, base: Option<&str>) -> Result<Applied> {
        let base_arg = base.map(|base| format!("--merge-base={base}"));
        let mut args = vec!["merge-tree", "--write-tree"];
        if let Some(base_arg) = &base_arg {
            args.push(base_arg);
        }
        args.extend([tip, head]);
        let out = self.run(&args, None)?;
        let text = String::from_utf8_lossy(&out.stdout);
        match out.status.code() {
            Some(0) => Ok(Applied::Commit(
                text.lines().next().context("missing tree")?.into(),
            )),
            Some(1) => Ok(Applied::Rejected(
                "does not apply cleanly (merge conflict)".into(),
            )),
            code => bail!(
                "git merge-tree failed ({code:?}): {}",
                String::from_utf8_lossy(&out.stderr)
            ),
        }
    }

    fn store(&self, bytes: &[u8]) -> Result<String> {
        Ok(String::from_utf8(self.checked(
            &["hash-object", "-t", "commit", "-w", "--stdin"],
            Some(bytes),
        )?)?
        .trim()
        .into())
    }

    fn commit(
        &self,
        tree: &str,
        parents: &[&str],
        message: &str,
        pull: Option<&Pull<'_>>,
    ) -> Result<String> {
        let mut args = vec!["commit-tree", tree];
        for parent in parents {
            args.extend(["-p", parent]);
        }
        let mut cmd = self.command();
        cmd.args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(pull) = pull {
            cmd.env("GIT_AUTHOR_NAME", pull.author_name)
                .env("GIT_AUTHOR_EMAIL", pull.author_email);
        }
        let mut child = cmd.spawn()?;
        let written = child.stdin.take().unwrap().write_all(message.as_bytes());
        let output = child.wait_with_output()?;
        written?;
        ensure!(
            output.status.success(),
            "git commit-tree failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        Ok(String::from_utf8(output.stdout)?.trim().into())
    }

    fn raw(&self, sha: &str) -> Result<Vec<u8>> {
        self.checked(&["cat-file", "commit", sha], None)
    }

    /// The PR's own commits, oldest first. A stacked PR's are those past its parent's
    /// head, as Gitea shows them, less any the queue base already has.
    fn commits(&self, tip: &str, pull: &Pull<'_>) -> Result<String> {
        let exclude = match pull.since {
            Some(since) => vec![format!("^{since}"), format!("^{tip}")],
            None => vec![format!("^{}", self.text(&["merge-base", tip, pull.head])?)],
        };
        let mut args = vec!["rev-list", "--topo-order", "--reverse", pull.head];
        args.extend(exclude.iter().map(String::as_str));
        self.text(&args)
    }

    pub fn apply(&self, strategy: Strategy, tip: &str, pull: &Pull<'_>) -> Result<Applied> {
        let merge_message = format!(
            "Merge pull request '{}' (#{}) from {} into {}\n",
            pull.title, pull.number, pull.branch, pull.base
        );
        if self.ancestor(pull.head, tip)? {
            return Ok(Applied::Rejected(
                "PR head is already in the queue base".into(),
            ));
        }
        match strategy {
            Strategy::Merge
                if pull
                    .since
                    .map(|since| self.ancestor(since, tip))
                    .transpose()?
                    == Some(false) =>
            {
                Ok(Applied::Rejected(
                    "merging would also bring in the original commits of the PR it is stacked on, which the queue rewrote; use rebase, rebase-merge or squash".into(),
                ))
            }
            Strategy::Merge => match self.tree(tip, pull.head, None)? {
                Applied::Commit(tree) => Ok(Applied::Commit(self.commit(
                    &tree,
                    &[tip, pull.head],
                    &merge_message,
                    None,
                )?)),
                rejected => Ok(rejected),
            },
            Strategy::Squash => {
                let Applied::Commit(tree) = self.tree(tip, pull.head, pull.since)? else {
                    return Ok(Applied::Rejected(
                        "does not apply cleanly (squash conflict)".into(),
                    ));
                };
                let commits = self.commits(tip, pull)?;
                let mut message = format!("{} (#{})\n", pull.title, pull.number);
                if !pull.body.is_empty() {
                    message.push('\n');
                    message.push_str(pull.body);
                    if !message.ends_with('\n') {
                        message.push('\n');
                    }
                }
                let sha = self.commit(&tree, &[tip], &message, Some(pull))?;
                // Use the oldest commit carrying an ID, even when earlier commits have none.
                for original in commits.lines() {
                    let raw = self.raw(original)?;
                    let (headers, _) = parse_commit(&raw)?;
                    if let Some(id) = headers.iter().find(|h| h.starts_with(b"change-id ")) {
                        let raw = self.raw(&sha)?;
                        let (mut headers, message) = parse_commit(&raw)?;
                        headers.push(id);
                        return Ok(Applied::Commit(self.store(&assemble(&headers, message))?));
                    }
                }
                Ok(Applied::Commit(sha))
            }
            Strategy::Rebase | Strategy::RebaseMerge => {
                let commits = self.commits(tip, pull)?;
                let committer = self.text(&["var", "GIT_COMMITTER_IDENT"])?;
                let mut parent = tip.to_owned();
                for original in commits.lines() {
                    let raw = self.raw(original)?;
                    let (headers, message) = parse_commit(&raw)?;
                    let parents: Vec<_> = headers
                        .iter()
                        .filter_map(|h| h.strip_prefix(b"parent "))
                        .collect();
                    let old_parent = match parents.as_slice() {
                        [old_parent] => std::str::from_utf8(old_parent)?,
                        [first, second] => {
                            let recorded = headers
                                .iter()
                                .find_map(|h| h.strip_prefix(b"tree "))
                                .context("missing tree")?;
                            // Check the original parents, so the queue tip cannot mask a merge edit.
                            let merged = self.tree(
                                std::str::from_utf8(first)?,
                                std::str::from_utf8(second)?,
                                None,
                            )?;
                            if matches!(merged, Applied::Commit(tree) if tree.as_bytes() == recorded)
                            {
                                continue;
                            }
                            return Ok(Applied::Rejected(format!(
                                "cannot rebase merge commit {original}: a clean merge of its parents does not reproduce its tree"
                            )));
                        }
                        _ => {
                            return Ok(Applied::Rejected(format!(
                                "cannot rebase commit {original} with {} parents",
                                parents.len()
                            )));
                        }
                    };
                    let tree = match self.tree(&parent, original, Some(old_parent))? {
                        Applied::Commit(tree) => tree,
                        rejected => return Ok(rejected),
                    };
                    let tree = format!("tree {tree}");
                    let new_parent = format!("parent {parent}");
                    let committer = format!("committer {committer}");
                    let rewritten: Vec<_> = headers
                        .into_iter()
                        .filter_map(|h| {
                            let (key, _) =
                                h.split_at(h.iter().position(|&b| b == b' ').unwrap_or(h.len()));
                            match key {
                                b"tree" => Some(tree.as_bytes()),
                                b"parent" => Some(new_parent.as_bytes()),
                                b"committer" => Some(committer.as_bytes()),
                                b"gpgsig" | b"gpgsig-sha256" => None,
                                _ => Some(h),
                            }
                        })
                        .collect();
                    parent = self.store(&assemble(&rewritten, message))?;
                }
                if strategy == Strategy::RebaseMerge {
                    let tree = match self.tree(tip, &parent, None)? {
                        Applied::Commit(tree) => tree,
                        rejected => return Ok(rejected),
                    };
                    parent = self.commit(&tree, &[tip, &parent], &merge_message, None)?;
                }
                Ok(Applied::Commit(parent))
            }
        }
    }
}

fn parse_commit(raw: &[u8]) -> Result<(Vec<&[u8]>, &[u8])> {
    let end = raw
        .windows(2)
        .position(|w| w == b"\n\n")
        .ok_or_else(|| anyhow!("invalid commit headers"))?;
    let mut start = 0;
    let mut headers = Vec::new();
    for (i, pair) in raw[..end].windows(2).enumerate() {
        if pair[0] == b'\n' && pair[1] != b' ' {
            headers.push(&raw[start..i]);
            start = i + 1;
        }
    }
    headers.push(&raw[start..end]);
    Ok((headers, &raw[end + 2..]))
}

fn assemble(headers: &[&[u8]], message: &[u8]) -> Vec<u8> {
    let mut raw = headers.join(&b'\n');
    raw.extend_from_slice(b"\n\n");
    raw.extend_from_slice(message);
    raw
}

#[cfg(test)]
mod tests;
