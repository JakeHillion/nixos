use crate::gitea::Comment;
use crate::queue::{self, Built, CheckReport, CheckState, Entry, Journey, PrInfo, QueueMove};
use anyhow::{Context, Result};
use chrono::{DateTime, TimeDelta};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::path::Path;

const MARKER: &str = "merge-bot/v1 ";
const OPEN: &str = "<!-- ";
const CLOSE: &str = " -->";

#[derive(Deserialize, Serialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Ack {
    Enqueue {
        entry: Box<Entry>,
    },
    Remove {
        key: u64,
        command: Option<u64>,
    },
    Waiting {
        entry: Box<Entry>,
    },
    Join {
        key: u64,
        position: usize,
        checks: Box<CheckReport>,
    },
    Finish {
        key: u64,
        command: Option<u64>,
        event: Box<Event>,
    },
    Refuse {
        command: u64,
    },
    Jump {
        key: u64,
        sequence: usize,
    },
}

impl Ack {
    pub fn command(&self) -> Option<u64> {
        match self {
            Ack::Enqueue { entry } | Ack::Waiting { entry } => Some(entry.command),
            Ack::Remove { command, .. } | Ack::Finish { command, .. } => *command,
            Ack::Join { .. } | Ack::Jump { .. } => None,
            Ack::Refuse { command } => Some(*command),
        }
    }

