use anyhow::{Context, Result, bail, ensure};
use merge_bot::{
    bot::{Bot, Jump, JumpResult},
    gitea::{Api, RepoName, User},
    web::{self, OAuth, Snapshots},
    webhook::{self, Deliveries, Wakeups},
};
use reqwest::Url;
use std::{
    collections::BTreeSet, fs::OpenOptions, net::SocketAddr, path::PathBuf, sync::Arc,
    time::Duration,
};
use tokio::{net::TcpListener, sync::mpsc};

struct WebArgs {
    listen: SocketAddr,
    public_url: Url,
    client_id: String,
    client_secret_file: PathBuf,
}

struct Args {
    url: Url,
    token_file: PathBuf,
    state_dir: PathBuf,
    cache_dir: PathBuf,
    repos: BTreeSet<RepoName>,
    interval: Duration,
    web: Option<WebArgs>,
}

impl Args {
    fn parse() -> Result<Self> {
        let mut url = None;
        let mut token_file = None;
        let mut state_dir = None;
        let mut cache_dir = None;
        let mut repos = BTreeSet::new();
        let mut interval = Duration::from_secs(30);
        let (mut listen, mut public_url, mut client_id, mut client_secret_file) =
            (None, None, None, None);
        let mut args = std::env::args().skip(1);
        while let Some(key) = args.next() {
            if key == "--help" {
                println!(
                    "merge-bot --gitea-url URL --token-file PATH --state-dir DIR --cache-dir DIR [--repo owner/name ...] [--poll-interval SECS] [--listen ADDR:PORT --public-url URL --oauth-client-id ID --oauth-client-secret-file PATH]"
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
                "--listen" => listen = Some(value.parse()?),
                "--public-url" => {
                    public_url = Some(Url::parse(&value).context("invalid public URL")?)
                }
                "--oauth-client-id" => client_id = Some(value),
                "--oauth-client-secret-file" => client_secret_file = Some(value.into()),
                _ => bail!("unknown argument {key}"),
            }
        }
        let url = url.context("--gitea-url is required")?;
        ensure!(
            valid_base(&url),
            "Gitea URL must be HTTP(S) without credentials, query or fragment"
        );
        ensure!(!interval.is_zero(), "poll interval must be positive");
        let web = match (listen, public_url, client_id, client_secret_file) {
            (None, None, None, None) => None,
            (Some(listen), Some(public_url), Some(client_id), Some(client_secret_file)) => {
                ensure!(
                    valid_base(&public_url) && public_url.path() == "/",
                    "public URL must be an HTTP(S) origin without credentials, query or fragment"
                );
                ensure!(!client_id.is_empty(), "OAuth client ID must not be empty");
                Some(WebArgs {
                    listen,
                    public_url,
                    client_id,
                    client_secret_file,
                })
            }
            _ => bail!(
                "the web UI requires --listen, --public-url, --oauth-client-id and --oauth-client-secret-file together"
            ),
        };
        Ok(Self {
            url,
            token_file: token_file.context("--token-file is required")?,
            state_dir: state_dir.context("--state-dir is required")?,
            cache_dir: cache_dir.context("--cache-dir is required")?,
            repos,
            interval,
            web,
        })
    }
}

fn valid_base(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https")
        && url.host().is_some()
        && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none()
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
    let mut bot = Bot {
        api,
        user,
        root: args.state_dir,
        cache: args.cache_dir,
        public_url: None,
        snapshots: None,
        webhook_secret: None,
    };
    let wakeups = Arc::new(Wakeups::default());
    let (jumps, requests) = mpsc::channel(16);
    if let Some(web) = args.web {
        let client_secret = std::fs::read_to_string(web.client_secret_file)
            .context("read OAuth client secret file")?;
        let client_secret = client_secret.trim().to_owned();
        ensure!(
            !client_secret.is_empty(),
            "OAuth client secret file is empty"
        );
        let listener = TcpListener::bind(web.listen)
            .await
            .context("bind web UI listener")?;
        let snapshots = Snapshots::default();
        bot.snapshots = Some(snapshots.clone());
        bot.public_url = Some(web.public_url.clone());
        let secret = webhook::load_secret(&bot.root).context("load webhook secret")?;
        bot.webhook_secret = Some(secret.clone());
        tracing::info!(address = %web.listen, "serving merge queue web UI");
        let oauth = OAuth {
            public_url: web.public_url,
            client_id: web.client_id,
            client_secret,
        };
        let server = tokio::spawn(web::serve(
            listener,
            bot.api.base.clone(),
            oauth,
            snapshots,
            jumps,
            Deliveries {
                secret,
                wakeups: wakeups.clone(),
            },
        ));
        tokio::select! {
            result = server => result.context("web UI server task")?,
            result = poll(&bot, args.repos, args.interval, requests, &wakeups) => result,
        }
    } else {
        drop(jumps);
        poll(&bot, args.repos, args.interval, requests, &wakeups).await
    }
}

async fn poll(
    bot: &Bot,
    mut repos: BTreeSet<RepoName>,
    interval: Duration,
    mut requests: mpsc::Receiver<Jump>,
    wakeups: &Wakeups,
) -> Result<()> {
    let discover = repos.is_empty();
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
                        for repo in repos.difference(&found) {
                            if let Err(error) = bot.unregister_hook(repo).await {
                                tracing::warn!(%repo, error = %format!("{error:#}"), "could not delete webhook");
                            }
                        }
                        repos = found;
                        if let Some(snapshots) = &bot.snapshots {
                            snapshots
                                .write()
                                .unwrap()
                                .retain(|repo, _| repos.contains(repo));
                        }
                        log_repos(&repos);
                    }
                }
                Err(error) => {
                    tracing::warn!(error = %format!("{error:#}"), "repository discovery failed")
                }
            }
        }
        if n == 0 {
            for repo in &repos {
                if let Err(error) = bot.register_hook(repo).await {
                    tracing::warn!(%repo, error = %format!("{error:#}"), "could not register webhook");
                }
            }
        }
        for repo in &repos {
            if let Ok(jump) = requests.try_recv() {
                apply_jump(bot, &repos, jump).await;
            }
            wakeups.take(repo);
            poll_repo(bot, repo).await;
        }
        n = (n + 1) % 10;
        let delay = tokio::time::sleep(interval);
        tokio::pin!(delay);
        loop {
            tokio::select! {
                _ = &mut delay => break,
                Some(jump) = requests.recv() => apply_jump(bot, &repos, jump).await,
                woken = wakeups.wait(&repos) => {
                    for repo in woken {
                        poll_repo(bot, &repo).await;
                    }
                }
            }
        }
    }
}

async fn apply_jump(bot: &Bot, repos: &BTreeSet<RepoName>, jump: Jump) {
    let Jump {
        repo,
        number,
        user,
        reply,
    } = jump;
    if !repos.contains(&repo) {
        let _ = reply.send(JumpResult::NotFound);
        return;
    }
    match bot.jump(&repo, number, user).await {
        Ok(moved) => {
            let _ = reply.send(JumpResult::Done);
            if moved {
                poll_repo(bot, &repo).await;
            }
        }
        Err(error) => {
            tracing::warn!(%repo, pr = number, error = %format!("{error:#}"), "could not move PR");
            let _ = reply.send(JumpResult::Failed);
        }
    }
}

async fn poll_repo(bot: &Bot, repo: &RepoName) {
    if let Err(error) = bot.poll(repo).await {
        tracing::warn!(%repo, error = %format!("{error:#}"), "repository poll failed");
    }
}

fn log_repos(repos: &BTreeSet<RepoName>) {
    let repos: Vec<String> = repos.iter().map(ToString::to_string).collect();
    tracing::info!(repos = repos.join(", "), "tracking repositories");
}
