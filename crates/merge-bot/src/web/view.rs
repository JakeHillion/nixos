use crate::{
    gitea::{RepoName, append},
    queue::{self, Built, CheckReport, CheckState, CheckStatus, Entry, Journey, PrInfo},
    state::{Event, Outcome},
};
use axum::response::{Html, IntoResponse, Response};
use chrono::{DateTime, Utc};
use reqwest::Url;
use std::{cmp::Reverse, fmt::Write, sync::Arc};

const DEFAULT_BUILD: u64 = 180;
const LAND_TIME: u64 = 10;
const RECENT_LANDINGS: usize = 10;
const DAY: u64 = 86400;

const ARROW: &str = r#"<svg viewBox="0 0 12 12" width="10" height="10" aria-hidden="true"><path d="M2.5 9.5 9.5 2.5M3.75 2.5h5.75v5.75" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/></svg>"#;
const CLOCK: &str = r#"<svg viewBox="0 0 14 14" width="14" height="14" aria-hidden="true"><circle cx="7" cy="7" r="5.25" fill="none" stroke="currentColor" stroke-width="1.25"/><path d="M7 4.25V7l1.75 1.25" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round"/></svg>"#;
const DOT: &str = r#"<span class="dot" aria-hidden="true"></span>"#;

const STYLE: &str = r#"
@font-face{font-family:Roboto;font-style:normal;font-weight:400;font-display:swap;src:url(/fonts/roboto-400.woff2) format("woff2")}
@font-face{font-family:Roboto;font-style:normal;font-weight:500;font-display:swap;src:url(/fonts/roboto-500.woff2) format("woff2")}
@font-face{font-family:Roboto;font-style:normal;font-weight:700;font-display:swap;src:url(/fonts/roboto-700.woff2) format("woff2")}
@font-face{font-family:"Roboto Mono";font-style:normal;font-weight:100 700;font-display:swap;src:url(/fonts/roboto-mono.woff2) format("woff2")}
:root{color-scheme:light dark;
--bg:#f6f6f3;--card:#fff;--hairline:#e6e4dd;--border:#c9c6bd;--chip:#f8f7f4;
--text:#211f1c;--muted:#63615c;--accent:#1a5fd0;--accent-strong:#1248a8;--on-accent:#fff;
--passed:#157347;--running:#1a5fd0;--failed:#9a4700}
@media (prefers-color-scheme:dark){:root{
--bg:#17181a;--card:#222427;--hairline:#34363a;--border:#4b4d52;--chip:#1b1d20;
--text:#e7e5e0;--muted:#a19d96;--accent:#7fb1ff;--accent-strong:#a5c7ff;--on-accent:#0d1520;
--passed:#6cd69b;--running:#7fb1ff;--failed:#f5a56b}}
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
.stacked{white-space:nowrap}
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
.entry-side form{margin:.5rem 0 0}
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
button{font:inherit}
.btn{display:inline-flex;align-items:center;justify-content:center;gap:.5rem;min-height:2.75rem;padding:.4rem 1.25rem;border:1px solid transparent;border-radius:.5rem;font-weight:500;font-size:.9375rem;cursor:pointer;text-decoration:none}
.btn-primary{background:var(--accent);border-color:var(--accent);color:var(--on-accent)}
.btn-primary:hover{background:var(--accent-strong);border-color:var(--accent-strong)}
.btn-outline{background:transparent;border-color:var(--border);color:var(--text)}
.btn-outline:hover{border-color:var(--accent);color:var(--accent)}
.signin{max-width:24rem;margin:3rem auto 0}
.signin form{margin:1rem 0 0}
:is(a,button):focus-visible{outline:2px solid var(--accent);outline-offset:2px}
@media (max-width:40rem){
section{padding:1.25rem 1rem}
.entry-side{flex:1 1 100%;text-align:left;margin-left:3rem}
}
.pos.unranked{border:1px dashed var(--border);background:none}
a.sha{display:inline-flex;align-items:center;gap:.3rem}
a.sha svg{flex:none}
.reason code{font-family:"Roboto Mono";font-size:.875em}
.events>li.row{display:flex;flex-wrap:wrap;column-gap:1rem;row-gap:.35rem}
.row ul.checks{margin-left:0}
.row .reason{flex:1 1 100%;margin:0}
@media (max-width:40rem){
ul.checks li{flex:1 1 100%}
ul.checks{margin-left:0}
.chip{display:flex}
.chip .state{margin-left:auto;white-space:nowrap}
.row .entry-side{margin-left:0}
}
.prhead{display:flex;flex-wrap:wrap;column-gap:1rem;row-gap:.35rem;margin-top:1rem}
.prhead .title{font-size:1.0625rem}
@media (max-width:40rem){.prhead .entry-side{margin-left:0}}
.queue>li.divider{display:block;padding:1.25rem 0 .25rem;border-top:1px dashed var(--border)}
.divider strong{font-weight:500}
.divider+li{border-top:0}
.group{display:flex;flex-wrap:wrap;align-items:baseline;column-gap:.75rem;margin:2rem 0 0}
.group h3{margin:0}
.group+ul.events{margin-top:.75rem;border-top:1px solid var(--hairline)}
.more{margin:1rem 0 0}
.tally{display:flex;flex-wrap:wrap;gap:.25rem 1.25rem;margin:1rem 0 0;padding-top:1rem;border-top:1px solid var(--hairline);font-size:.875rem;color:var(--muted)}
.tally .status{font-weight:400;color:var(--muted)}
.tally .passed{--dot:var(--passed)}
.tally .failed{--dot:var(--failed)}
ol.journey{list-style:none;margin:1.25rem 0 0;padding:1.25rem 0 0;border-top:1px solid var(--hairline)}
.journey>li{position:relative;display:grid;grid-template-columns:3rem .75rem minmax(0,1fr);column-gap:1rem;padding-bottom:1.25rem}
.journey>li:last-child{padding-bottom:0}
.journey>li:not(:last-child)::before{content:"";position:absolute;left:calc(4rem + .375rem - 1px);top:1.3rem;bottom:.2rem;border-left:2px solid var(--hairline)}
.journey time{font-family:"Roboto Mono";font-size:.8125rem;color:var(--muted);text-align:right;line-height:1.5rem}
.journey .mark{width:.75rem;height:.75rem;margin-top:.375rem;border-radius:50%;background:var(--muted)}
.journey .passed .mark{background:var(--passed)}
.journey .failed .mark{background:var(--failed)}
.journey .running .mark{background:var(--card);border:2px solid var(--running);box-shadow:0 0 0 3px color-mix(in srgb,var(--running) 25%,transparent)}
.journey .future .mark{background:var(--card);border:1px dashed var(--border)}
.journey .what{font-weight:500}
.journey .future .what{font-weight:400;color:var(--muted)}
.journey ul.checks{margin:.5rem 0 0}
.journey .failed .what{color:var(--failed)}
@media (max-width:40rem){
.journey>li{grid-template-columns:.75rem minmax(0,1fr);column-gap:.75rem}
.journey>li:not(:last-child)::before{left:calc(.375rem - 1px)}
.journey time{grid-column:2;grid-row:1;text-align:left;font-size:.75rem;line-height:1.25rem}
.journey>li>span:first-child:not(.mark){display:none}
.journey .mark{grid-column:1;grid-row:1 / span 2;margin-top:.25rem}
.journey>li>div{grid-column:2}
.journey time~div{grid-row:2}
}
"#;

pub struct RepoView {
    pub gitea: Url,
    pub full_name: String,
    pub branch: String,
    pub entries: Vec<Entry>,
    pub waiting: Vec<Entry>,
    pub history: Vec<Event>,
}

impl RepoView {
    pub fn is_idle(&self) -> bool {
        self.entries.is_empty() && self.waiting.is_empty()
    }

    fn outcomes(&self) -> Vec<&Event> {
        let mut events: Vec<_> = self.history.iter().rev().collect();
        events.sort_by_key(|event| Reverse(event.finished_at));
        events
    }

    fn durations(&self) -> Vec<u64> {
        let mut durations: Vec<_> = self
            .outcomes()
            .into_iter()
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
                if build_checks(entry.built.as_ref()).is_some_and(|c| c.state == CheckState::Passed)
                {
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

fn build_checks(built: Option<&Built>) -> Option<&CheckReport> {
    let built = built?;
    built.checks.as_ref().filter(|c| c.sha == built.sha)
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
    let now = queue::now();
    for (name, repo) in repos {
        repo_box(&mut content, name, repo, true, now, None);
    }
    if content.is_empty() {
        content.push_str("<p>No merge queues available.</p>");
    }
    page(Some(login), true, &content)
}

pub(super) fn repo(login: &str, name: &RepoName, repo: &RepoView, csrf: Option<&str>) -> Response {
    let mut content = String::new();
    repo_box(&mut content, name, repo, false, queue::now(), csrf);
    page(Some(login), true, &content)
}

pub(super) fn history(login: &str, name: &RepoName, repo: &RepoView) -> Response {
    let mut content = format!(
        r#"<section><h2><a href="/{name}">{}</a> · History</h2>"#,
        escape(&repo.full_name)
    );
    events(&mut content, name, repo, &repo.outcomes(), queue::now());
    content.push_str("</section>");
    page(Some(login), false, &content)
}

pub(super) fn pull(
    login: &str,
    name: &RepoName,
    repo: &RepoView,
    number: u64,
    now: u64,
) -> Response {
    let mut content = String::new();
    let mut attempts = Vec::new();
    let mut active = false;
    let repo_title = escape(&repo.full_name);
    if let Some(index) = repo.entries.iter().position(|entry| entry.number == number) {
        let typical = median(&repo.durations()).unwrap_or(DEFAULT_BUILD);
        let estimate = repo.estimates(now, typical)[index] - now;
        attempts.push(Attempt::active(
            &repo.entries[index],
            Stage::Queued { index, estimate },
        ));
        active = true;
    } else if let Some(entry) = repo.waiting.iter().find(|entry| entry.number == number) {
        attempts.push(Attempt::active(entry, Stage::Waiting(entry)));
        active = true;
    }
    attempts.extend(
        repo.outcomes()
            .into_iter()
            .filter(|event| event.number == number)
            .map(Attempt::finished),
    );
    if attempts.is_empty() {
        content = format!(
            r#"<section><h2><a href="/{name}">{repo_title}</a> · <span class="meta">#{number}</span></h2><p>Not in the queue.</p></section>"#
        );
    }
    for (index, attempt) in attempts.iter().enumerate() {
        let count = attempts.len();
        let heading = if count > 1 {
            format!(" · Attempt {}", count - index)
        } else {
            String::new()
        };
        write!(content, r#"<section><h2><a href="/{name}">{repo_title}</a> · <span class="meta">#{number}{heading}</span></h2>"#).unwrap();
        attempt.render(&mut content, name, repo, number, now);
        content.push_str("</section>");
    }
    page(Some(login), active, &content)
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

fn repo_box(
    out: &mut String,
    name: &RepoName,
    repo: &RepoView,
    compact: bool,
    now: u64,
    csrf: Option<&str>,
) {
    let heading = format!("{} into {}", escape(&repo.full_name), escape(&repo.branch));
    let mut meta = if repo.entries.is_empty() {
        "Queue empty".into()
    } else {
        format!("{} queued", repo.entries.len())
    };
    if !repo.waiting.is_empty() {
        write!(meta, " · {} waiting for PR checks", repo.waiting.len()).unwrap();
    }
    let durations = repo.durations();
    let estimates = repo.estimates(now, median(&durations).unwrap_or(DEFAULT_BUILD));
    if let Some(next) = estimates.first() {
        let recent = match durations.first().zip(durations.last()) {
            Some((&lo, &hi)) => format!("recent PRs took {}", duration_range(lo, hi)),
            None => format!(
                "no recent timings; assuming {}/build",
                duration(DEFAULT_BUILD)
            ),
        };
        write!(
            meta,
            " · next lands in about {} · {recent}",
            duration(next - now)
        )
        .unwrap();
    }
    write!(
        out,
        r#"<section><h2><a href="/{name}">{heading}</a></h2><p class="meta">{meta}</p>"#
    )
    .unwrap();
    if !repo.is_idle() {
        out.push_str(r#"<ul class="queue">"#);
        for (index, estimate) in estimates.into_iter().enumerate() {
            queue_row(out, name, repo, index, estimate, now, csrf);
        }
        if !repo.waiting.is_empty() && (!compact || !repo.entries.is_empty()) {
            out.push_str(r#"<li class="divider"><strong>Waiting for PR checks</strong> <span class="meta">· joins the back of the queue once its checks pass</span></li>"#);
        }
        for entry in &repo.waiting {
            waiting_row(out, name, repo, entry, now);
        }
        out.push_str("</ul>");
    }
    if !repo.entries.is_empty() {
        out.push_str(r#"<small class="meta">Estimates assume all checks pass.</small>"#);
    }
    let recent: Vec<_> = repo
        .outcomes()
        .into_iter()
        .filter(|e| now.saturating_sub(e.finished_at) < DAY)
        .collect();
    if compact {
        tally(out, &recent);
    } else {
        out.push_str(r#"<div class="group"><h3>Recent</h3><span class="meta">Landed and removed in the last 24 hours</span></div>"#);
        events(out, name, repo, &recent, now);
        write!(out, r#"<p class="more"><a class="btn btn-outline" href="/{name}/history">Full history</a></p>"#).unwrap();
    }
    out.push_str("</section>");
}

fn tally(out: &mut String, recent: &[&Event]) {
    if recent.is_empty() {
        return;
    }
    out.push_str(r#"<div class="tally"><span>Last 24 hours</span>"#);
    for outcome in [
        Outcome::Landed,
        Outcome::TurnedAway,
        Outcome::Removed,
        Outcome::Cancelled,
    ] {
        let count = recent.iter().filter(|e| e.outcome == outcome).count();
        if count != 0 {
            let (class, label) = outcome_label(outcome);
            out.push_str(&status(
                class,
                &format!("{count} {}", label.to_ascii_lowercase()),
            ));
        }
    }
    out.push_str("</div>");
}

fn queue_row(
    out: &mut String,
    name: &RepoName,
    repo: &RepoView,
    index: usize,
    estimate: u64,
    now: u64,
    csrf: Option<&str>,
) {
    let entry = &repo.entries[index];
    let checks = build_checks(entry.built.as_ref());
    let (class, label) = queue_status(repo, index);
    let built_at = entry.built.as_ref().and_then(|b| b.at);
    write!(out, r#"<li><span class="pos">{}</span>{}<div class="entry-side">{}<div class="meta">Est. lands in {}</div>"#,
        index + 1, active_title(name, entry, entry.journey.queued_at, now), status(class, &label), duration(estimate - now)).unwrap();
    // Moving a PR whose stack already fills the front would change nothing.
    if queue::ancestors(&repo.entries, index).len() != index
        && let Some(csrf) = csrf
    {
        write!(out, r#"<form action="/{name}/jump/{}" method="post"><input type="hidden" name="csrf" value="{}"><button type="submit" class="btn btn-outline">Move to front</button></form>"#,
            entry.number, escape(csrf)).unwrap();
    }
    write!(out, "</div>{}</li>", chips(checks, built_at, now)).unwrap();
}

fn queue_status(repo: &RepoView, index: usize) -> (&'static str, String) {
    let report = build_checks(repo.entries[index].built.as_ref());
    match report {
        Some(report) if report.state == CheckState::Passed => (
            "passed",
            match index.checked_sub(1) {
                Some(ahead) => format!("Ready, waiting for #{}", repo.entries[ahead].number),
                None => "Ready to land".into(),
            },
        ),
        Some(report) if !report.statuses.is_empty() => ("running", "Building".into()),
        _ => ("waiting", "Waiting for checks to start".into()),
    }
}

fn waiting_row(out: &mut String, name: &RepoName, repo: &RepoView, entry: &Entry, now: u64) {
    let report = entry
        .journey
        .head_checks
        .as_ref()
        .filter(|c| !c.statuses.is_empty());
    let (class, label) = if let Some(parent) = waiting_for(repo, entry) {
        ("waiting", format!("Waiting for #{parent}"))
    } else if report.is_some() {
        ("running", "Checks running".into())
    } else {
        ("waiting", "Checks not started".into())
    };
    write!(out, r#"<li><span class="pos unranked" title="Not in the queue yet">{CLOCK}</span>{}<div class="entry-side">{}</div>{}</li>"#,
        active_title(name, entry, entry.journey.requested_at, now), status(class, &label), chips(report, None, now)).unwrap();
}

/// The PR a waiting entry is stacked on, while that PR has yet to join the queue.
fn waiting_for(repo: &RepoView, entry: &Entry) -> Option<u64> {
    let parent = entry.parent.as_ref()?.number;
    let ready = repo.entries.iter().any(|e| e.number == parent)
        || repo
            .history
            .iter()
            .any(|e| e.number == parent && e.outcome == Outcome::Landed);
    (!ready).then_some(parent)
}

fn stacked_on(name: &RepoName, entry: &Entry) -> String {
    entry.parent.as_ref().map_or_else(String::new, |parent| {
        format!(
            r#" · <span class="stacked">stacked on {}</span>"#,
            pr_number(name, parent.number)
        )
    })
}

fn active_title(name: &RepoName, entry: &Entry, at: Option<u64>, now: u64) -> String {
    let queued = at.map_or_else(
        || "queue time unknown".into(),
        |at| format!("queued {}", ago(at, now)),
    );
    let pr = entry.pr.as_ref();
    format!(
        r#"<div class="entry"><div class="title">{}</div><div class="meta">{} · {} · {queued}{}</div></div>"#,
        pr_title(entry.number, pr),
        pr_number(name, entry.number),
        pr_author(pr),
        stacked_on(name, entry)
    )
}

fn chips(report: Option<&CheckReport>, built_at: Option<u64>, now: u64) -> String {
    let Some(report) = report.filter(|c| !c.statuses.is_empty() || !c.missing.is_empty()) else {
        return String::new();
    };
    let mut out = String::from(r#"<ul class="checks">"#);
    for result in &report.statuses {
        write!(out, "<li>{}</li>", check_chip(result, built_at, now)).unwrap();
    }
    for missing in &report.missing {
        write!(
            out,
            "<li>{}</li>",
            chip("waiting", missing, "Not reported", "")
        )
        .unwrap();
    }
    out.push_str("</ul>");
    out
}

fn check_chip(result: &CheckStatus, built_at: Option<u64>, now: u64) -> String {
    let status = &result.status;
    let finished =
        || queue::timestamp(&status.updated_at).or_else(|| queue::timestamp(&status.created_at));
    let (class, label, finish) = match status.status.as_str() {
        "success" => ("passed", "Passed", finished()),
        "failure" | "error" => ("failed", "Failed", finished()),
        other if queue::is_running(other) => ("running", "Running", Some(now)),
        other => ("waiting", other, None),
    };
    let elapsed = result
        .started_at
        .or(built_at)
        .zip(finish)
        .filter(|&(start, finish)| start <= finish)
        .map_or_else(
            || label.to_owned(),
            |(start, finish)| format!("{label} · {}", duration(finish - start)),
        );
    chip(class, &status.context, &elapsed, &status.target_url)
}

fn chip(class: &str, name: &str, label: &str, url: &str) -> String {
    let content = format!(
        r#"{DOT}<span class="name">{}</span><span class="state">{}</span>"#,
        escape(name),
        escape(label)
    );
    external_link(url, &format!("{content}{ARROW}"), &format!("chip {class}"))
        .unwrap_or_else(|| format!(r#"<span class="chip {class}">{content}</span>"#))
}

fn status(class: &str, label: &str) -> String {
    format!(r#"<span class="status {class}">{DOT}{label}</span>"#)
}

fn outcome_label(outcome: Outcome) -> (&'static str, &'static str) {
    match outcome {
        Outcome::Landed => ("passed", "Landed"),
        Outcome::TurnedAway => ("failed", "Turned away"),
        Outcome::Removed => ("failed", "Removed"),
        Outcome::Cancelled => ("waiting", "Cancelled"),
    }
}

fn events(out: &mut String, name: &RepoName, repo: &RepoView, events: &[&Event], now: u64) {
    if events.is_empty() {
        out.push_str(r#"<p class="meta">No outcomes to show.</p>"#);
        return;
    }
    out.push_str(r#"<ul class="events">"#);
    for event in events {
        event_row(out, name, repo, event, now);
    }
    out.push_str("</ul>");
}

fn event_row(out: &mut String, name: &RepoName, repo: &RepoView, event: &Event, now: u64) {
    let (class, label) = outcome_label(event.outcome);
    let pr = event.pr.as_ref();
    let mut meta = format!("{} · {}", pr_number(name, event.number), pr_author(pr));
    let mut side = ago(event.finished_at, now);
    match event.outcome {
        Outcome::Landed => {
            if let Some(sha) = landed_sha(event) {
                write!(meta, " · {}", sha_link(repo, name, sha)).unwrap();
            }
        }
        Outcome::TurnedAway => side.push_str(" · never queued"),
        Outcome::Cancelled => write!(
            side,
            " · {}",
            escape(
                event
                    .reason
                    .strip_prefix("Cancelled ")
                    .unwrap_or(&event.reason)
            )
        )
        .unwrap(),
        Outcome::Removed => {
            if let Some(at) = event.journey.queued_at {
                write!(
                    side,
                    " · after {} in queue",
                    duration(event.finished_at.saturating_sub(at))
                )
                .unwrap();
            }
        }
    }
    write!(out, r#"<li class="row"><div class="entry"><div class="title">{}</div><div class="meta">{meta}</div></div><div class="entry-side">{}<div class="meta">{side}</div></div>"#,
        pr_title(event.number, pr), status(class, label)).unwrap();
    if matches!(event.outcome, Outcome::Removed | Outcome::TurnedAway) {
        if let Some(failed) = failed_chip(event) {
            write!(out, r#"<ul class="checks"><li>{failed}</li></ul>"#).unwrap();
        } else {
            write!(
                out,
                r#"<div class="reason">{}</div>"#,
                reason(&event.reason)
            )
            .unwrap();
        }
    }
    out.push_str("</li>");
}

fn failed_chip(event: &Event) -> Option<String> {
    let report = match event.outcome {
        Outcome::TurnedAway => event.journey.head_checks.as_ref(),
        _ => build_checks(event.built.as_ref()),
    };
    if let Some(result) = report.into_iter().flat_map(|c| &c.statuses).find(|c| {
        matches!(c.status.status.as_str(), "failure" | "error")
            && queue::failure(&c.status).reason == event.reason
    }) {
        return Some(check_chip(result, event.built_at, event.finished_at));
    }
    // Old events kept the failure text and link, but not the check report.
    let (context, result) = event
        .reason
        .strip_prefix("required check `")?
        .rsplit_once("` ")?;
    matches!(result, "failure" | "error").then(|| {
        chip(
            "failed",
            context,
            "Failed",
            event.target_url.as_deref().unwrap_or_default(),
        )
    })
}

fn landed_sha(event: &Event) -> Option<&str> {
    event
        .landing
        .as_ref()
        .map(|landing| landing.sha.as_str())
        .or_else(|| {
            event.reason.strip_prefix("Landed in ").filter(|sha| {
                matches!(sha.len(), 40 | 64) && sha.bytes().all(|c| c.is_ascii_hexdigit())
            })
        })
}

fn reason(text: &str) -> String {
    let mut parts = text.split('`');
    let mut out = escape(parts.next().unwrap_or_default());
    while let Some(code) = parts.next() {
        if let Some(rest) = parts.next() {
            write!(out, "<code>{}</code>{}", escape(code), escape(rest)).unwrap();
        } else {
            write!(out, "`{}", escape(code)).unwrap();
        }
    }
    out
}

#[derive(Clone, Copy)]
enum Stage<'a> {
    Waiting(&'a Entry),
    Queued { index: usize, estimate: u64 },
    Finished(&'a Event),
}

struct Attempt<'a> {
    stage: Stage<'a>,
    pr: Option<&'a PrInfo>,
    user: Option<&'a str>,
    journey: &'a Journey,
    built: Option<&'a Built>,
}

impl<'a> Attempt<'a> {
    fn active(entry: &'a Entry, stage: Stage<'a>) -> Self {
        Self {
            stage,
            pr: entry.pr.as_ref(),
            user: Some(&entry.username),
            journey: &entry.journey,
            built: entry.built.as_ref(),
        }
    }

    fn finished(event: &'a Event) -> Self {
        Self {
            stage: Stage::Finished(event),
            pr: event.pr.as_ref(),
            user: event.username.as_deref(),
            journey: &event.journey,
            built: event.built.as_ref(),
        }
    }

    fn render(&self, out: &mut String, name: &RepoName, repo: &RepoView, number: u64, now: u64) {
        let requested = self.journey.requested_at;
        let since = requested
            .or(self.journey.queued_at)
            .map_or_else(String::new, |at| format!(" · queued {}", ago(at, now)));
        let stacked = match self.stage {
            Stage::Waiting(entry) => stacked_on(name, entry),
            Stage::Queued { index, .. } => stacked_on(name, &repo.entries[index]),
            Stage::Finished(_) => String::new(),
        };
        let (class, label, meta) = match self.stage {
            Stage::Waiting(entry) => (
                "running",
                waiting_for(repo, entry).map_or_else(
                    || "Waiting for PR checks".into(),
                    |parent| format!("Waiting for #{parent}"),
                ),
                "Not in the queue yet".into(),
            ),
            Stage::Queued { index, estimate } => {
                let (class, label) = queue_status(repo, index);
                (
                    class,
                    label,
                    format!(
                        "Position {} of {} · est. lands in {}",
                        index + 1,
                        repo.entries.len(),
                        duration(estimate)
                    ),
                )
            }
            Stage::Finished(event) => {
                let (class, label) = outcome_label(event.outcome);
                (class, label.into(), absolute_time(event.finished_at))
            }
        };
        write!(out, r#"<div class="prhead"><div class="entry"><div class="title">{}</div><div class="meta">{}{since}{stacked}</div></div><div class="entry-side">{}<div class="meta">{meta}</div></div></div><ol class="journey">"#,
            pr_title(number, self.pr), pr_author(self.pr), status(class, &label)).unwrap();
        if let Some(user) = self.user {
            step(
                out,
                "passed",
                requested.or(self.journey.queued_at),
                &format!("Queued by {}", escape(user)),
                "",
                "",
            );
        } else if let Some(at) = self.journey.queued_at {
            step(out, "passed", Some(at), "Joined the queue", "", "");
        }
        if let Stage::Waiting(entry) = self.stage {
            let report = self
                .journey
                .head_checks
                .as_ref()
                .filter(|c| !c.statuses.is_empty());
            // Only a stacked PR waits on with passing checks, for its parent.
            let (class, at, label) = match report {
                Some(report) if report.state == CheckState::Passed => {
                    ("passed", Some(report.at), "PR checks passed")
                }
                _ => ("running", requested, "Waiting for PR checks"),
            };
            step(
                out,
                class,
                at,
                label,
                &format!(
                    "Checks on the PR head {}",
                    sha_link(repo, name, &entry.head)
                ),
                &chips(report, None, now),
            );
            if let Some(parent) = waiting_for(repo, entry) {
                step(
                    out,
                    "running",
                    None,
                    &format!("Waiting for {} to join the queue", pr_number(name, parent)),
                    "A stacked PR joins the queue behind the PR it is stacked on",
                    "",
                );
            }
            let queued = repo.entries.len();
            let count = if queued == 1 {
                "1 PR is queued now".into()
            } else {
                format!("{queued} PRs are queued now")
            };
            let behind = entry.parent.as_ref().map(|p| p.number).filter(|&parent| {
                waiting_for(repo, entry).is_some()
                    || repo.entries.iter().any(|e| e.number == parent)
            });
            let join = match behind {
                Some(parent) => format!(
                    "Join the back of the queue, behind {}",
                    pr_number(name, parent)
                ),
                None => "Join the back of the queue".into(),
            };
            step(out, "future", None, &join, &count, "");
        } else if let Some(report) = &self.journey.head_checks {
            let mut meta = format!(
                "Checks on the PR head {}",
                sha_link(repo, name, &report.sha)
            );
            let (class, at, label) = match report.state {
                CheckState::Passed => (
                    "passed",
                    Some(report.at),
                    match self.journey.position {
                        Some(pos) => {
                            format!("PR checks passed · joined the queue at position {pos}")
                        }
                        None => "PR checks passed".into(),
                    },
                ),
                CheckState::Failed => (
                    "failed",
                    Some(report.at),
                    "Turned away: PR checks failed".into(),
                ),
                CheckState::Pending => ("waiting", requested, "Waiting for PR checks".into()),
            };
            if report.state != CheckState::Pending {
                meta.push_str(&elapsed(requested, report.at));
            }
            if report.state == CheckState::Failed {
                meta.push_str(" · never entered the queue");
            }
            let end = match self.stage {
                Stage::Finished(event) => {
                    if report.state == CheckState::Failed && failed_chip(event).is_none() {
                        write!(meta, " · {}", reason(&event.reason)).unwrap();
                    }
                    event.finished_at
                }
                _ => now,
            };
            step(
                out,
                class,
                at,
                &label,
                &meta,
                &chips(Some(report), None, end),
            );
        }
        for moved in &self.journey.moves {
            step(
                out,
                "waiting",
                Some(moved.at),
                &format!("Moved to the front by {}", escape(&moved.user)),
                "",
                "",
            );
        }
        self.render_build(out, name, repo, number, now);
        if let Stage::Finished(event) = self.stage {
            let (class, label) = outcome_label(event.outcome);
            let (head_failed, build_failed) = (
                self.journey
                    .head_checks
                    .as_ref()
                    .is_some_and(|c| c.state == CheckState::Failed),
                build_checks(self.built).is_some_and(|c| c.state == CheckState::Failed),
            );
            match event.outcome {
                Outcome::Landed => {
                    let mut label = String::from("Landed");
                    if let Some(landing) = &event.landing {
                        write!(label, " on {}", escape(&landing.branch)).unwrap();
                    }
                    if let Some(sha) = landed_sha(event) {
                        write!(label, " as {}", sha_link(repo, name, sha)).unwrap();
                    }
                    step(out, class, Some(event.finished_at), &label, "", "");
                }
                Outcome::Cancelled => step(
                    out,
                    class,
                    Some(event.finished_at),
                    &escape(&event.reason),
                    "",
                    "",
                ),
                Outcome::TurnedAway if head_failed => {}
                Outcome::Removed if build_failed => {}
                _ => {
                    let chip = failed_chip(event).map_or_else(String::new, |chip| {
                        format!(r#"<ul class="checks"><li>{chip}</li></ul>"#)
                    });
                    let detail = if chip.is_empty() {
                        reason(&event.reason)
                    } else {
                        String::new()
                    };
                    step(out, class, Some(event.finished_at), label, &detail, &chip);
                }
            }
        } else {
            let estimate = match self.stage {
                Stage::Queued { estimate, .. } => format!("Estimated in {}", duration(estimate)),
                _ => String::new(),
            };
            step(
                out,
                "future",
                None,
                &format!("Land on {}", escape(&repo.branch)),
                &estimate,
                "",
            );
        }
        out.push_str("</ol>");
    }

    fn render_build(
        &self,
        out: &mut String,
        name: &RepoName,
        repo: &RepoView,
        number: u64,
        now: u64,
    ) {
        let Some(built) = self.built else {
            match self.stage {
                Stage::Finished(event) => {
                    if let Some(at) = event.built_at {
                        step(out, "waiting", Some(at), "Queue build started", "", "");
                    }
                }
                _ => step(
                    out,
                    "future",
                    None,
                    "Build on a merge-queue branch",
                    &format!(
                        "The same checks, on the PR rebased onto {} with the PRs ahead",
                        escape(&repo.branch)
                    ),
                    "",
                ),
            }
            return;
        };
        let mut meta = format!(
            r#"<span class="mono">merge-queue/{number}</span> {}"#,
            sha_link(repo, name, &built.sha)
        );
        let report = build_checks(Some(built));
        let (class, at, label) = match report.map(|c| (c.state, c.at)) {
            Some((CheckState::Passed, at)) => {
                meta.push_str(&elapsed(built.at, at));
                ("passed", Some(at), "Queue build passed")
            }
            Some((CheckState::Failed, at)) => {
                meta.push_str(&elapsed(built.at, at));
                if let Stage::Finished(event) = self.stage
                    && failed_chip(event).is_none()
                {
                    write!(meta, " · {}", reason(&event.reason)).unwrap();
                }
                ("failed", Some(at), "Removed: queue build failed")
            }
            _ => match self.stage {
                Stage::Queued { index, .. } => {
                    write!(
                        meta,
                        " · now position {} of {}",
                        index + 1,
                        repo.entries.len()
                    )
                    .unwrap();
                    ("running", built.at, "Building in the queue")
                }
                _ => ("waiting", built.at, "Queue build started"),
            },
        };
        let end = match self.stage {
            Stage::Finished(event) => event.finished_at,
            _ => now,
        };
        step(out, class, at, label, &meta, &chips(report, built.at, end));
    }
}

fn step(out: &mut String, class: &str, at: Option<u64>, label: &str, meta: &str, body: &str) {
    let time = at.and_then(datetime).map_or_else(
        || "<span></span>".into(),
        |t| {
            format!(
                r#"<time datetime="{}" title="{} UTC">{}</time>"#,
                t.to_rfc3339(),
                t.format("%Y-%m-%d %H:%M"),
                t.format("%H:%M")
            )
        },
    );
    let meta = if meta.is_empty() {
        String::new()
    } else {
        format!(r#"<div class="meta">{meta}</div>"#)
    };
    write!(out, r#"<li class="{class}">{time}<span class="mark"></span><div><div class="what">{label}</div>{meta}{body}</div></li>"#).unwrap();
}

fn elapsed(start: Option<u64>, finish: u64) -> String {
    start
        .and_then(|at| finish.checked_sub(at))
        .map_or_else(String::new, |secs| format!(" · {}", duration(secs)))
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
    format!(r#"<a class="pr" href="/{name}/pulls/{number}">#{number}</a>"#)
}

fn pr_author(pr: Option<&PrInfo>) -> String {
    pr.map_or_else(|| "unknown author".into(), |pr| escape(&pr.author))
}

fn sha_link(repo: &RepoView, name: &RepoName, sha: &str) -> String {
    let url = append(&repo.gitea, &[&name.owner, &name.name, "commit", sha]);
    let label = escape(&sha.chars().take(8).collect::<String>());
    external_link(url.as_str(), &format!("{label}{ARROW}"), "pr sha").unwrap_or(label)
}

fn datetime(unix: u64) -> Option<DateTime<Utc>> {
    DateTime::from_timestamp(unix.try_into().ok()?, 0)
}

fn absolute_time(unix: u64) -> String {
    datetime(unix).map_or_else(String::new, |t| {
        format!(
            r#"<span class="mono">{} UTC</span>"#,
            t.format("%Y-%m-%d %H:%M")
        )
    })
}

fn ago(at: u64, now: u64) -> String {
    format!("{} ago", duration(now.saturating_sub(at)))
}

fn duration(secs: u64) -> String {
    match secs {
        0..60 => format!("{secs} sec"),
        60..3600 => format!("{} min", secs / 60),
        3600..DAY => format!("{} h", secs / 3600),
        _ => format!("{} d", secs / DAY),
    }
}

fn duration_range(lo: u64, hi: u64) -> String {
    let (lo, hi) = (duration(lo), duration(hi));
    if lo == hi {
        return lo;
    }
    let (value, unit) = lo.split_once(' ').unwrap();
    if hi.ends_with(unit) {
        format!("{value}–{hi}")
    } else {
        format!("{lo}–{hi}")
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

    use serde_json::{from_value, json};

    fn entry(number: u64, at: u64) -> Entry {
        from_value(json!({
            "number": number, "head": "abc12345678", "base": "main", "user_id": 1,
            "username": "<requester>", "strategy": "rebase", "command": number,
            "requested_at": at, "pr": { "title": "<script>", "author": "A & B", "html_url": "javascript:alert(1)" },
        })).unwrap()
    }

    fn event(number: u64, outcome: &str, at: u64, reason: &str) -> Event {
        from_value(
            json!({ "number": number, "outcome": outcome, "finished_at": at, "reason": reason }),
        )
        .unwrap()
    }

    fn repo_view() -> RepoView {
        RepoView {
            gitea: Url::parse("https://git.example.test/gitea/").unwrap(),
            full_name: "Owner/repo".into(),
            branch: "main".into(),
            entries: vec![],
            waiting: vec![],
            history: vec![],
        }
    }

    #[test]
    fn queue_separates_waiting_and_admitted_rows_and_dates_them_correctly() {
        let name = RepoName::parse("owner/repo").unwrap();
        let now = 300;
        let mut repo = repo_view();
        let mut queued = entry(1, 60);
        queued.journey.queued_at = Some(240);
        repo.entries.push(queued);
        let mut waiting = entry(2, 180);
        waiting.journey.head_checks = Some(CheckReport::new(
            &waiting.head,
            &queue::Check::Missing(vec!["hidden".into()]),
            &[],
            now,
        ));
        repo.waiting.push(waiting.clone());
        waiting.number = 3;
        let status = crate::gitea::Status {
            context: "ci<&>".into(),
            status: "running".into(),
            target_url: "https://ci.example.test/?x=1&y=2".into(),
            ..Default::default()
        };
        waiting.journey.head_checks = Some(CheckReport::new(
            &waiting.head,
            &queue::Check::Waiting,
            &[status],
            now,
        ));
        repo.waiting.push(waiting);
        let mut rendered = String::new();
        repo_box(&mut rendered, &name, &repo, false, now, None);
        assert!(rendered.contains("1 queued · 2 waiting for PR checks"));
        let (queue, waiting) = rendered.split_once(r#"<li class="divider">"#).unwrap();
        assert!(queue.contains("queued 1 min ago"));
        assert!(!queue.contains("queued 4 min ago"));
        assert!(waiting.contains("queued 2 min ago"));
        assert_eq!(waiting.matches("pos unranked").count(), 2);
        assert!(waiting.contains("Checks not started") && waiting.contains("Checks running"));
        assert_eq!(waiting.matches(r#"<ul class="checks">"#).count(), 1);
        assert!(waiting.contains("ci&lt;&amp;&gt;") && waiting.contains("?x=1&amp;y=2"));
        assert!(queue.contains("&lt;script&gt;"));
        assert!(!rendered.contains("javascript:"));
    }

    #[test]
    fn only_admins_can_see_move_buttons_and_only_on_queued_rows_after_the_first() {
        let name = RepoName::parse("owner/repo").unwrap();
        let mut repo = repo_view();
        repo.entries = (1..=3).map(|n| entry(n, 60)).collect();
        repo.waiting.push(entry(4, 120));
        let mut html = String::new();
        repo_box(&mut html, &name, &repo, false, 180, Some("admin-token"));
        assert_eq!(html.matches("Move to front").count(), 2);
        for n in [2, 3] {
            assert!(html.contains(&format!(r#"action="/owner/repo/jump/{n}" method="post""#)));
        }
        for n in [1, 4] {
            assert!(!html.contains(&format!("/owner/repo/jump/{n}")));
        }
        assert_eq!(
            html.matches(r#"type="hidden" name="csrf" value="admin-token""#)
                .count(),
            2
        );
        html.clear();
        repo_box(&mut html, &name, &repo, false, 180, None);
        assert!(!html.contains("Move to front"));
        assert!(!html.contains("/jump/"));
    }

    #[test]
    fn recent_outcomes_interleave_and_the_home_counts_only_the_last_day() {
        let name = RepoName::parse("owner/repo").unwrap();
        let now = 150000;
        let mut repo = repo_view();
        repo.history = vec![
            event(1, "removed", now - DAY, "Old reason"),
            event(
                2,
                "turned_away",
                now - 1680,
                "required check `ci/<build>` failure",
            ),
            event(
                3,
                "landed",
                now - 900,
                "Landed in 0123456789abcdef0123456789abcdef01234567",
            ),
            event(4, "cancelled", now - 600, "Cancelled by <bob>"),
        ];
        let mut page = String::new();
        repo_box(&mut page, &name, &repo, false, now, None);
        assert!(page.find("Cancelled</span>").unwrap() < page.find("Landed</span>").unwrap());
        assert!(page.find("Landed</span>").unwrap() < page.find("Turned away</span>").unwrap());
        assert!(page.contains("28 min ago · never queued"));
        assert!(page.contains("by &lt;bob&gt;") && page.contains("ci/&lt;build&gt;"));
        assert!(page.contains("/gitea/owner/repo/commit/0123456789abcdef0123456789abcdef01234567"));
        assert!(!page.contains("Old reason"));
        assert!(page.contains("/owner/repo/history"));
        page.clear();
        repo_box(&mut page, &name, &repo, true, now, None);
        for label in ["1 landed", "1 turned away", "1 cancelled"] {
            assert!(page.contains(label));
        }
        assert!(!page.contains("1 removed"));
        page.clear();
        events(&mut page, &name, &repo, &repo.outcomes(), now);
        assert!(page.contains("Old reason"));
    }

    #[tokio::test]
    async fn pull_keeps_each_attempt_and_renders_future_steps_only_for_active_attempts() {
        let name = RepoName::parse("owner/repo").unwrap();
        let mut repo = repo_view();
        repo.waiting.push(entry(42, 40));
        repo.history
            .push(event(42, "removed", 30, "merge conflict"));
        let view = pull("reader", &name, &repo, 42, 60);
        let text = String::from_utf8(
            axum::body::to_bytes(view.into_body(), usize::MAX)
                .await
                .unwrap()
                .to_vec(),
        )
        .unwrap();
        let (_, attempts) = text.split_once("Attempt 2").unwrap();
        let (active, finished) = attempts.split_once("Attempt 1").unwrap();
        assert!(active.contains("Queued by &lt;requester&gt;"));
        assert!(active.contains("/commit/abc12345678"));
        assert_eq!(active.matches(r#"class="future""#).count(), 3);
        assert!(finished.contains("merge conflict"));
        assert!(!finished.contains(r#"class="future""#));
    }

    fn stacked(number: u64, parent: u64) -> Entry {
        Entry {
            parent: Some(queue::Parent {
                number: parent,
                head: "def".into(),
            }),
            ..entry(number, 60)
        }
    }

    async fn body(response: Response) -> String {
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        String::from_utf8(bytes.to_vec()).unwrap()
    }

    #[tokio::test]
    async fn stacked_prs_show_what_they_are_stacked_on_and_wait_for_it() {
        let name = RepoName::parse("owner/repo").unwrap();
        let link = |n: u64| format!(r#"<a class="pr" href="/owner/repo/pulls/{n}">#{n}</a>"#);
        let mut repo = repo_view();
        repo.entries = vec![entry(1, 60), stacked(2, 1), entry(5, 60), stacked(6, 1)];
        repo.waiting = vec![stacked(3, 4), entry(4, 60), stacked(7, 2), stacked(8, 9)];
        repo.history.push(event(9, "landed", 50, "Landed"));
        let mut html = String::new();
        repo_box(&mut html, &name, &repo, false, 120, Some("admin-token"));
        assert_eq!(html.matches(&format!("stacked on {}", link(1))).count(), 2);
        assert!(html.contains(&format!("stacked on {}", link(4))));
        assert_eq!(html.matches("Waiting for #4").count(), 1);
        assert!(!html.contains("Waiting for #2") && !html.contains("Waiting for #9"));
        for (n, button) in [(2, false), (5, true), (6, true)] {
            assert_eq!(
                html.contains(&format!("/owner/repo/jump/{n}")),
                button,
                "{n}"
            );
        }

        let page = body(pull("reader", &name, &repo, 3, 120)).await;
        assert!(page.contains("Waiting for #4</span>"));
        assert!(page.contains(&format!("Waiting for {} to join the queue", link(4))));
        assert!(page.contains(&format!("Join the back of the queue, behind {}", link(4))));
        let page = body(pull("reader", &name, &repo, 7, 120)).await;
        assert!(!page.contains("to join the queue"));
        assert!(page.contains(&format!("Join the back of the queue, behind {}", link(2))));
        let page = body(pull("reader", &name, &repo, 8, 120)).await;
        assert!(page.contains("Waiting for PR checks</span>"));
        assert!(page.contains("Join the back of the queue<"));
        let page = body(pull("reader", &name, &repo, 6, 120)).await;
        assert!(page.contains(&format!("stacked on {}", link(1))));
    }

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
    }
}
