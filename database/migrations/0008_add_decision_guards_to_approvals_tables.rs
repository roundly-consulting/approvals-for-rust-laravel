//! The guards a round keeps: the actors it excludes and the subject version it opened on.

use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("approval_requests", |table| {
            table.json("excluded_approvers").nullable();
            table.string("subject_fingerprint").nullable();
        })
        .await?;
    tx.schema()
        .alter("approvals", |table| {
            table.string("subject_fingerprint").nullable();
        })
        .await
}
