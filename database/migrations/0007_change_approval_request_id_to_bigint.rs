//! The PHP twin's fix for a PostgreSQL `uuid` `approval_request_id` written by uuid-keyed
//! installs. The Rust twin only creates integer keys (`APPROVALS_KEY_TYPE=bigint`), so there is
//! nothing to change: the file keeps the migration order identical to the PHP twin's.

use laravel::db::AnyTransaction;

#[allow(clippy::unused_async)] // the migration signature is async
pub async fn migrate(_tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    Ok(())
}
