use crate::{
    gitea::{RepoName, Status},
    queue::{self, Check, Entry, PrInfo},
    state::{Event, Outcome},
};
use axum::response::{Html, IntoResponse, Response};
use chrono::DateTime;
use reqwest::Url;
use std::{collections::BTreeMap, fmt::Write, sync::Arc};

const DEFAULT_BUILD: u64 = 180;
const LAND_TIME: u64 = 10;
const RECENT_LANDINGS: usize = 10;

pub struct RepoView {
    pub branch: String,
    pub entries: Vec<Entry>,
    pub history: Vec<Event>,
    pub checks: BTreeMap<u64, ChecksView>,
}

pub struct ChecksView {
    sha: String,
    passed: bool,
    statuses: Vec<StatusView>,
    missing: Vec<String>,
}

struct StatusView {
    status: Status,
    started_at: Option<u64>,
}

impl ChecksView {
    pub fn new(sha: &str, check: &Check, statuses: &[Status]) -> Self {
        let mut contexts = BTreeMap::<_, Vec<_>>::new();
        for status in statuses {
            contexts.entry(&status.context).or_default().push(status);
        }
        let statuses = contexts
            .into_values()
            .map(|mut history| {
                history.sort_unstable_by_key(|s| std::cmp::Reverse(s.id));
                let latest = history[0];
                // Gitea appends a new status for each update. Use the preceding pending
                // statuses from this attempt rather than timing only the final update.
                let started_at = history[1..]
                    .iter()
                    .take_while(|s| is_running(&s.status))
                    .filter_map(|s| timestamp(&s.created_at))
                    .min()
                    .or_else(|| {
                        is_running(&latest.status)
                            .then(|| timestamp(&latest.created_at))
                            .flatten()
                    });
                StatusView {
                    status: latest.clone(),
                    started_at,
                }
            })
            .collect();
        Self {
            sha: sha.to_owned(),
            passed: *check == Check::Passed,
            statuses,
            missing: match check {
                Check::Missing(contexts) => contexts.clone(),
                _ => Vec::new(),
            },
        }
    }
}

impl RepoView {
    fn checks_for(&self, entry: &Entry) -> Option<&ChecksView> {
        let checks = self.checks.get(&entry.number)?;
        (entry.built.as_ref()?.sha == checks.sha).then_some(checks)
    }

    fn durations(&self) -> Vec<u64> {
        let mut durations: Vec<_> = self
            .history
            .iter()
            .rev()
            .filter(|event| event.outcome == Outcome::Landed)
            .filter_map(|event| event.finished_at.checked_sub(event.built_at?))
            .take(RECENT_LANDINGS)
            .collect();
        durations.sort_unstable();
        durations
    }

    fn estimates(&self, now: u64, typical: u64) -> Vec<u64> {
        landing_times(
            self.entries.iter().map(|entry| {
                if self.checks_for(entry).is_some_and(|checks| checks.passed) {
                    now
                } else {
                    entry
                        .built
                        .as_ref()
                        .and_then(|b| b.at)
                        .unwrap_or(now)
                        .saturating_add(typical)
                }
            }),
            now,
        )
    }
}

fn median(sorted: &[u64]) -> Option<u64> {
    let mid = sorted.len() / 2;
    let high = *sorted.get(mid)?;
    Some(if sorted.len().is_multiple_of(2) {
        sorted[mid - 1] + (high - sorted[mid - 1]) / 2
    } else {
        high
    })
}

fn landing_times(build_finishes: impl Iterator<Item = u64>, now: u64) -> Vec<u64> {
    build_finishes
        .scan(now, |ahead, own| {
            *ahead = (*ahead).max(own).saturating_add(LAND_TIME);
            Some(*ahead)
        })
        .collect()
}

pub(super) fn sign_in() -> Response {
    page(
        None,
        false,
        "<p>Sign in to see the merge queues you have access to.</p><form action=\"/login\" method=\"get\"><button>Sign in with Gitea</button></form>",
    )
}

pub(super) fn home(login: &str, repos: &[(RepoName, Arc<RepoView>)]) -> Response {
    let mut content = String::new();
    for (name, repo) in repos {
        repo_box(&mut content, name, repo, true, queue::now());
    }
    if content.is_empty() {
        content.push_str("<p>No merge queues available.</p>");
    }
    page(Some(login), true, &content)
}

