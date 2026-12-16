//! The README's usage example, run as written.

// Integer host keys; `tests/string_keys.rs` covers the `uuid-keys` / `ulid-keys` builds.
#![cfg(not(any(feature = "uuid-keys", feature = "ulid-keys")))]

mod common;

use approvals_for_rust_laravel::{
    ApprovalStatus, ApprovalsError, ApprovalsServiceProvider, Approve, GivesApprovals, HasApprovals, ModelRef,
    OpenRequest, RequiresApproval, SoftDeletable, approvals,
};
use laravel::model::{create, model};
use laravel::testing::prelude::*;
use laravel::time::Timestamp;

#[model(table = "users", morph = "readme_user")]
struct User {
    id: i64,
    #[default]
    name: String,
    #[default]
    weight: i64,
    created_at: Option<Timestamp>,
    updated_at: Option<Timestamp>,
    deleted_at: Option<Timestamp>,
}

#[model(table = "posts", morph = "invoice")]
struct Invoice {
    id: i64,
    #[default]
    title: String,
    version: Option<String>,
    created_at: Option<Timestamp>,
    updated_at: Option<Timestamp>,
}

impl GivesApprovals for User {}
impl SoftDeletable for User {} // or `const DELETED_AT: Option<&'static str> = Some("deleted_at");`
impl HasApprovals for Invoice {}
impl RequiresApproval for Invoice {}

fn create() -> Application {
    common::configure_with(
        ApprovalsServiceProvider::new()
            .approver::<User>()
            .approvable::<Invoice>(),
    )
    .create()
}

#[rustfmt::skip]
#[laravel::test(app = create)]
async fn the_readme_example_works(_app: Application) -> laravel::Result<()> {
    let (lead, qa, pm, intern) = (
        create!(User { name: "lead" }).await?,
        create!(User { name: "qa" }).await?,
        create!(User { name: "pm" }).await?,
        create!(User { name: "intern" }).await?,
    );
    let invoice = create!(Invoice { title: "INV-1" }).await?;

    let invoice_ref = ModelRef::of(&invoice);
    approvals().await?
        .open_request(OpenRequest::new(invoice_ref.clone()).from([ModelRef::of(&lead), ModelRef::of(&qa), ModelRef::of(&pm)]).quorum(2))
        .await?;

    lead.approve(&invoice_ref, None).await?;
    assert_eq!(invoice.current_approval_status().await?, ApprovalStatus::Pending);

    assert!(matches!(intern.approve(&invoice_ref, None).await, Err(ApprovalsError::NotAnApprover { .. })));

    approvals().await?.approve(Approve::new(invoice_ref, ModelRef::of(&qa)).because("Totals check out")).await?;
    assert_eq!(invoice.current_approval_status().await?, ApprovalStatus::Approved);
    assert!(invoice.is_approved().await?);
    Ok(())
}

#[tokio::test]
async fn outside_an_application_the_api_is_an_error_not_a_panic() {
    use approvals_for_rust_laravel::{ApprovalsApi, ApprovalsManager};

    assert!(approvals().await.is_err());
    let error = ApprovalsManager
        .status(&ModelRef::new("invoice", 1))
        .await
        .err()
        .unwrap_or_else(|| panic!("read a status"));
    assert!(
        error.to_string().contains("needs a running Laravel Rust application"),
        "{error}"
    );
}
