//! `iwbtg-server`: the IWBTG Collection leaderboard server (docs/ARCHITECTURE.md).
//!
//! Opens the SQLite database and runs its migrations, then serves the HTTP surface (#153).

use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use tokio::net::TcpListener;

#[derive(Parser)]
#[command(name = "iwbtg-server", version, about = "IWBTG Collection leaderboard server")]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,

    /// Address to listen on (env: IWBTG_BIND).
    #[arg(long, env = "IWBTG_BIND", default_value = "127.0.0.1:8080")]
    bind: SocketAddr,

    /// SQLite database file; its folder is created if missing (env: IWBTG_DB).
    #[arg(long, env = "IWBTG_DB", default_value = iwbtg_server::db::DEFAULT_PATH)]
    db: PathBuf,

    /// Folder holding `catalog.json` and `files/<sha256>` to serve (env: IWBTG_CATALOG_DIR).
    /// Unset, the download routes answer 404.
    #[arg(long, env = "IWBTG_CATALOG_DIR")]
    catalog_dir: Option<PathBuf>,

    /// healthchecks.io ping URL, GET at startup and every 5 minutes (env: HEALTHCHECKS_URL).
    /// Unset, no pings are sent.
    #[arg(long, env = "HEALTHCHECKS_URL")]
    healthchecks_url: Option<String>,

    /// Admin listener address; unset, the review queue is disabled (env: IWBTG_ADMIN_BIND).
    /// Bind it to the tailnet address, never to the public one (security rule 6).
    #[arg(long, env = "IWBTG_ADMIN_BIND")]
    admin_bind: Option<SocketAddr>,

    /// Comma-separated account ids allowed on the admin listener (env: IWBTG_ADMIN_ACCOUNTS).
    #[arg(long, env = "IWBTG_ADMIN_ACCOUNTS")]
    admin_accounts: Option<String>,

    /// Base32 TOTP secret for the admin listener (env: IWBTG_ADMIN_TOTP_SECRET). Never logged.
    #[arg(long, env = "IWBTG_ADMIN_TOTP_SECRET")]
    admin_totp_secret: Option<String>,

    /// Print a new TOTP secret and its otpauth URL, then exit.
    #[arg(long)]
    admin_new_secret: bool,

    /// Google OAuth client id; with `GOOGLE_CLIENT_SECRET`, enables Google sign-in (#158).
    #[arg(long, env = "GOOGLE_CLIENT_ID")]
    google_client_id: Option<String>,

    /// Google OAuth client secret. Never logged.
    #[arg(long, env = "GOOGLE_CLIENT_SECRET")]
    google_client_secret: Option<String>,

    /// Discord OAuth client id; with `DISCORD_CLIENT_SECRET`, enables Discord sign-in (#158).
    #[arg(long, env = "DISCORD_CLIENT_ID")]
    discord_client_id: Option<String>,

    /// Discord OAuth client secret. Never logged.
    #[arg(long, env = "DISCORD_CLIENT_SECRET")]
    discord_client_secret: Option<String>,

    /// Public origin the OIDC callback is registered under, e.g. `https://iwbtg.example`
    /// (env: IWBTG_PUBLIC_URL). Unset, Google/Discord sign-in is disabled.
    #[arg(long, env = "IWBTG_PUBLIC_URL")]
    public_url: Option<String>,
}

#[derive(Subcommand)]
enum Command {
    /// Verify one queued run in this process (internal: the worker spawns it hardened, #163).
    Verify {
        /// SQLite database file (env: IWBTG_DB).
        #[arg(long, env = "IWBTG_DB", default_value = iwbtg_server::db::DEFAULT_PATH)]
        db: PathBuf,
        /// Folder holding `catalog.json` and `files/<sha256>` (env: IWBTG_CATALOG_DIR).
        #[arg(long, env = "IWBTG_CATALOG_DIR")]
        catalog_dir: PathBuf,
        /// Id of the `runs` row to verify.
        #[arg(long)]
        run: i64,
    },
    /// Check one game's stored runs against a target engine revision (internal: the upgrade job).
    Upgrade {
        /// SQLite database file (env: IWBTG_DB).
        #[arg(long, env = "IWBTG_DB", default_value = iwbtg_server::db::DEFAULT_PATH)]
        db: PathBuf,
        /// Folder holding `catalog.json` and `files/<sha256>` (env: IWBTG_CATALOG_DIR).
        #[arg(long, env = "IWBTG_CATALOG_DIR")]
        catalog_dir: PathBuf,
        /// The game's package id.
        #[arg(long)]
        package: String,
        /// The last SAFE revision the check starts from.
        #[arg(long)]
        from: u16,
        /// The revision to test.
        #[arg(long)]
        to: u16,
    },
}

