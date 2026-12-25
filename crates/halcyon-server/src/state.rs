use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use halcyon_core::Config;
use halcyon_runtime::DriverRegistry;
use sqlx::PgPool;
use tokio::sync::Mutex;
use uuid::Uuid;

use crate::actor::ActorCache;
use crate::dns_sync::DnsSyncService;

/// Shared state of all handlers (cheap to clone).
#[derive(Clone)]
pub struct AppState {
    pub db: PgPool,
    pub config: Arc<Config>,
    pub drivers: Arc<DriverRegistry>,
    pub actors: ActorCache,
    pub rbac: kronos_rbac::RbacService,
    pub dns_sync: DnsSyncService,
    /// Why the name of a server is not (fully) published, from the last sync.
    pub dns_problems: Arc<dashmap::DashMap<Uuid, String>>,
    rate_limits: Arc<Mutex<HashMap<String, Vec<Instant>>>>,
}

impl std::fmt::Debug for AppState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppState").finish_non_exhaustive()
    }
}

impl AppState {
    pub fn new(
        db: PgPool,
        config: Arc<Config>,
        drivers: DriverRegistry,
        rbac: kronos_rbac::RbacService,
    ) -> Self {
        let dns_sync = DnsSyncService::new(config.dns.clone());
        Self {
            db,
            config,
            drivers: Arc::new(drivers),
            actors: ActorCache::default(),
            rbac,
            dns_sync,
            dns_problems: Arc::default(),
            rate_limits: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Sliding one-minute window per `key`; `false` when the limit is reached.
    pub async fn check_rate_limit(&self, key: &str, max_per_min: usize) -> bool {
        let now = Instant::now();
        let window = Duration::from_secs(60);
        let mut map = self.rate_limits.lock().await;
        if map.len() > 1024 {
            map.retain(|_, hits| hits.iter().any(|t| now.duration_since(*t) < window));
        }
        let hits = map.entry(key.to_string()).or_default();
        hits.retain(|t| now.duration_since(*t) < window);
        if hits.len() >= max_per_min {
            return false;
        }
        hits.push(now);
        true
    }
}
