use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use clap::{Parser, Subcommand};
use halcyon_core::{GameTemplate, load_templates_from_dir};
use halcyon_runtime::{DriverRegistry, K8sPodDriver, KubeVirtDriver, ProxmoxDriver};
use metrics_exporter_prometheus::PrometheusBuilder;
use sqlx::postgres::PgPoolOptions;
use tokio::sync::Mutex;
use tracing::{info, warn};
use tracing_subscriber::EnvFilter;

use halcyon_server::config::Config;
use halcyon_server::routes;
use halcyon_server::routes::templates::upsert_template;
use halcyon_server::state::AppState;

#[derive(Parser)]
#[command(
    name = "halcyon",
    version,
    about = "Halcyon Kubernetes-native game server & VM orchestration panel"
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand)]
enum Commands {
    /// Start the Halcyon HTTP + WebSocket API server
    Serve,
    /// Validate environment settings and YAML game templates
    ValidateConfig {
        #[arg(long, env = "HALCYON_TEMPLATES_DIR", default_value = "./templates")]
        templates_dir: PathBuf,
    },
    /// Export the JSON Schema for GameTemplate YAML files
    Schema {
        #[arg(long, short)]
        output: Option<PathBuf>,
    },
}

fn init_tracing(level: &str, format: &str) {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| {
        EnvFilter::new(format!(
            "{level},halcyon_server=info,halcyon_runtime=info,tower_http=info"
        ))
    });
    if format.eq_ignore_ascii_case("json") {
        let _ = tracing_subscriber::fmt()
            .with_env_filter(filter)
            .json()
            .try_init();
    } else {
        let _ = tracing_subscriber::fmt().with_env_filter(filter).try_init();
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    let cmd = cli.command.unwrap_or(Commands::Serve);

    match cmd {
        Commands::Schema { output } => {
            let schema = schemars::schema_for!(GameTemplate);
            let json = serde_json::to_string_pretty(&schema)?;
            if let Some(path) = output {
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::write(&path, format!("{json}\n"))?;
                println!("Wrote JSON Schema to {}", path.display());
            } else {
                println!("{json}");
            }
            return Ok(());
        }
        Commands::ValidateConfig { templates_dir } => {
            let loaded = load_templates_from_dir(&templates_dir)?;
            let cfg = Config::from_env()?;
            // Validate env parseability even in dev CI; full secret checks run at serve.
            if cfg.auth_mode != halcyon_server::config::AuthMode::Dev
                && std::env::var("HALCYON_SESSION_SECRET").is_ok()
            {
                cfg.validate()?;
            }
            println!(
                "Configuration valid ({} game templates validated in {})",
                loaded.len(),
                templates_dir.display()
            );
            return Ok(());
        }
        Commands::Serve => {
            run_server().await?;
        }
    }

    Ok(())
}

async fn run_server() -> anyhow::Result<()> {
    let config = Config::from_env()?;
    init_tracing(&config.log_level, &config.log_format);
    config.validate()?;

    let prom_handle = PrometheusBuilder::new().install_recorder().ok();

    info!(
        bind_addr = %config.bind_addr,
        auth_mode = ?config.auth_mode,
        namespace = %config.k8s_namespace,
        "starting Halcyon control plane"
    );

    let db = PgPoolOptions::new()
        .max_connections(15)
        .connect(&config.database_url)
        .await?;

    sqlx::migrate!("../../migrations").run(&db).await?;

    match load_templates_from_dir(&config.templates_dir) {
        Ok(loaded) => {
            for (raw_yaml, tpl) in loaded {
                if let Err(err) = upsert_template(&db, &raw_yaml, &tpl).await {
                    warn!(template = %tpl.metadata.id, "failed seeding template: {err}");
                }
            }
            info!(dir = %config.templates_dir.display(), "seeded built-in YAML templates");
        }
        Err(err) => {
            warn!(dir = %config.templates_dir.display(), "unable to load built-in templates: {err}");
        }
    }

    let mut registry = DriverRegistry::new();
    registry.register(Arc::new(K8sPodDriver::new(config.k8s_namespace.clone())));
    registry.register(Arc::new(KubeVirtDriver::new()));
    registry.register(Arc::new(ProxmoxDriver::new()));

    let state = AppState {
        db,
        cookie_key: config.cookie_key(),
        config: config.clone(),
        drivers: Arc::new(registry),
        http: reqwest::Client::new(),
        prom_handle,
        rate_limits: Arc::new(Mutex::new(HashMap::new())),
    };

    let app = routes::build_router(state);
    let listener = tokio::net::TcpListener::bind(config.bind_addr).await?;
    info!("listening on {}", config.bind_addr);
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await?;

    Ok(())
}
