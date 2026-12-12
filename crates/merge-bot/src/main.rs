use anyhow::{Context, Result, bail, ensure};
use merge_bot::{
    bot::Bot,
    gitea::{Api, RepoName, User},
};
use reqwest::Url;
use std::{collections::BTreeSet, fs::OpenOptions, path::PathBuf, time::Duration};

struct Args {
    url: Url,
    token_file: PathBuf,
    state_dir: PathBuf,
    cache_dir: PathBuf,
    repos: BTreeSet<RepoName>,
    interval: Duration,
}

impl Args {
    fn parse() -> Result<Self> {
        let mut url = None;
        let mut token_file = None;
        let mut state_dir = None;
        let mut cache_dir = None;
        let mut repos = BTreeSet::new();
        let mut interval = Duration::from_secs(30);
        let mut args = std::env::args().skip(1);
        while let Some(key) = args.next() {
            if key == "--help" {
                println!(
                    "merge-bot --gitea-url URL --token-file PATH --state-dir DIR --cache-dir DIR [--repo owner/name ...] [--poll-interval SECS]"
                );
                std::process::exit(0);
            }
            let value = args
                .next()
                .with_context(|| format!("missing value for {key}"))?;
            match key.as_str() {
                "--gitea-url" => url = Some(Url::parse(&value)?),
                "--token-file" => token_file = Some(value.into()),
                "--state-dir" => state_dir = Some(value.into()),
                "--cache-dir" => cache_dir = Some(value.into()),
                "--repo" => {
                    repos.insert(RepoName::parse(&value)?);
                }
                "--poll-interval" => interval = Duration::from_secs(value.parse()?),
                _ => bail!("unknown argument {key}"),
            }
        }
        let url = url.context("--gitea-url is required")?;
        ensure!(
            matches!(url.scheme(), "http" | "https")
                && url.host().is_some()
                && url.username().is_empty()
                && url.password().is_none()
                && url.query().is_none()
                && url.fragment().is_none(),
            "Gitea URL must be HTTP(S) without credentials, query or fragment"
        );
        ensure!(!interval.is_zero(), "poll interval must be positive");
        Ok(Self {
            url,
            token_file: token_file.context("--token-file is required")?,
            state_dir: state_dir.context("--state-dir is required")?,
            cache_dir: cache_dir.context("--cache-dir is required")?,
            repos,
            interval,
        })
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();
    let args = Args::parse()?;
    let token = std::fs::read_to_string(args.token_file).context("read token file")?;
    let token = token.trim();
    ensure!(
        !token.is_empty() && token.bytes().all(|b| b.is_ascii_alphanumeric()),
        "invalid Gitea token"
    );
    std::fs::create_dir_all(&args.state_dir)?;
    let lock = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(args.state_dir.join("lock"))?;
    lock.try_lock().context("state directory already locked")?;
    let api = Api::new(args.url, token.to_owned())?;
    let user: User = api.get(api.url(&["user"])).await?;
    tracing::info!(username = user.login, "authenticated with Gitea");
    let bot = Bot {
        api,
        user,
        root: args.state_dir,
        cache: args.cache_dir,
    };
    let discover = args.repos.is_empty();
    let mut repos = args.repos;
    if !discover {
        log_repos(&repos);
    }
    let mut n = 0;
    loop {
        if discover && n == 0 {
            match bot.discover().await {
                Ok(found) => {
                    let found: BTreeSet<_> = found.into_iter().collect();
                    if found != repos || found.is_empty() {
                        repos = found;
                        log_repos(&repos);
                    }
                }
                Err(error) => {
                    tracing::warn!(error = %format!("{error:#}"), "repository discovery failed")
                }
            }
        }
        for repo in &repos {
            if let Err(error) = bot.poll(repo).await {
                tracing::warn!(%repo, error = %format!("{error:#}"), "repository poll failed");
            }
        }
        n = (n + 1) % 10;
        tokio::time::sleep(args.interval).await;
    }
}

fn log_repos(repos: &BTreeSet<RepoName>) {
    let repos: Vec<String> = repos.iter().map(ToString::to_string).collect();
    tracing::info!(repos = repos.join(", "), "tracking repositories");
}
