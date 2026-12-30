use std::io::BufRead as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Context as _;
use clap::{Parser, Subcommand};
use halcyon_core::{Config, GameTemplate, build_rbac_service, load_templates_from_dir};
use halcyon_runtime::{DriverRegistry, K8sPodDriver, KubeVirtDriver, ProxmoxDriver};
use halcyon_server::rbac_store::PostgresRbacStore;
use halcyon_server::routes::templates::upsert_template;
use halcyon_server::{AppState, PostgresTokenVerifier, router};
use kronos_config::{AppConfig as _, Source};

#[derive(Debug, Parser)]
#[command(
    name = "halcyon",
    version,
    about = "Halcyon: Kubernetes-native game server & VM orchestration panel"
)]
struct Cli {
    /// Path to `halcyon.yaml` (default: `./halcyon.yaml` if present).
    #[arg(long, short, env = "HALCYON_CONFIG", global = true)]
    config: Option<PathBuf>,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Run the API server (API on `server.bind`, health + metrics on `server.admin_bind`).
    Serve,
    /// Validate the configuration and the game templates in `templates.dir`.
    ValidateConfig,
    /// Print or write the JSON Schema of `halcyon.yaml`.
    Schema {
        #[arg(long, short)]
        output: Option<PathBuf>,
    },
    /// Print or write the JSON Schema of game template YAML files.
    TemplateSchema {
        #[arg(long, short)]
        output: Option<PathBuf>,
    },
    /// Print or write the `OpenAPI` 3.1 specification of the HTTP API.
    Openapi {
        #[arg(long, short)]
        output: Option<PathBuf>,
    },
    /// Read a password from stdin and print its argon2id hash for `auth.local.users`.
    HashPassword,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    let source = Source {
        path: cli.config.clone(),
    };

    match cli.command {
        Commands::Schema { output } => {
            kronos_config::write_schema::<Config>(output.as_deref())?;
            Ok(())
        }
        Commands::TemplateSchema { output } => write_template_schema(output.as_deref()),
        Commands::Openapi { output } => write_openapi(output.as_deref()),
        Commands::HashPassword => {
            let mut line = String::new();
            std::io::stdin().lock().read_line(&mut line)?;
            let password = line.trim_end_matches(['\r', '\n']);
            anyhow::ensure!(!password.is_empty(), "empty password");
            println!("{}", kronos_auth::hash_password(password)?);
            Ok(())
        }
        Commands::ValidateConfig => {
            let cfg: Config = kronos_config::load(&source)?;
            if let Some(dir) = &cfg.templates.dir {
                let loaded = load_templates_from_dir(dir)
                    .with_context(|| format!("invalid game templates in {}", dir.display()))?;
                println!("{} game templates valid in {}", loaded.len(), dir.display());
            }
            println!("configuration is valid");
            Ok(())
        }
        Commands::Serve => serve(source).await,
    }
}

async fn serve(source: Source) -> anyhow::Result<()> {
    let cfg: Config = kronos_config::load(&source)?;
    kronos_telemetry::init_tracing(Config::APP, &cfg.telemetry)?;
    let metrics = kronos_telemetry::init_metrics()?;
    let shutdown = kronos_http::shutdown_token();

    let server = kronos_http::Server::new(cfg.effective_server_config()).with_metrics(metrics);
    let db = kronos_db::connect(&cfg.database).await?;
    kronos_db::migrate(&db, &sqlx::migrate!("../../migrations"), &cfg.database).await?;
    kronos_db::register_health(server.health(), db.clone());

    if let Some(dir) = &cfg.templates.dir {
        seed_templates(&db, dir).await;
    }
    if let Err(err) = halcyon_server::networking::seed_default_load_balancers(&db, &cfg).await {
        tracing::warn!(error = %err, "failed to seed default load balancers");
    }
    if let Err(err) = halcyon_server::domains::seed_default_domain(&db, &cfg).await {
        tracing::warn!(error = %err, "failed to seed default DNS domain");
    }

    let rbac_store = Arc::new(PostgresRbacStore::new(db.clone()));
    let rbac = build_rbac_service(rbac_store, &cfg);
    rbac.ensure_defaults()
        .await
        .context("failed to initialize RBAC permission groups")?;

    let mut drivers = DriverRegistry::new();
    drivers.register(Arc::new(
        K8sPodDriver::new(cfg.kubernetes.namespace.clone())
            .with_dns(cfg.dns.clone())
            .with_shared_lb_ip(cfg.networking.shared_load_balancer_ip.clone()),
    ));
    drivers.register(Arc::new(KubeVirtDriver::new()));
    drivers.register(Arc::new(ProxmoxDriver::new()));

    let auth = kronos_auth::Auth::builder(cfg.auth.clone(), &cfg.server)
        .api_tokens(Arc::new(PostgresTokenVerifier::new(db.clone())))
        .permission_resolver(Arc::new(rbac.clone()))
        .build()
        .context("failed to initialize authentication")?;
    let state = AppState::new(db, Arc::new(cfg), drivers, rbac);
    halcyon_server::reconciler::spawn_status_reconciler(state.clone(), shutdown.clone());
    halcyon_server::reconciler::spawn_dns_reconciler(state.clone(), shutdown.clone());
    halcyon_server::reconciler::spawn_schedule_runner(state.clone(), shutdown.clone());
    halcyon_server::players::spawn_player_sync(state.clone(), shutdown.clone());

    server.serve(auth.install(router(state)), shutdown).await
}

/// Upserts the built-in templates; a broken file is logged and skipped, never fatal.
async fn seed_templates(db: &sqlx::PgPool, dir: &Path) {
    match load_templates_from_dir(dir) {
        Ok(loaded) => {
            let count = loaded.len();
            for (raw_yaml, tpl) in loaded {
                if let Err(err) = upsert_template(db, &raw_yaml, &tpl).await {
                    tracing::warn!(template = %tpl.metadata.id, error = %err, "failed to seed template");
                }
            }
            tracing::info!(dir = %dir.display(), count, "seeded built-in game templates");
        }
        Err(err) => {
            tracing::warn!(dir = %dir.display(), error = %err, "cannot load built-in game templates");
        }
    }
}

fn write_template_schema(output: Option<&Path>) -> anyhow::Result<()> {
    let json = serde_json::to_string_pretty(&schemars::schema_for!(GameTemplate))? + "\n";
    if let Some(path) = output {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, json).with_context(|| format!("cannot write {}", path.display()))
    } else {
        print!("{json}");
        Ok(())
    }
}

fn write_openapi(output: Option<&Path>) -> anyhow::Result<()> {
    let json = serde_json::to_string_pretty(&halcyon_server::openapi_document(None))? + "\n";
    if let Some(path) = output {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, json).with_context(|| format!("cannot write {}", path.display()))
    } else {
        print!("{json}");
        Ok(())
    }
}
