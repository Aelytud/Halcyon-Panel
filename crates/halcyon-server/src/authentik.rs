//! Creates the group of a domain in authentik, so nobody has to do it by hand. Halcyon only looks
//! for groups and adds them: members are managed in authentik, and no group is ever deleted.

use std::time::Duration;

use halcyon_core::Config;
use serde::Deserialize;
use tracing::{info, warn};
use uuid::Uuid;

use crate::state::AppState;

#[derive(Deserialize)]
struct GroupList {
    results: Vec<Group>,
}

#[derive(Deserialize)]
struct Group {
    name: String,
}

/// Name of the group for a domain, e.g. `grp-halcyon-domain-play.example.com`.
pub fn domain_group_name(cfg: &Config, zone: &str) -> String {
    format!("{}{zone}", cfg.authentik.domain_group_prefix.trim())
}

async fn ensure_group(cfg: &Config, name: &str) -> Result<(), String> {
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|e| e.to_string())?;
    let url = format!(
        "{}/api/v3/core/groups/",
        cfg.authentik.url.trim().trim_end_matches('/')
    );
    let token = cfg.authentik.token.as_deref().unwrap_or_default().trim();
    let found: GroupList = http
        .get(&url)
        .query(&[("name", name), ("include_users", "false")])
        .bearer_auth(token)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|e| format!("authentik: {}", e.without_url()))?
        .json()
        .await
        .map_err(|e| format!("invalid authentik response: {}", e.without_url()))?;
    if found.results.iter().any(|g| g.name == name) {
        return Ok(());
    }
    http.post(&url)
        .bearer_auth(token)
        .json(&serde_json::json!({ "name": name }))
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|e| format!("authentik: {}", e.without_url()))?;
    info!(group = name, "created a group in authentik");
    Ok(())
}

/// Gives every domain without a group its own one and lets the members use the domain. Called
/// after a domain is added and again every few minutes, so an outage of authentik heals itself.
pub async fn ensure_domain_groups(state: &AppState) {
    if !state.config.authentik.enabled {
        return;
    }
    let missing: Vec<(Uuid, String)> = match sqlx::query_as(
        "SELECT id, zone FROM dns_domains WHERE directory_group IS NULL ORDER BY zone",
    )
    .fetch_all(&state.db)
    .await
    {
        Ok(rows) => rows,
        Err(err) => {
            warn!(error = %err, "could not read the domains without a group");
            return;
        }
    };
    for (id, zone) in missing {
        let name = domain_group_name(&state.config, &zone);
        let result = match ensure_group(&state.config, &name).await {
            Ok(()) => link_group(state, id, &name)
                .await
                .map_err(|e| e.to_string()),
            Err(err) => Err(err),
        };
        if let Err(err) = result {
            warn!(domain = %zone, group = %name, error = %err, "could not set up the group of a domain");
        }
    }
}

async fn link_group(state: &AppState, domain_id: Uuid, name: &str) -> sqlx::Result<()> {
    let mut tx = state.db.begin().await?;
    let group_id: Uuid = sqlx::query_scalar(
        r"
        INSERT INTO groups (authentik_group_name, display_name, synced_at)
        VALUES ($1, $1, NOW())
        ON CONFLICT (authentik_group_name) DO UPDATE SET synced_at = NOW()
        RETURNING id
        ",
    )
    .bind(name)
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query(
        r"
        INSERT INTO dns_domain_permissions (domain_id, principal_type, principal_id, allow_apex)
        SELECT id, 'group', $2, allow_apex FROM dns_domains WHERE id = $1
        ON CONFLICT (domain_id, principal_type, principal_id) DO NOTHING
        ",
    )
    .bind(domain_id)
    .bind(group_id)
    .execute(&mut *tx)
    .await?;
    sqlx::query("UPDATE dns_domains SET directory_group = $2 WHERE id = $1")
        .bind(domain_id)
        .bind(name)
        .execute(&mut *tx)
        .await?;
    tx.commit().await
}
