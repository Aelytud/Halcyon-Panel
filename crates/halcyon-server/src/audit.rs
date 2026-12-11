use sqlx::PgPool;
use tracing::warn;
use uuid::Uuid;

/// Appends an entry to `audit_logs`. Failures are logged as warnings without aborting
/// the triggering API action.
pub async fn record_audit(
    db: &PgPool,
    actor_user_id: Option<Uuid>,
    action: &str,
    target_type: &str,
    target_id: Option<&str>,
    metadata: serde_json::Value,
) {
    if let Err(err) = sqlx::query(
        r"
        INSERT INTO audit_logs (actor_user_id, action, target_type, target_id, metadata)
        VALUES ($1, $2, $3, $4, $5)
        ",
    )
    .bind(actor_user_id)
    .bind(action)
    .bind(target_type)
    .bind(target_id)
    .bind(metadata)
    .execute(db)
    .await
    {
        warn!(action, target_type, error = %err, "failed to write audit log");
    }
}