#[tokio::main]
async fn main() -> ExitCode {
    // JSON logs on stdout (docs/ARCHITECTURE.md, Logs and monitoring).
    tracing_subscriber::fmt().json().init();
    let cli = Cli::parse();
    if let Some(Command::Verify { db, catalog_dir, run }) = cli.command {
        return match iwbtg_server::verify::verify_child(&db, &catalog_dir, run).await {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                tracing::error!(%error, "verification child");
                eprintln!("iwbtg-server verify: {error}");
                ExitCode::FAILURE
            }
        };
    }
    if let Some(Command::Upgrade {
        db,
        catalog_dir,
        package,
        from,
        to,
    }) = cli.command
    {
        let item = iwbtg_server::upgrade::Due {
            package_id: package,
            from_revision: from,
            to_revision: to,
            gameplay_hash: None,
        };
        return match iwbtg_server::upgrade::check_child(&db, &catalog_dir, item).await {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                tracing::error!(%error, "upgrade child");
                eprintln!("iwbtg-server upgrade: {error}");
                ExitCode::FAILURE
            }
        };
    }
    if cli.admin_new_secret {
        let secret = iwbtg_server::admin::new_secret();
        println!("TOTP secret: {secret}");
        println!("otpauth URL: {}", iwbtg_server::admin::otpauth_url(&secret));
        println!("Store it in the authenticator app and as IWBTG_ADMIN_TOTP_SECRET in server.env.");
        return ExitCode::SUCCESS;
    }
    let oidc = oidc_config(&cli);
    match serve(
        cli.bind,
        &cli.db,
        cli.catalog_dir,
        cli.healthchecks_url,
        cli.admin_bind,
        cli.admin_accounts,
        cli.admin_totp_secret,
        oidc,
    )
    .await
    {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            tracing::error!(%err, "server stopped");
            eprintln!("iwbtg-server: {err}");
            ExitCode::FAILURE
        }
    }
}

/// Google/Discord sign-in is enabled only when the redirect origin and both halves of a provider's
/// pair are present; anything incomplete is ignored, like SMTP and the catalog (#158). A missing
/// `IWBTG_PUBLIC_URL` disables both, because the callback cannot be built without it.
fn oidc_config(cli: &Cli) -> Option<iwbtg_server::oidc::OidcConfig> {
    use iwbtg_server::oidc::{OidcConfig, Provider, ProviderConfig};

    let Some(public_url) = cli.public_url.clone() else {
        if cli.google_client_id.is_some() || cli.discord_client_id.is_some() {
            tracing::warn!("IWBTG_PUBLIC_URL is unset; Google/Discord sign-in is disabled");
        }
        return None;
    };
    let provider =
        |name: &str, id: &Option<String>, secret: &Option<String>, which: Provider| match (id, secret) {
            (Some(client_id), Some(client_secret)) => Some(ProviderConfig {
                client_id: client_id.clone(),
                client_secret: client_secret.clone(),
                base_url: which.default_base().to_owned(),
            }),
            (None, None) => None,
            _ => {
                tracing::warn!("{name} sign-in needs both the client id and secret; disabled");
                None
            }
        };
    let google = provider(
        "Google",
        &cli.google_client_id,
        &cli.google_client_secret,
        Provider::Google,
    );
    let discord = provider(
        "Discord",
        &cli.discord_client_id,
        &cli.discord_client_secret,
        Provider::Discord,
    );
    Some(OidcConfig {
        public_url,
        google,
        discord,
    })
}