    pub fn read(comment: &Comment, bot_id: u64) -> Option<Self> {
        if comment.user.as_ref()?.id != bot_id || comment.created_at != comment.updated_at {
            return None;
        }
        let line = comment.body.lines().next()?;
        let json = match line.strip_prefix(OPEN) {
            Some(hidden) => hidden.strip_suffix(CLOSE)?.strip_prefix(MARKER)?,
            None => line.strip_prefix(MARKER)?,
        };
        serde_json::from_str(json).ok()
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
            // serde_json leaves '>' bare, so a title or username could close the HTML comment.
            body: format!(
                "{OPEN}{MARKER}{}{CLOSE}\n\n{text}",
                serde_json::to_string(ack)?.replace('>', "\\u003e")
            ),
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub built: Option<Built>,
}

const HISTORY_LIMIT: usize = 300;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Landed,
    TurnedAway,
    Removed,
    Cancelled,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Event {
    pub outcome: Outcome,
    pub reason: String,
    pub number: u64,
    pub pr: Option<PrInfo>,
    pub username: Option<String>,
    #[serde(flatten)]
    pub journey: Journey,
    pub built_at: Option<u64>,
    pub built: Option<Built>,
    pub finished_at: u64,
    pub target_url: Option<String>,
    pub landing: Option<Landing>,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Landing {
    pub branch: String,
    pub sha: String,
}

#[derive(Clone, Copy)]
pub enum Active {
    Waiting(usize),
    Queued(usize),
}

#[derive(Default, Deserialize, Serialize)]
pub struct State {
    pub cursor: u64,
    pub since: Option<String>,
    pub entries: Vec<Entry>,
    #[serde(default)]
    pub waiting: Vec<Entry>,
    pub base: Option<(String, String)>,
    pub notice: Option<Notice>,
    pub pending: Option<Pending>,
    pub recovered_commands: BTreeSet<u64>,
    #[serde(default)]
    pub history: Vec<Event>,
}

impl State {
    pub fn find(&self, number: u64) -> Option<Active> {
        self.entries
            .iter()
            .position(|e| e.number == number)
            .map(Active::Queued)
            .or_else(|| {
                self.waiting
                    .iter()
                    .position(|e| e.number == number)
                    .map(Active::Waiting)
            })
    }

    pub fn entry_mut(&mut self, active: Active) -> &mut Entry {
        match active {
            Active::Waiting(i) => &mut self.waiting[i],
            Active::Queued(i) => &mut self.entries[i],
        }
    }

    pub fn jump(&mut self, number: u64, user: String, at: u64) -> Option<Ack> {
        let Active::Queued(index) = self.find(number)? else {
            return None;
        };
        let front = usize::from(self.pending.is_some());
        if index <= front {
            return None;
        }
        if let Some(pending) = &mut self.pending
            && let Some(built) = self.entries[0].built.take()
        {
            // Keep the tested build for the landing timeline, not for speculation.
            pending.built = Some(built);
        }
        let mut entry = self.entries.remove(index);
        entry.journey.moves.push(QueueMove { at, user });
        let ack = Ack::Jump {
            key: entry.command,
            sequence: entry.journey.moves.len(),
        };
        self.entries.insert(front, entry);
        for entry in &mut self.entries {
            entry.built = None;
        }
        Some(ack)
    }

    pub fn join(&mut self, index: usize, checks: CheckReport) -> Option<Ack> {
        let entry = &mut self.waiting[index];
        if checks.sha != entry.head {
            return None;
        }
        if checks.state != CheckState::Passed {
            entry.journey.head_checks = Some(checks);
            return None;
        }
        let mut entry = self.waiting.remove(index);
        let position = self.entries.len() + 1;
        let ack = Ack::Join {
            key: entry.command,
            position,
            checks: Box::new(checks.clone()),
        };
        Self::admitted(&mut entry, position, checks);
        self.entries.push(entry);
        Some(ack)
    }

    fn admitted(entry: &mut Entry, position: usize, checks: CheckReport) {
        entry.journey.queued_at = Some(checks.at);
        entry.journey.position = Some(position);
        entry.journey.head_checks = Some(checks);
    }

    pub fn finish(
        &mut self,
        active: Active,
        outcome: Outcome,
        reason: String,
        target_url: Option<String>,
        landing: Option<Landing>,
    ) -> Event {
        let entry = match active {
            Active::Waiting(i) => self.waiting.remove(i),
            Active::Queued(i) => self.entries.remove(i),
        };
        let event = Event {
            outcome,
            reason,
            number: entry.number,
            pr: entry.pr,
            username: Some(entry.username),
            journey: entry.journey,
            built_at: entry.built.as_ref().and_then(|b| b.at),
            built: entry.built,
            finished_at: queue::now(),
            target_url,
            landing,
        };
        self.record(event.clone());
        event
    }

    fn record(&mut self, event: Event) {
        self.history.push(event);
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
        let mut waiting = BTreeMap::<u64, (u64, Entry)>::new();
        for comment in comments {
            let Some(ack) = Ack::read(comment, bot_id) else {
                continue;
            };
            if matches!(ack, Ack::Jump { .. }) {
                continue;
            }
            if let Some(id) = ack.command() {
                state.recovered_commands.insert(id);
            }
            let (number, _) = comment.item()?;
            match ack {
                Ack::Enqueue { mut entry } if number == entry.number => {
                    entry.built = None;
                    queue.insert(number, (comment.id, *entry));
                }
                Ack::Waiting { mut entry } if number == entry.number => {
                    entry.built = None;
                    waiting.insert(number, (comment.id, *entry));
                }
                Ack::Join {
                    key,
                    position,
                    checks,
                } if waiting.get(&number).is_some_and(|(_, e)| {
                    e.command == key && e.head == checks.sha && checks.state == CheckState::Passed
                }) =>
                {
                    let (_, mut entry) = waiting.remove(&number).unwrap();
                    Self::admitted(&mut entry, position, *checks);
                    queue.insert(number, (comment.id, entry));
                }
                Ack::Finish { key, event, .. } if event.number == number => {
                    for entries in [&mut queue, &mut waiting] {
                        if entries.get(&number).is_some_and(|(_, e)| e.command == key) {
                            entries.remove(&number);
                        }
                    }
                    state.record(*event);
                }
                Ack::Remove { command, key } => {
                    if queue
                        .get(&number)
                        .is_some_and(|(_, e)| command.is_some() || e.command == key)
                    {
                        queue.remove(&number);
                    }
                }
                _ => {}
            }
        }
        fn ordered(records: BTreeMap<u64, (u64, Entry)>) -> Vec<Entry> {
            let mut entries: Vec<_> = records.into_values().collect();
            entries.sort_by_key(|(comment, _)| *comment);
            entries.into_iter().map(|(_, entry)| entry).collect()
        }
        state.entries = ordered(queue);
        state.waiting = ordered(waiting);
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

    fn bot_comment(body: &str) -> Comment {
        serde_json::from_value(serde_json::json!({
            "id": 7,
            "user": {"id": 2, "login": "merge-bot"},
            "body": body,
            "issue_url": "",
            "pull_request_url": "",
            "html_url": "",
            "created_at": "2026-01-01T00:00:00Z",
            "updated_at": "2026-01-01T00:00:00Z",
        }))
        .unwrap()
    }

    fn enqueue() -> Ack {
        let mut entry = old_state().entries.remove(0);
        entry.username = "a --> b --!> c".into();
        Ack::Enqueue {
            entry: Box::new(entry),
        }
    }

    #[test]
    fn notice_hides_its_ack_in_an_html_comment() {
        let notice = Notice::new(3, &enqueue(), "Queued").unwrap();
        let (line, text) = notice.body.split_once("\n\n").unwrap();
        assert!(line.starts_with("<!-- merge-bot/v1 {"));
        assert!(line.ends_with("} -->"));
        assert_eq!(line.matches('>').count(), 1);
        assert_eq!(text, "Queued");

        let comment = bot_comment(&notice.body);
        assert!(notice.already_sent(&comment, 2));
        assert!(!notice.already_sent(&comment, 1));
        let other = Notice::new(3, &Ack::Refuse { command: 1 }, "Queued").unwrap();
        assert!(!other.already_sent(&comment, 2));
        let Some(Ack::Enqueue { entry }) = Ack::read(&comment, 2) else {
            panic!("ack not read back");
        };
        assert_eq!(entry.username, "a --> b --!> c");
    }

    #[test]
    fn reads_acks_posted_before_they_were_hidden() {
        let json = serde_json::to_string(&enqueue()).unwrap();
        let comment = bot_comment(&format!("merge-bot/v1 {json}\n\nQueued"));
        let Some(Ack::Enqueue { entry }) = Ack::read(&comment, 2) else {
            panic!("ack not read back");
        };
        assert_eq!(entry.username, "a --> b --!> c");
    }

    #[test]
    fn loads_state_from_before_the_web_ui() {
        let state = old_state();
        assert!(state.history.is_empty());
        assert!(state.entries[0].journey.queued_at.is_none());
        assert!(state.entries[0].pr.is_none());
        assert!(state.entries[0].built.as_ref().unwrap().at.is_none());
    }

    fn entry(number: u64, command: u64) -> Entry {
        Entry {
            number,
            command,
            built: None,
            ..old_state().entries.remove(0)
        }
    }

    fn jump_state() -> State {
        let built = old_state().entries.remove(0).built;
        State {
            entries: (1..=3)
                .map(|n| Entry {
                    built: built.clone(),
                    ..entry(n, n)
                })
                .collect(),
            waiting: vec![entry(4, 4)],
            ..State::default()
        }
    }

    fn assert_jump(state: &State, order: [u64; 3], index: usize) {
        assert_eq!(
            state.entries.iter().map(|e| e.number).collect::<Vec<_>>(),
            order
        );
        assert!(state.entries.iter().all(|entry| entry.built.is_none()));
        let moves = &state.entries[index].journey.moves;
        assert_eq!(moves.len(), 1);
        assert_eq!((moves[0].at, moves[0].user.as_str()), (42, "alice"));
    }

    #[test]
    fn jump_moves_a_queued_pr_to_the_front_and_clears_builds() {
        let mut state = jump_state();
        assert!(matches!(
            state.jump(3, "alice".into(), 42),
            Some(Ack::Jump {
                key: 3,
                sequence: 1
            })
        ));
        let saved = serde_json::to_vec(&state).unwrap();
        assert_jump(&serde_json::from_slice(&saved).unwrap(), [3, 1, 2], 0);
    }

    #[test]
    fn jump_keeps_a_pending_landing_at_the_front() {
        let mut state = jump_state();
        state.pending = Some(Pending {
            number: 1,
            command: 1,
            branch: "main".into(),
            base: "123abc".into(),
            sha: "456def".into(),
            built: None,
        });
        assert!(state.jump(3, "alice".into(), 42).is_some());
        assert_jump(&state, [1, 3, 2], 1);
        let pending = state.pending.as_ref().unwrap();
        assert_eq!((pending.number, pending.sha.as_str()), (1, "456def"));
        assert_eq!(pending.built.as_ref().unwrap().sha, pending.sha);
        assert!(state.jump(3, "alice".into(), 43).is_none());
    }

    #[test]
    fn jump_is_a_noop_for_the_front_a_waiting_pr_or_an_unknown_pr() {
        let mut state = jump_state();
        let before = serde_json::to_value(&state).unwrap();
        for number in [1, 4, 5] {
            assert!(state.jump(number, "alice".into(), 42).is_none());
        }
        assert_eq!(serde_json::to_value(&state).unwrap(), before);
    }

    #[test]
    fn recovery_ignores_jump_notices() {
        let mut state = jump_state();
        let mut comments: Vec<_> = state
            .entries
            .iter()
            .map(|entry| {
                let ack = Ack::Enqueue {
                    entry: Box::new(entry.clone()),
                };
                let mut comment =
                    bot_comment(&Notice::new(entry.number, &ack, "Queued").unwrap().body);
                comment.id = entry.command;
                comment.pull_request_url =
                    format!("https://example.test/admin/repo/pulls/{}", entry.number);
                comment
            })
            .collect();
        let ack = state.jump(3, "alice".into(), 42).unwrap();
        comments.push(bot_comment(
            &Notice::new(3, &ack, "Moved to the front of the merge queue by alice.")
                .unwrap()
                .body,
        ));
        let recovered = State::recover(&comments, 2).unwrap();
        assert_eq!(
            recovered
                .entries
                .iter()
                .map(|e| e.number)
                .collect::<Vec<_>>(),
            [1, 2, 3]
        );
        assert!(recovered.entries.iter().all(|e| e.journey.moves.is_empty()));
    }

    fn report(entry: &Entry, check: &queue::Check, at: u64) -> CheckReport {
        CheckReport::new(&entry.head, check, &[], at)
    }

    #[test]
    fn only_a_pass_on_the_expected_head_joins_and_it_joins_at_the_back() {
        let mut state = State {
            entries: vec![entry(2, 1)],
            waiting: vec![entry(3, 4)],
            ..State::default()
        };
        let missing = report(
            &state.waiting[0],
            &queue::Check::Missing(vec!["ci/*".into()]),
            9,
        );
        assert!(state.join(0, missing).is_none());
        let mut passed = report(&state.waiting[0], &queue::Check::Passed, 10);
        passed.sha = "previous".into();
        assert!(state.join(0, passed).is_none());
        let failed = report(
            &state.waiting[0],
            &queue::Check::Failed("check failed".to_owned().into()),
            11,
        );
        assert!(state.join(0, failed).is_none());
        assert_eq!(state.entries.len(), 1);
        assert_eq!(
            state.waiting[0].journey.head_checks.as_ref().unwrap().state,
            CheckState::Failed
        );
        let passed = report(&state.waiting[0], &queue::Check::Passed, 12);
        assert!(matches!(
            state.join(0, passed),
            Some(Ack::Join { position: 2, .. })
        ));
        assert!(state.waiting.is_empty());
        assert_eq!(
            state.entries.iter().map(|e| e.number).collect::<Vec<_>>(),
            [2, 3]
        );
        assert_eq!(state.entries[1].journey.queued_at, Some(12));
    }

    #[test]
    fn restores_waiting_entries_join_order_and_outcomes_from_notices() {
        let mut state = State::default();
        let mut comments = Vec::new();
        let mut push = |number, ack: Ack| {
            let mut comment = bot_comment(&Notice::new(number, &ack, "Acknowledged").unwrap().body);
            comment.id = 20 + comments.len() as u64;
            comment.pull_request_url = format!("https://example.test/admin/repo/pulls/{number}");
            comments.push(comment);
        };
        for number in 1..=5 {
            let mut e = entry(number, number);
            e.journey.requested_at = Some(1);
            push(
                number,
                Ack::Waiting {
                    entry: Box::new(e.clone()),
                },
            );
            state.waiting.push(e);
        }
        let passing = report(&state.waiting[2], &queue::Check::Passed, 3);
        push(3, state.join(2, passing).unwrap());
        let passing = report(&state.waiting[0], &queue::Check::Passed, 4);
        push(1, state.join(0, passing).unwrap());
        let failed = report(
            &state.waiting[1],
            &queue::Check::Failed("check failed".to_owned().into()),
            5,
        );
        assert!(state.join(1, failed).is_none());
        for (number, command, outcome) in [
            (4, None, Outcome::TurnedAway),
            (5, Some(19), Outcome::Cancelled),
        ] {
            let event = state.finish(Active::Waiting(1), outcome, "Test".into(), None, None);
            push(
                number,
                Ack::Finish {
                    key: number,
                    command,
                    event: Box::new(event),
                },
            );
        }
        let recovered = State::recover(&comments, 2).unwrap();
        assert_eq!(
            recovered
                .waiting
                .iter()
                .map(|e| e.number)
                .collect::<Vec<_>>(),
            [2]
        );
        assert_eq!(recovered.waiting[0].journey.requested_at, Some(1));
        assert_eq!(
            recovered
                .entries
                .iter()
                .map(|e| e.number)
                .collect::<Vec<_>>(),
            [3, 1]
        );
        assert_eq!(recovered.entries[1].journey.position, Some(2));
        assert_eq!(recovered.entries[1].journey.queued_at, Some(4));
        assert_eq!(recovered.history[0].outcome, Outcome::TurnedAway);
        assert_eq!(
            recovered.history[0]
                .journey
                .head_checks
                .as_ref()
                .unwrap()
                .at,
            5
        );
        assert_eq!(recovered.history[1].outcome, Outcome::Cancelled);
        assert_eq!(recovered.recovered_commands, [1, 2, 3, 4, 5, 19].into());
        let saved = serde_json::to_vec(&state).unwrap();
        let loaded: State = serde_json::from_slice(&saved).unwrap();
        assert_eq!(loaded.waiting[0].number, 2);
        assert_eq!(loaded.history[0].outcome, Outcome::TurnedAway);
        assert_eq!(loaded.entries[1].journey.queued_at, Some(4));
    }

    #[test]
    fn legacy_enqueues_recover_as_already_queued_and_legacy_removals_finish_them() {
        let url = "https://example.test/admin/repo/pulls/3";
        let mut enqueue = bot_comment(
            r#"merge-bot/v1 {"action":"enqueue","entry":{"number":3,"head":"a","base":"main","user_id":1,"username":"alice","strategy":"rebase","command":1,"built":null,"queued_at":42}}"#,
        );
        enqueue.pull_request_url = url.into();
        let restored = State::recover(std::slice::from_ref(&enqueue), 2).unwrap();
        assert_eq!(restored.entries[0].journey.queued_at, Some(42));
        assert!(restored.entries[0].journey.requested_at.is_none());
        assert!(restored.waiting.is_empty());
        let mut cancel =
            bot_comment(r#"<!-- merge-bot/v1 {"action":"remove","key":8,"command":8} -->"#);
        cancel.pull_request_url = url.into();
        cancel.id = 9;
        let restored = State::recover(&[enqueue, cancel], 2).unwrap();
        assert!(restored.entries.is_empty());
        assert_eq!(restored.recovered_commands, [1, 8].into());
    }

    #[test]
    fn loads_legacy_events_with_no_invented_stages() {
        let event: Event = serde_json::from_str(r#"{"outcome":"landed","reason":"Landed in abc","number":3,"pr":null,"queued_at":8,"built_at":10,"finished_at":12,"target_url":null}"#).unwrap();
        assert_eq!(event.outcome, Outcome::Landed);
        assert_eq!(event.journey.queued_at, Some(8));
        assert_eq!(event.built_at, Some(10));
        assert!(event.journey.head_checks.is_none());
        assert!(event.landing.is_none());
    }

    #[test]
    fn history_keeps_only_the_most_recent_events() {
        let mut state = State::default();
        let mut entry = old_state().entries.remove(0);
        for n in 1..=HISTORY_LIMIT as u64 + 3 {
            entry.number = n;
            state.entries.push(entry.clone());
            state.finish(
                Active::Queued(0),
                Outcome::Removed,
                "Test removal".into(),
                None,
                None,
            );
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
