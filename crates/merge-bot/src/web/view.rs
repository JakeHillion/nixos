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

// Outward-arrow glyph marking links that leave the bot. Inline SVG keeps it
// under the CSP without any request.
const ARROW: &str = "<svg viewBox=\"0 0 12 12\" width=\"10\" height=\"10\" aria-hidden=\"true\"><path d=\"M2.5 9.5 9.5 2.5M3.75 2.5h5.75v5.75\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.5\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/></svg>";

const STYLE: &str = r#"
@font-face{font-family:Roboto;font-style:normal;font-weight:400;font-display:swap;src:url(/fonts/roboto-400.woff2) format("woff2")}
@font-face{font-family:Roboto;font-style:normal;font-weight:500;font-display:swap;src:url(/fonts/roboto-500.woff2) format("woff2")}
@font-face{font-family:Roboto;font-style:normal;font-weight:700;font-display:swap;src:url(/fonts/roboto-700.woff2) format("woff2")}
@font-face{font-family:"Roboto Mono";font-style:normal;font-weight:100 700;font-display:swap;src:url(/fonts/roboto-mono.woff2) format("woff2")}
:root{color-scheme:light dark;
--bg:#f6f6f3;--card:#fff;--hairline:#e6e4dd;--border:#c9c6bd;--chip:#f8f7f4;
--text:#211f1c;--muted:#63615c;--accent:#1a5fd0;--accent-strong:#1248a8;--on-accent:#fff;
--passed:#157347;--running:#1a5fd0;--failed:#9a4700;--panel:#fdf1e7;--panel-border:#eed7c1}
@media (prefers-color-scheme:dark){:root{
--bg:#17181a;--card:#222427;--hairline:#34363a;--border:#4b4d52;--chip:#1b1d20;
--text:#e7e5e0;--muted:#a19d96;--accent:#7fb1ff;--accent-strong:#a5c7ff;--on-accent:#0d1520;
--passed:#6cd69b;--running:#7fb1ff;--failed:#f5a56b;--panel:#2e241c;--panel-border:#54402c}}
*,*::before,*::after{box-sizing:border-box}
body{margin:0;background:var(--bg);color:var(--text);font:400 16px/1.5 Roboto}
a{color:var(--accent)}
header.site,main{max-width:62rem;margin:0 auto;padding-left:1rem;padding-right:1rem}
header.site{display:flex;flex-wrap:wrap;justify-content:space-between;align-items:center;gap:.5rem 1rem;padding-top:1.25rem;padding-bottom:1.25rem;border-bottom:1px solid var(--hairline)}
h1{margin:0;font-size:1.125rem;font-weight:700}
.brand{color:var(--text);text-decoration:none}
.brand:hover{color:var(--accent)}
header form{display:flex;align-items:center;gap:.75rem;margin:0}
.user{color:var(--muted)}
main{padding-bottom:3rem}
section{background:var(--card);border:1px solid var(--hairline);border-radius:.75rem;padding:1.5rem;margin:1.25rem 0}
h2{margin:0 0 .3rem;font-size:1.125rem;font-weight:700;line-height:1.4}
h2 a{text-decoration:none}
h2 a:hover{text-decoration:underline}
h3{margin:1.25rem 0 .5rem;font-size:1rem;font-weight:700}
p{margin:.5rem 0}
.meta{color:var(--muted);font-size:.875rem}
.mono,.pr{font-family:"Roboto Mono"}
.title{font-weight:500;overflow-wrap:anywhere}
.title a{text-decoration:none}
.title a:hover{text-decoration:underline}
.pr{font-size:.75rem;border:1px solid var(--hairline);border-radius:1rem;background:var(--chip);padding:.1rem .5rem;color:var(--muted);text-decoration:none;white-space:nowrap}
.pr:hover{color:var(--accent);border-color:var(--accent)}
.dot{flex:none;width:.5rem;height:.5rem;border-radius:50%;background:var(--dot,currentColor)}
.status{display:inline-flex;align-items:center;gap:.4rem;font-weight:500}
.status.passed{color:var(--passed)}
.status.running{color:var(--running)}
.status.failed{color:var(--failed)}
.status.waiting{color:var(--muted)}
ul.queue,ul.events,ul.checks{list-style:none;margin:0;padding:0}
ul.queue{margin-top:.75rem}
.queue>li{display:flex;flex-wrap:wrap;column-gap:1rem;row-gap:.35rem;padding:1rem 0;border-top:1px solid var(--hairline)}
.pos{flex:none;width:2rem;height:2rem;display:flex;align-items:center;justify-content:center;border:1px solid var(--hairline);border-radius:50%;background:var(--chip);color:var(--muted);font-size:.875rem;font-weight:500}
.entry{flex:1 1 14rem;min-width:0}
.entry .meta,.entry-side .meta{margin-top:.15rem}
.entry-side{flex:none;margin-left:auto;text-align:right}
ul.checks{display:flex;flex-wrap:wrap;gap:.4rem .5rem;flex:1 1 100%;margin-left:3rem;margin-top:.35rem}
.chip{display:inline-flex;align-items:center;gap:.45rem;border:1px solid var(--border);border-radius:1rem;background:var(--chip);padding:.3rem .75rem;font-size:.8125rem;color:var(--text);text-decoration:none}
.chip .name{font-weight:500;overflow-wrap:anywhere}
.chip .state{color:var(--muted)}
.chip svg{flex:none;color:var(--muted)}
.chip.passed{--dot:var(--passed)}
.chip.running{--dot:var(--running)}
.chip.failed{--dot:var(--failed)}
.chip.waiting{--dot:var(--muted)}
a.chip:hover{border-color:var(--accent);color:var(--accent)}
ul.events{margin-top:.5rem}
.events>li{padding:.75rem 0}
.events>li+li{border-top:1px solid var(--hairline)}
.reason{color:var(--muted);font-size:.9375rem;margin:.35rem 0;overflow-wrap:anywhere}
.action{margin:.5rem 0}
.removed{background:var(--panel);border:1px solid var(--panel-border);border-radius:.5rem;padding:.75rem 1rem 1rem;margin-top:1.25rem}
.removed h3{margin:0 0 .25rem}
.removed .events>li{padding:.4rem 0}
.removed .events>li+li{border-top:1px solid var(--panel-border)}
details{margin-top:1.25rem}
summary{cursor:pointer;font-weight:500}
summary:hover{color:var(--accent)}
button{font:inherit}
.btn{display:inline-flex;align-items:center;justify-content:center;gap:.5rem;min-height:2.75rem;padding:.4rem 1.25rem;border:1px solid transparent;border-radius:.5rem;font-weight:500;font-size:.9375rem;cursor:pointer;text-decoration:none}
.btn-primary{background:var(--accent);border-color:var(--accent);color:var(--on-accent)}
.btn-primary:hover{background:var(--accent-strong);border-color:var(--accent-strong)}
.btn-outline{background:transparent;border-color:var(--border);color:var(--text)}
.btn-outline:hover{border-color:var(--accent);color:var(--accent)}
.signin{max-width:24rem;margin:3rem auto 0}
.signin form{margin:1rem 0 0}
:is(a,button,summary):focus-visible{outline:2px solid var(--accent);outline-offset:2px}
@media (max-width:40rem){
section{padding:1.25rem 1rem}
.entry-side{flex:1 1 100%;text-align:left;margin-left:3rem}
ul.checks{margin-left:3rem}
}
"#;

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
        "<section class=\"signin\"><p>Sign in to see the merge queues you have access to.</p><form action=\"/login\" method=\"get\"><button class=\"btn btn-primary\">Sign in with Gitea</button></form></section>",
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
    let mut content = format!(
        "<section><h2><a href=\"/{name}\">{name}</a> · <span class=\"meta\">#{number}</span></h2>"
    );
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
        content.push_str("<ul class=\"events\">");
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
        "<form action=\"/logout\" method=\"post\"><span class=\"user\">{}</span><button class=\"btn btn-outline\">Sign out</button></form>",
        escape(login)
    ));
    Html(format!(
        r#"<!doctype html><html lang="en"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">{refresh}
<title>Merge queue</title><style>{STYLE}</style></head><body>
<header class="site"><h1><a class="brand" href="/">Merge queue</a></h1>{session}</header>
<main>{content}</main></body></html>"#
    ))
    .into_response()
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
        write!(out, "<section><h2>{heading}</h2><p class=\"meta\">Queue empty · <a href=\"/{name}\">history</a></p>").unwrap();
    } else {
        write!(out, "<section><h2><a href=\"/{name}\">{heading}</a></h2>").unwrap();
        if entries.is_empty() {
            out.push_str("<p class=\"meta\">Queue empty</p>");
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
                "<p class=\"meta\">{} queued · next lands in about {} · {recent}</p><ul class=\"queue\">",
                entries.len(),
                duration(estimates[0] - now)
            )
            .unwrap();
            for (index, estimate) in estimates.into_iter().enumerate() {
                queue_row(out, name, repo, index, estimate, now);
            }
            out.push_str("</ul><small class=\"meta\">Estimates assume all checks pass.</small>");
        }
    }
    if !removed.is_empty() {
        out.push_str("<div class=\"removed\"><h3>Removed <span class=\"meta\">(last 24 hours)</span></h3><ul class=\"events\">");
        for event in removed {
            event_row(out, name, event, false);
        }
        out.push_str("</ul></div>");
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
            out.push_str("<ul class=\"events\">");
            for event in landed {
                event_row(out, name, event, false);
            }
            out.push_str("</ul>");
        } else {
            out.push_str("<p class=\"meta\">No recent landings.</p>");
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
        _ => ("waiting", "Waiting for checks to start".into()),
    };
    let queued = entry.queued_at.map_or_else(
        || "queue time unknown".into(),
        |at| format!("queued {} ago", duration(now.saturating_sub(at))),
    );
    write!(out, "<li><span class=\"pos\">{}</span><div class=\"entry\"><div class=\"title\">{}</div><div class=\"meta\">{} · {} · {queued}</div></div><div class=\"entry-side\"><span class=\"status {class}\"><span class=\"dot\" aria-hidden=\"true\"></span>{state}</span><div class=\"meta\">Est. lands in {}</div></div>",
        index + 1, pr_title(entry.number, entry.pr.as_ref()), pr_number(name, entry.number), pr_author(entry.pr.as_ref()),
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
                other => ("waiting", other, None),
            };
            let elapsed = result
                .started_at
                .or(entry.built.as_ref().and_then(|b| b.at))
                .zip(finish)
                .map(|(start, finish)| duration(finish.saturating_sub(start)));
            let state = match elapsed {
                Some(elapsed) => format!("{} · {elapsed}", escape(state)),
                None => escape(state),
            };
            let chip = format!(
                "<span class=\"dot\" aria-hidden=\"true\"></span><span class=\"name\">{}</span><span class=\"state\">{state}</span>",
                escape(&status.context),
            );
            let chip = external_link(
                &status.target_url,
                &format!("{chip}{ARROW}"),
                &format!("chip {class}"),
            )
            .unwrap_or_else(|| format!("<span class=\"chip {class}\">{chip}</span>"));
            write!(out, "<li>{chip}</li>").unwrap();
        }
        for missing in &checks.missing {
            write!(
                out,
                "<li><span class=\"chip waiting\"><span class=\"dot\" aria-hidden=\"true\"></span><span class=\"name\">{}</span><span class=\"state\">Not reported</span></span></li>",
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
        Outcome::Cancelled => ("waiting", "Cancelled"),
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
    write!(out, "<li><div class=\"title\">{}</div><div class=\"meta\">{} · {} · <span class=\"status {class}\"><span class=\"dot\" aria-hidden=\"true\"></span>{outcome}</span> · {}{spent}</div>",
        pr_title(event.number, event.pr.as_ref()), pr_number(name, event.number), pr_author(event.pr.as_ref()), time(event.finished_at)).unwrap();
    if detail || event.outcome != Outcome::Landed {
        write!(out, "<div class=\"reason\">{}</div>", escape(&event.reason)).unwrap();
        if let Some(link) = event
            .target_url
            .as_ref()
            .and_then(|url| external_link(url, "View failed build", "btn btn-outline"))
        {
            write!(out, "<div class=\"action\">{link}</div>").unwrap();
        }
    }
    if detail {
        if let Some(at) = event.queued_at {
            write!(out, "<div class=\"meta\">Queued {}</div>", time(at)).unwrap();
        }
        if let Some(at) = event.built_at {
            write!(out, "<div class=\"meta\">Build started {}</div>", time(at)).unwrap();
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
            external_link(&pr.html_url, &title, "").unwrap_or(title)
        },
    )
}

fn pr_number(name: &RepoName, number: u64) -> String {
    format!("<a class=\"pr\" href=\"/{name}/pulls/{number}\">#{number}</a>")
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
        |t| {
            format!(
                "<span class=\"mono\">{}</span>",
                t.format("%Y-%m-%d %H:%M UTC")
            )
        },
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

fn external_link(raw: &str, escaped_label: &str, class: &str) -> Option<String> {
    let url = Url::parse(raw).ok()?;
    (matches!(url.scheme(), "http" | "https")
        && url.host().is_some()
        && url.username().is_empty()
        && url.password().is_none())
    .then(|| {
        let class = if class.is_empty() {
            String::new()
        } else {
            format!(" class=\"{class}\"")
        };
        format!(
            "<a href=\"{}\"{class}>{escaped_label}</a>",
            escape(url.as_str())
        )
    })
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
        assert!(external_link("javascript:alert(1)", "example", "").is_none());
        assert!(external_link("//example.test", "example", "").is_none());
        assert_eq!(
            external_link("https://example.test/?x=1&y=2", "&lt;x&gt;", "").unwrap(),
            "<a href=\"https://example.test/?x=1&amp;y=2\">&lt;x&gt;</a>"
        );
        assert_eq!(
            external_link("https://example.test", "Build", "btn btn-outline").unwrap(),
            "<a href=\"https://example.test/\" class=\"btn btn-outline\">Build</a>"
        );
    }
}
