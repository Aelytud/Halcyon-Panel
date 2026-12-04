use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use halcyon_runtime::DriverRegistry;
use metrics_exporter_prometheus::PrometheusHandle;
use sqlx::PgPool;
use tokio::sync::Mutex;

use crate::config::Config;

#[derive(Clone)]
pub struct AppState {
    pub db: PgPool,
    pub config: Config,
    pub drivers: Arc<DriverRegistry>,
    pub http: reqwest::Client,
    pub cookie_key: [u8; 32],
    pub prom_handle: Option<PrometheusHandle>,
    pub rate_limits: Arc<Mutex<HashMap<String, Vec<Instant>>>>,
}

impl AppState {
    pub async fn check_rate_limit(&self, key: &str, max_per_min: usize) -> bool {
        let now = Instant::now();
        let window = std::time::Duration::from_secs(60);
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