#[allow(clippy::too_many_arguments)]
async fn serve(
    bind: SocketAddr,
    db: &std::path::Path,
    catalog_dir: Option<PathBuf>,
    healthchecks_url: Option<String>,
    admin_bind: Option<SocketAddr>,
    admin_accounts: Option<String>,
    admin_totp_secret: Option<String>,
    oidc: Option<iwbtg_server::oidc::OidcConfig>,
) -> Result<(), Box<dyn std::error::Error>> {
    // A failed open or migration is fatal: never serve on a half-ready database.
    let pool = iwbtg_server::db::connect(db).await?;
    match &catalog_dir {
        Some(dir) => tracing::info!(dir = %dir.display(), "serving catalog"),
        None => tracing::info!("catalog disabled (IWBTG_CATALOG_DIR unset)"),
    }
    // Verification runs in children of this binary, so it needs both halves of its own address
    // (#163). Without a catalog there is nothing to verify against.
    match &catalog_dir {
        Some(dir) => match std::env::current_exe() {
            Ok(executable) => {
                let config = iwbtg_server::verify::WorkerConfig {
                    executable,
                    db: db.to_path_buf(),
                    catalog_dir: dir.clone(),
                    timeout: iwbtg_server::verify::CHILD_TIMEOUT,
                };
                tokio::spawn(iwbtg_server::verify::worker(pool.clone(), config));
                tracing::info!("verification worker started");
            }
            Err(error) => tracing::error!(
                %error,
                "verification worker disabled: cannot find my own executable"
            ),
        },
        None => tracing::info!("verification worker disabled (IWBTG_CATALOG_DIR unset)"),
    }
    // The check URL is not logged: it is a capability that can silence the check.
    match healthchecks_url {
        Some(url) => {
            tracing::info!("healthchecks pings enabled (every 5 minutes)");
            tokio::spawn(iwbtg_server::health::ping_forever(
                url,
                iwbtg_server::health::INTERVAL,
            ));
        }
        None => tracing::info!("healthchecks pings disabled (HEALTHCHECKS_URL unset)"),
    }
    // Password-reset email (#160). Unset SMTP_URL/MAIL_FROM only disables delivery; the reset
    // endpoint keeps the same answer, and the rest of the server is unaffected.
    let mailer = iwbtg_server::mail::Mailer::from_env();
    if mailer.is_enabled() {
        tracing::info!("email delivery enabled");
    } else {
        tracing::info!("email delivery disabled (SMTP_URL/MAIL_FROM unset)");
    }
    // Engine-revision checks (#62): one scan at startup, in children. The catalog package and the
    // stored replays are untrusted, so nothing here simulates in this process.
    if let Some(dir) = &catalog_dir {
        match std::env::current_exe() {
            Ok(executable) => {
                let recipients = admin_accounts
                    .as_deref()
                    .map(|ids| {
                        ids.split(',')
                            .filter_map(|id| id.trim().parse::<i64>().ok())
                            .collect()
                    })
                    .unwrap_or_default();
                let config = iwbtg_server::upgrade::Config {
                    executable,
                    db: db.to_path_buf(),
                    catalog_dir: dir.clone(),
                    timeout: iwbtg_server::verify::CHILD_TIMEOUT,
                    recipients,
                };
                tokio::spawn(iwbtg_server::upgrade::run_due(
                    pool.clone(),
                    config,
                    mailer.clone(),
                ));
                tracing::info!("engine revision check started");
            }
            Err(error) => tracing::error!(
                %error,
                "engine revision check disabled: cannot find my own executable"
            ),
        }
    }
    // In-client bug reports (#197). Without a token the route answers 503; the rest is unchanged.
    let github = iwbtg_server::reports::GitHub::from_env();
    if github.is_enabled() {
        tracing::info!("bug report filing enabled");
    } else {
        tracing::info!("bug report filing disabled (IWBTG_GITHUB_TOKEN unset)");
    }
    // Only whether each provider is on; the ids and secrets never reach the log (#158).
    match &oidc {
        Some(oidc) => tracing::info!(
            google = oidc.google.is_some(),
            discord = oidc.discord.is_some(),
            "OIDC sign-in configured"
        ),
        None => tracing::info!("OIDC sign-in disabled"),
    }
    // The admin listener is opt-in and needs its own credentials. A misconfiguration is fatal:
    // running without the review queue when it was asked for must be visible, never silent.
    let admin = match admin_bind {
        Some(admin_bind) => {
            let accounts = admin_accounts.ok_or("IWBTG_ADMIN_ACCOUNTS is required with IWBTG_ADMIN_BIND")?;
            let ids = accounts
                .split(',')
                .map(|id| id.trim().parse::<i64>())
                .collect::<Result<Vec<_>, _>>()
                .map_err(|error| format!("IWBTG_ADMIN_ACCOUNTS: {error}"))?;
            let secret =
                admin_totp_secret.ok_or("IWBTG_ADMIN_TOTP_SECRET is required with IWBTG_ADMIN_BIND")?;
            let config = iwbtg_server::admin::AdminConfig::new(ids, &secret)
                .map_err(|error| format!("admin listener: {error}"))?;
            Some((admin_bind, config))
        }
        None => {
            if admin_accounts.is_some() || admin_totp_secret.is_some() {
                tracing::warn!("admin settings ignored (IWBTG_ADMIN_BIND unset)");
            }
            None
        }
    };

    let listener = TcpListener::bind(bind).await?;
    // Log the bound address, not the requested one: port 0 picks a free port.
    let addr = listener.local_addr()?;
    tracing::info!(%addr, "listening");
    // Connect info gives the rate limiter a peer address when CF-Connecting-IP is absent
    // (local development); behind cloudflared the header is always the key (#161).
    let app = iwbtg_server::app_with_github(pool.clone(), catalog_dir, mailer, oidc, github);
    let public = axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>());
    match admin {
        Some((admin_bind, config)) => {
            let admin_listener = TcpListener::bind(admin_bind).await?;
            tracing::info!(
                addr = %admin_listener.local_addr()?,
                "admin listener (tailnet only)"
            );
            // The admin listener shares the pool; its own limiter and mailer are irrelevant
            // (auth's sign-in rate limit keys on the tailnet peer address).
            let state = iwbtg_server::app_state(pool, None, iwbtg_server::mail::Mailer::disabled());
            let admin = axum::serve(
                admin_listener,
                iwbtg_server::admin::app(state, config).into_make_service_with_connect_info::<SocketAddr>(),
            );
            tokio::try_join!(public, admin)?;
        }
        None => public.await?,
    }
    Ok(())
}
