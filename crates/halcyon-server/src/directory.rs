//! Group directory: the names of all groups at the OIDC provider, so admins can pick groups whose
//! members never signed in. See `halcyon_core::config::DirectoryConfig`.

use std::time::Duration;

use anyhow::{Context, bail};
use halcyon_core::Config;
use serde_json::Value;
use tracing::warn;

use crate::state::AppState;

const TIMEOUT: Duration = Duration::from_secs(5);

/// Adds groups missing in the database. A provider that does not answer only costs the new names.
pub async fn sync_groups(state: &AppState) {
    if !state.config.directory.enabled || !state.check_rate_limit("directory", 6).await {
        return;
    }
    let names = match fetch_group_names(&state.config).await {
        Ok(names) => names,
        Err(err) => {
            warn!(error = %format!("{err:#}"), "could not read the groups of the identity provider");
            return;
        }
    };
    let res = sqlx::query(
        r"
        INSERT INTO groups (authentik_group_name, display_name, synced_at)
        SELECT name, name, NOW() FROM UNNEST($1::text[]) AS name
        ON CONFLICT (authentik_group_name) DO NOTHING
        ",
    )
    .bind(&names)
    .execute(&state.db)
    .await;
    if let Err(err) = res {
        warn!(error = %err, "could not store the groups of the identity provider");
    }
}

async fn fetch_group_names(config: &Config) -> anyhow::Result<Vec<String>> {
    let oidc = &config.auth.oidc;
    let issuer = oidc.issuer_url.as_ref().context("no OIDC issuer")?;
    let secret = oidc.client_secret.as_deref().context("no client secret")?;
    let http = reqwest::Client::builder().timeout(TIMEOUT).build()?;

    let discovery: Value = http
        .get(format!(
            "{}/.well-known/openid-configuration",
            issuer.as_str().trim_end_matches('/')
        ))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let endpoint = |key: &str| {
        discovery[key]
            .as_str()
            .map(str::to_owned)
            .with_context(|| format!("provider has no {key}"))
    };

    let token: Value = http
        .post(endpoint("token_endpoint")?)
        .form(&[
            ("grant_type", "client_credentials"),
            ("client_id", oidc.client_id.as_str()),
            ("client_secret", secret),
            ("scope", &format!("openid {}", config.directory.scope)),
        ])
        .send()
        .await?
        .error_for_status()
        .context("token request")?
        .json()
        .await?;
    let access = token["access_token"].as_str().context("no access token")?;

    let info: Value = http
        .get(endpoint("userinfo_endpoint")?)
        .bearer_auth(access)
        .send()
        .await?
        .error_for_status()
        .context("userinfo request")?
        .json()
        .await?;
    group_names(&info, &config.directory.claim)
}

fn group_names(info: &Value, claim: &str) -> anyhow::Result<Vec<String>> {
    let Some(list) = info[claim].as_array() else {
        bail!("userinfo has no list {claim}");
    };
    Ok(list
        .iter()
        .filter_map(Value::as_str)
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(str::to_owned)
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_names_and_rejects_a_missing_claim() {
        let info = json!({ "directory_groups": ["Familie", " ", "grp-admin", 3] });
        assert_eq!(
            group_names(&info, "directory_groups").unwrap(),
            ["Familie", "grp-admin"]
        );
        assert!(group_names(&json!({ "sub": "x" }), "directory_groups").is_err());
    }
}
