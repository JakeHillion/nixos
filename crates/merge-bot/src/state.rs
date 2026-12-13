use crate::gitea::Comment;
use crate::queue::{self, Entry, PrInfo};
use anyhow::{Context, Result};
use chrono::{DateTime, TimeDelta};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::path::Path;

const MARKER: &str = "merge-bot/v1 ";

#[derive(Deserialize, Serialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Ack {
    Enqueue { entry: Box<Entry> },
    Remove { key: u64, command: Option<u64> },
    Refuse { command: u64 },
}

impl Ack {
    pub fn command(&self) -> Option<u64> {
        match self {
            Ack::Enqueue { entry } => Some(entry.command),
            Ack::Remove { command, .. } => *command,
            Ack::Refuse { command } => Some(*command),
        }
    }

    pub fn read(comment: &Comment, bot_id: u64) -> Option<Self> {
        if comment.user.as_ref()?.id != bot_id || comment.created_at != comment.updated_at {
            return None;
        }
        serde_json::from_str(comment.body.lines().next()?.strip_prefix(MARKER)?).ok()
    }
}

#[derive(Deserialize, Serialize)]
pub struct Notice {
    pub number: u64,
    pub body: String,
}

impl Notice {
    pub fn new(number: u64, ack: &Ack, text: &str) -> Result<Self> {
        Ok(Self {
            number,
            body: format!("{MARKER}{}\n\n{text}", serde_json::to_string(ack)?),
        })
    }

    pub fn already_sent(&self, comment: &Comment, bot_id: u64) -> bool {
        comment.user.as_ref().is_some_and(|user| user.id == bot_id)
            && comment.body.lines().next() == self.body.lines().next()
    }
}

#[derive(Deserialize, Serialize)]
pub struct Pending {
    pub number: u64,
    pub command: u64,
    pub branch: String,
    pub base: String,
    pub sha: String,
}

const HISTORY_LIMIT: usize = 50;

#[derive(Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Landed,
    Removed,
    Cancelled,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Event {
    pub outcome: Outcome,
    pub reason: String,
    pub number: u64,
    pub pr: Option<PrInfo>,
    pub queued_at: Option<u64>,
    pub built_at: Option<u64>,
    pub finished_at: u64,
    pub target_url: Option<String>,
}

#[derive(Default, Deserialize, Serialize)]
pub struct State {
    pub cursor: u64,
    pub since: Option<String>,
    pub entries: Vec<Entry>,
    pub base: Option<(String, String)>,
    pub notice: Option<Notice>,
    pub pending: Option<Pending>,
    pub recovered_commands: BTreeSet<u64>,
    #[serde(default)]
    pub history: Vec<Event>,
}

impl State {
    pub fn finish(
        &mut self,
        index: usize,
        outcome: Outcome,
        reason: String,
        target_url: Option<String>,
    ) {
        let entry = self.entries.remove(index);
        self.history.push(Event {
            outcome,
            reason,
            number: entry.number,
            pr: entry.pr,
            queued_at: entry.queued_at,
            built_at: entry.built.and_then(|b| b.at),
            finished_at: queue::now(),
            target_url,
        });
        self.history
            .drain(..self.history.len().saturating_sub(HISTORY_LIMIT));
    }

    pub fn load(path: &Path) -> Result<Option<Self>> {
        match fs::read(path) {
            Ok(bytes) => Ok(Some(
                serde_json::from_slice(&bytes).context("invalid queue state JSON")?,
            )),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let temporary = path.with_extension("tmp");
        let mut file = File::create(&temporary)?;
        serde_json::to_writer(&mut file, self)?;
        file.write_all(b"\n")?;
        file.sync_all()?;
        fs::rename(temporary, path)?;
        File::open(path.parent().context("state path has no parent")?)?.sync_all()?;
        Ok(())
    }

    pub fn advance(&mut self, comment: &Comment) -> Result<()> {
        // Gitea filters by update time with second precision; include the boundary again.
        let since = DateTime::parse_from_rfc3339(&comment.created_at)? - TimeDelta::seconds(2);
        self.cursor = comment.id;
        self.since = Some(since.to_rfc3339());
        self.recovered_commands.remove(&comment.id);
        Ok(())
    }

    pub fn recover(comments: &[Comment], bot_id: u64) -> Result<Self> {
        let mut state = Self::default();
        let mut queue = BTreeMap::<u64, (u64, Entry)>::new();
        for comment in comments {
            let Some(ack) = Ack::read(comment, bot_id) else {
                continue;
            };
            if let Some(id) = ack.command() {
                state.recovered_commands.insert(id);
            }
            let (number, _) = comment.item()?;
            match ack {
                Ack::Enqueue { mut entry } if number == entry.number => {
                    entry.built = None;
                    queue.insert(number, (comment.id, *entry));
                }
                Ack::Remove { .. } => {
                    queue.remove(&number);
                }
                _ => {}
            }
        }
        let mut entries: Vec<_> = queue.into_values().collect();
        entries.sort_by_key(|(comment, _)| *comment);
        state.entries = entries.into_iter().map(|(_, entry)| entry).collect();
        Ok(state)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn old_state() -> State {
        serde_json::from_str(
            r#"{
            "cursor":1,"since":null,"base":null,"notice":null,"pending":null,
            "recovered_commands":[],"entries":[{
                "number":3,"head":"abcdef","base":"main","user_id":1,
                "username":"alice","strategy":"rebase","command":1,
                "built":{"parent":"123abc","sha":"456def"}
            }]
        }"#,
        )
        .unwrap()
    }

    #[test]
    fn loads_state_from_before_the_web_ui() {
        let state = old_state();
        assert!(state.history.is_empty());
        assert!(state.entries[0].queued_at.is_none());
        assert!(state.entries[0].pr.is_none());
        assert!(state.entries[0].built.as_ref().unwrap().at.is_none());
    }

    #[test]
    fn history_keeps_only_the_most_recent_events() {
        let mut state = State::default();
        let mut entry = old_state().entries.remove(0);
        for n in 1..=HISTORY_LIMIT as u64 + 3 {
            entry.number = n;
            state.entries.push(entry.clone());
            state.finish(0, Outcome::Removed, "Test removal".into(), None);
        }
        assert!(state.entries.is_empty());
        assert_eq!(state.history.len(), HISTORY_LIMIT);
        assert_eq!(state.history[0].number, 4);
        assert_eq!(
            state.history.last().unwrap().number,
            HISTORY_LIMIT as u64 + 3
        );
    }
}