pub(super) fn repo(login: &str, name: &RepoName, repo: &RepoView) -> Response {
    let mut content = String::new();
    repo_box(&mut content, name, repo, false, queue::now());
    page(Some(login), true, &content)
}

pub(super) fn pull(login: &str, name: &RepoName, repo: &RepoView, number: u64) -> Response {
    let now = queue::now();
    let mut content = format!("<section><h2><a href=\"/{name}\">{name}</a> · #{number}</h2>");
    let queued = repo.entries.iter().position(|entry| entry.number == number);
    if let Some(index) = queued {
        let typical = median(&repo.durations()).unwrap_or(DEFAULT_BUILD);
        let estimate = repo.estimates(now, typical)[index];
        content.push_str("<ul class=\"queue\">");
        queue_row(&mut content, name, repo, index, estimate, now);
        content.push_str("</ul>");
    } else if let Some(event) = repo
        .history
        .iter()
        .rev()
        .find(|event| event.number == number)
    {
        content.push_str("<ul>");
        event_row(&mut content, name, event, true);
        content.push_str("</ul>");
    } else {
        content.push_str("<p>Not in the queue.</p>");
    }
    content.push_str("</section>");
    page(Some(login), queued.is_some(), &content)
}

fn page(login: Option<&str>, refresh: bool, content: &str) -> Response {
    let refresh = if refresh {
        "<meta http-equiv=\"refresh\" content=\"30\">"
    } else {
        ""
    };
    let session = login.map_or_else(String::new, |login| format!(
        "<form action=\"/logout\" method=\"post\"><span>{}</span> <button>Sign out</button></form>",
        escape(login)
    ));
    Html(format!(r#"<!doctype html><html lang="en"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">{refresh}
<title>Merge queue</title><style>
:root {{color-scheme: light dark; font: 16px system-ui,sans-serif}}
body {{max-width: 62rem; margin: auto; padding: 1rem}}
header, .row {{display:flex; flex-wrap:wrap; justify-content:space-between; align-items:baseline; gap:.5rem 1rem}}
section {{border:1px solid gray; border-radius:.5rem; padding:1rem; margin:1rem 0; overflow-wrap:anywhere}}
h2, h3, ul, p {{margin:.5rem 0}}
h2 {{font-size:1.2rem}} h3 {{font-size:1rem}} a {{color:inherit}}
li + li {{margin-top:.5rem}} summary {{cursor:pointer}} button {{font:inherit; cursor:pointer}}
.queue, .checks {{list-style:none; padding:0}} .queue > li {{border-top:1px solid gray; padding:.5rem 0}}
.checks {{display:flex; flex-wrap:wrap; gap:.25rem 1rem}} .checks li {{margin:0}}
small {{font-size:.85rem}} .passed {{color:light-dark(#17643b,#91dfa8)}}
.failed {{color:light-dark(#a22822,#ffa7a2)}} .running {{color:light-dark(#855400,#ffd18a)}}
</style></head><body><header><h1><a href="/">Merge queue</a></h1>{session}</header>
<main>{content}</main></body></html>"#)).into_response()
}

fn repo_box(out: &mut String, name: &RepoName, repo: &RepoView, compact: bool, now: u64) {
    let heading = format!("{name} into {}", escape(&repo.branch));
    let entries = &repo.entries;
    let removed: Vec<_> = repo
        .history
        .iter()
        .rev()
        .filter(|event| {
            event.outcome != Outcome::Landed && now.saturating_sub(event.finished_at) < 86400
        })
        .collect();
    if compact && entries.is_empty() {
        write!(out, "<section><div class=\"row\"><h2>{heading}</h2><span>Queue empty · <a href=\"/{name}\">history</a></span></div>").unwrap();
    } else {
        write!(out, "<section><h2><a href=\"/{name}\">{heading}</a></h2>").unwrap();
        if entries.is_empty() {
            out.push_str("<p>Queue empty</p>");
        } else {
            let durations = repo.durations();
            let typical = median(&durations).unwrap_or(DEFAULT_BUILD);
            let estimates = repo.estimates(now, typical);
            let recent = if let Some((&short, &long)) = durations.first().zip(durations.last()) {
                let (short, long) = (duration(short), duration(long));
                if short == long {
                    format!("recent PRs took {short}")
                } else {
                    format!("recent PRs took {short}–{long}")
                }
            } else {
                format!(
                    "no recent timings; assuming {}/build",
                    duration(DEFAULT_BUILD)
                )
            };
            write!(
                out,
                "<p>{} queued · next lands in about {} · {recent}</p><ul class=\"queue\">",
                entries.len(),
                duration(estimates[0] - now)
            )
            .unwrap();
            for (index, estimate) in estimates.into_iter().enumerate() {
                queue_row(out, name, repo, index, estimate, now);
            }
            out.push_str("</ul><small>Estimates assume all checks pass.</small>");
        }
    }
    if !removed.is_empty() {
        out.push_str("<h3>Removed <small>(last 24 hours)</small></h3><ul>");
        for event in removed {
            event_row(out, name, event, false);
        }
        out.push_str("</ul>");
    }
    if !compact || !entries.is_empty() {
        out.push_str("<details><summary>Landed</summary>");
        let mut landed = repo
            .history
            .iter()
            .rev()
            .filter(|event| event.outcome == Outcome::Landed)
            .take(RECENT_LANDINGS)
            .peekable();
        if landed.peek().is_some() {
            out.push_str("<ul>");
            for event in landed {
                event_row(out, name, event, false);
            }
            out.push_str("</ul>");
        } else {
            out.push_str("<p>No recent landings.</p>");
        }
        out.push_str("</details>");
    }
    out.push_str("</section>");
}

fn queue_row(
    out: &mut String,
    name: &RepoName,
    repo: &RepoView,
    index: usize,
    estimate: u64,
    now: u64,
) {
    let entry = &repo.entries[index];
    let checks = repo.checks_for(entry);
    let (class, state) = match checks {
        Some(checks) if checks.passed => (
            "passed",
            match index.checked_sub(1) {
                Some(ahead) => format!("Ready, waiting for #{}", repo.entries[ahead].number),
                None => "Ready to land".into(),
            },
        ),
        Some(checks) if !checks.statuses.is_empty() => ("running", "Building".into()),
        _ => ("", "Waiting for checks to start".into()),
    };
    write!(out, "<li><div class=\"row\"><div><strong>{}. {}</strong><br><small>{} · {} · {}</small></div><div><strong class=\"{class}\">{state}</strong><br><small>Est. lands in {}</small></div></div>",
        index + 1, pr_title(entry.number, entry.pr.as_ref()), pr_number(name, entry.number), pr_author(entry.pr.as_ref()),
        entry.queued_at.map_or_else(|| "queue time unknown".into(), |at| format!("queued {} ago", duration(now.saturating_sub(at)))),
        duration(estimate - now),
    ).unwrap();
    if let Some(checks) = checks {
        out.push_str("<ul class=\"checks\">");
        for result in &checks.statuses {
            let status = &result.status;
            let (class, state, finish) = match status.status.as_str() {
                "success" => (
                    "passed",
                    "Passed",
                    timestamp(&status.updated_at).or_else(|| timestamp(&status.created_at)),
                ),
                "failure" | "error" => (
                    "failed",
                    "Failed",
                    timestamp(&status.updated_at).or_else(|| timestamp(&status.created_at)),
                ),
                other if is_running(other) => ("running", "Running", Some(now)),
                other => ("", other, None),
            };
            let elapsed = result
                .started_at
                .or(entry.built.as_ref().and_then(|b| b.at))
                .zip(finish)
                .map_or_else(String::new, |(start, finish)| {
                    format!(" · {}", duration(finish.saturating_sub(start)))
                });
            let label = format!("{}: {}{elapsed}", escape(&status.context), escape(state));
            let check = external_link(&status.target_url, &label).unwrap_or(label);
            write!(out, "<li class=\"{class}\"><small>{check}</small></li>").unwrap();
        }
        for missing in &checks.missing {
            write!(
                out,
                "<li><small>{}: Not reported</small></li>",
                escape(missing)
            )
            .unwrap();
        }
        out.push_str("</ul>");
    }
    out.push_str("</li>");
}

fn event_row(out: &mut String, name: &RepoName, event: &Event, detail: bool) {
    let (class, outcome) = match event.outcome {
        Outcome::Landed => ("passed", "Landed"),
        Outcome::Removed => ("failed", "Removed"),
        Outcome::Cancelled => ("", "Cancelled"),
    };
    let spent = event
        .queued_at
        .map(|at| {
            format!(
                " · {} in queue",
                duration(event.finished_at.saturating_sub(at))
            )
        })
        .unwrap_or_default();
    write!(out, "<li><strong>{}</strong><br><small>{} · {} · <span class=\"{class}\">{outcome}</span> {}{spent}</small>",
        pr_title(event.number, event.pr.as_ref()), pr_number(name, event.number), pr_author(event.pr.as_ref()), time(event.finished_at)).unwrap();
    if detail || event.outcome != Outcome::Landed {
        write!(out, "<div>{}</div>", escape(&event.reason)).unwrap();
        if let Some(link) = event
            .target_url
            .as_ref()
            .and_then(|url| external_link(url, "View failed build"))
        {
            write!(out, "<div>{link}</div>").unwrap();
        }
    }
    if detail {
        if let Some(at) = event.queued_at {
            write!(out, "<div><small>Queued {}</small></div>", time(at)).unwrap();
        }
        if let Some(at) = event.built_at {
            write!(out, "<div><small>Build started {}</small></div>", time(at)).unwrap();
        }
    }
    out.push_str("</li>");
}

fn is_running(status: &str) -> bool {
    matches!(status, "pending" | "running")
}

fn pr_title(number: u64, pr: Option<&PrInfo>) -> String {
    pr.filter(|pr| !pr.title.is_empty()).map_or_else(
        || format!("PR #{number}"),
        |pr| {
            let title = escape(&pr.title);
            external_link(&pr.html_url, &title).unwrap_or(title)
        },
    )
}

fn pr_number(name: &RepoName, number: u64) -> String {
    format!("<a href=\"/{name}/pulls/{number}\">#{number}</a>")
}

fn pr_author(pr: Option<&PrInfo>) -> String {
    pr.map_or_else(|| "unknown author".into(), |pr| escape(&pr.author))
}

fn timestamp(value: &Option<String>) -> Option<u64> {
    DateTime::parse_from_rfc3339(value.as_deref()?)
        .ok()?
        .timestamp()
        .try_into()
        .ok()
}

fn time(unix: u64) -> String {
    DateTime::from_timestamp(unix.try_into().unwrap_or(i64::MAX), 0).map_or_else(
        || "at an unknown time".into(),
        |t| t.format("%Y-%m-%d %H:%M UTC").to_string(),
    )
}

fn duration(secs: u64) -> String {
    match secs {
        0..60 => format!("{secs} sec"),
        60..3600 => format!("{} min", secs / 60),
        3600..86400 => format!("{} h", secs / 3600),
        _ => format!("{} d", secs / 86400),
    }
}

fn external_link(raw: &str, escaped_label: &str) -> Option<String> {
    let url = Url::parse(raw).ok()?;
    (matches!(url.scheme(), "http" | "https")
        && url.host().is_some()
        && url.username().is_empty()
        && url.password().is_none())
    .then(|| format!("<a href=\"{}\">{escaped_label}</a>", escape(url.as_str())))
}

fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        escaped.push_str(match c {
            '&' => "&amp;",
            '<' => "&lt;",
            '>' => "&gt;",
            '"' => "&quot;",
            '\'' => "&#39;",
            _ => {
                escaped.push(c);
                continue;
            }
        });
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn landing_estimates_wait_for_both_the_build_and_the_entry_ahead() {
        assert_eq!(
            landing_times([150, 120, 190, 110].into_iter(), 100),
            [160, 170, 200, 210]
        );
        assert_eq!(landing_times([90, 80].into_iter(), 100), [110, 120]);
    }

    #[test]
    fn median_of_recent_builds() {
        assert_eq!(median(&[]), None);
        assert_eq!(median(&[80]), Some(80));
        assert_eq!(median(&[30, 90, 2000]), Some(90));
        assert_eq!(median(&[30, 90, 150, 2000]), Some(120));
    }

    #[test]
    fn escapes_html_text_and_attributes_and_rejects_non_http_links() {
        assert_eq!(escape("<b>&\"'</b>"), "&lt;b&gt;&amp;&quot;&#39;&lt;/b&gt;");
        assert!(external_link("javascript:alert(1)", "example").is_none());
        assert!(external_link("//example.test", "example").is_none());
        assert_eq!(
            external_link("https://example.test/?x=1&y=2", "&lt;x&gt;").unwrap(),
            "<a href=\"https://example.test/?x=1&amp;y=2\">&lt;x&gt;</a>"
        );
    }
}
