use crate::auth::sync::ExternalIdentity;

/// Returns a local development identity ONLY when `HALCYON_AUTH_MODE=dev`.
pub fn dev_identity() -> ExternalIdentity {
    ExternalIdentity {
        authentik_uid: "dev-local-uid".to_string(),
        username: "elia".to_string(),
        email: Some("elia@localhost".to_string()),
        display_name: Some("Elia (Dev)".to_string()),
        groups: vec!["halcyon-admins".to_string(), "friends".to_string()],
    }
}
