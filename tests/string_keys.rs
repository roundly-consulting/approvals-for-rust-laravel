//! Host models keyed by UUID or ULID (`APPROVALS_KEY_TYPE=uuid|ulid`), built with the
//! `uuid-keys` / `ulid-keys` feature: `cargo test --features sqlite,uuid-keys --test string_keys`.
//! The PHP twin's `MorphKeyTypeTest`.

#![cfg(any(feature = "uuid-keys", feature = "ulid-keys"))]

use approvals_for_rust_laravel::models::{Approval, ApprovalRequest};
use approvals_for_rust_laravel::{
    ApprovalRule, ApprovalStatus, ApprovalsError, ApprovalsServiceProvider, ConfirmationRefusal, GivesApprovals,
    HasApprovals, HostKey, ModelRef, NamedApprover, OpenRequest, Recheck, RefKey, RequestConfirmation,
    RequiresApproval, SoftDeletable, approvals, host_key_type,
};
use laravel::model::{create, model, update};
use laravel::testing::prelude::*;
use laravel::time::Timestamp;

laravel::db::migrations!(fn string_migrations = "tests/string_migrations");

/// An approver keyed by UUID or ULID, with a weight and soft deletes.
#[model(table = "reviewers", morph = "reviewer")]
pub struct Reviewer {
    /// The key.
    pub id: HostKey,
    /// The name.
    #[default]
    pub name: String,
    /// The weight its decisions carry.
    #[default]
    pub weight: i64,
    /// When it was created.
    pub created_at: Option<Timestamp>,
    /// When it last changed.
    pub updated_at: Option<Timestamp>,
    /// When it was trashed.
    pub deleted_at: Option<Timestamp>,
}

impl SoftDeletable for Reviewer {
    const DELETED_AT: Option<&'static str> = Some("deleted_at");
}

impl GivesApprovals for Reviewer {
    fn approval_weight(&self, _approvable: Option<&ModelRef>) -> i64 {
        self.weight
    }
}

/// An approvable keyed by UUID or ULID, with a version fingerprint.
#[model(table = "releases", morph = "release")]
pub struct Release {
    /// The key.
    pub id: HostKey,
    /// The title.
    #[default]
    pub title: String,
    /// The version approvers judge.
    pub version: Option<String>,
    /// When it was created.
    pub created_at: Option<Timestamp>,
    /// When it last changed.
    pub updated_at: Option<Timestamp>,
}

impl HasApprovals for Release {
    fn approval_fingerprint(&self) -> Option<String> {
        self.version.clone()
    }
}

impl RequiresApproval for Release {}

/// A delegation scope keyed by UUID or ULID.
#[model(table = "squads", morph = "squad")]
pub struct Squad {
    /// The key.
    pub id: HostKey,
    /// The name.
    #[default]
    pub name: String,
    /// When it was created.
    pub created_at: Option<Timestamp>,
    /// When it last changed.
    pub updated_at: Option<Timestamp>,
}

fn new_key() -> HostKey {
    #[cfg(feature = "uuid-keys")]
    {
        laravel::str::uuid7()
    }
    #[cfg(feature = "ulid-keys")]
    {
        laravel::str::ulid()
    }
}

/// The other spelling of a key: upper case, refused for a UUID and accepted for a ULID (stored lower
/// case, as PHP's `HasUlids` writes it; upper case is how `Ulid` prints it).
fn respelled(id: HostKey) -> String {
    id.to_string().to_uppercase()
}

fn configure(key_type: &str) -> laravel::foundation::ApplicationBuilder {
    let connection = std::env::var("DB_CONNECTION").unwrap_or_else(|_| "sqlite".to_owned());
    let url = std::env::var("DATABASE_URL").unwrap_or_else(|_| "sqlite::memory:".to_owned());
    testing_for_rust_laravel::app::configure(
        env!("CARGO_MANIFEST_DIR"),
        ApprovalsServiceProvider::new()
            .approver::<Reviewer>()
            .approvable::<Release>(),
    )
    .with_envs([
        ("DB_CONNECTION".to_owned(), connection),
        ("DATABASE_URL".to_owned(), url),
        ("APPROVALS_KEY_TYPE".to_owned(), key_type.to_owned()),
    ])
    .with_migrations(string_migrations())
    .refresh_database()
}

fn keyed() -> Application {
    configure(host_key_type()).create()
}

fn refs<M: laravel::model::Model<Key = HostKey>>(model: &M) -> ModelRef {
    ModelRef::new(M::META.morph, *M::META.key.get(model))
}

async fn reviewer(name: &str, weight: i64) -> laravel::Result<Reviewer> {
    create!(Reviewer {
        id: new_key(),
        name: name,
        weight: weight
    })
    .await
}

async fn release(version: Option<&str>) -> laravel::Result<Release> {
    create!(Release {
        id: new_key(),
        version: version.map(str::to_owned)
    })
    .await
}

#[laravel::test(app = keyed)]
async fn a_round_on_string_keyed_models_records_its_decisions(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let (lead, second) = (reviewer("lead", 2).await?, reviewer("second", 1).await?);
    let shipped = release(Some("v1")).await?;
    let subject = refs(&shipped);
    assert!(matches!(subject.id, RefKey::String(_)));

    let opened = shipped
        .request_approval(vec![refs(&lead), refs(&second)], ApprovalRule::Weighted, Some(2))
        .await?;
    assert_eq!(opened.subject(), Some(subject.clone()));
    // The weights were read back from the string-keyed approvers.
    let weights: Vec<i64> = opened.named_approvers().iter().map(|named| named.weight).collect();
    assert_eq!(weights, vec![2, 1]);
    assert!(opened.has_named_approver(&refs(&lead)).await?);

    let approval = lead.approve(&subject, None).await?;
    assert_eq!(approval.actor(), refs(&lead));
    assert_eq!(approval.approvable(), subject);
    assert_eq!(approval.approval_request_id, Some(opened.id));
    assert!(shipped.is_approved().await?);
    assert!(lead.has_approved(&subject).await?);
    assert!(shipped.is_approved_by(&refs(&lead)).await?);
    assert_eq!(shipped.approval_count().await?, 1);
    assert_eq!(lead.given_approvals().await?.len(), 1);
    let stored = Approval::query()
        .find(approval.id)
        .await?
        .unwrap_or_else(|| panic!("stored"));
    assert_eq!(stored.actor(), refs(&lead));
    let round = ApprovalRequest::query()
        .find(opened.id)
        .await?
        .unwrap_or_else(|| panic!("stored"));
    assert_eq!(round.status, ApprovalStatus::Approved);
    assert_eq!(approvals().await?.requests_of(&subject).await?.len(), 1);
    Ok(())
}

#[laravel::test(app = keyed)]
async fn delegations_fingerprints_and_rechecks_follow_string_keys(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let (boss, deputy) = (reviewer("boss", 1).await?, reviewer("deputy", 1).await?);
    let squad = create!(Squad { id: new_key() }).await?;
    let delegation = boss
        .delegate_approvals_to(&refs(&deputy), None, None, Some(&refs(&squad)))
        .await?;
    assert_eq!(delegation.delegator(), refs(&boss));
    assert_eq!(delegation.delegate(), refs(&deputy));
    assert_eq!(delegation.scope(), Some(refs(&squad)));
    assert!(delegation.counts_within(Some(&refs(&squad))));
    let api = approvals().await?;
    assert!(
        api.delegation_for(&refs(&deputy), None, Some(&refs(&squad)))
            .await?
            .is_some()
    );
    assert_eq!(api.active_delegations(&refs(&boss), None, None).await?.len(), 1);
    assert_eq!(boss.revoke_approval_delegation(Some(&refs(&deputy))).await?, 1);

    // The fingerprint is read back from the string-keyed approvable.
    let mut shipped = release(Some("v1")).await?;
    shipped
        .request_approval(vec![refs(&boss), refs(&deputy)], ApprovalRule::Unanimous, None)
        .await?;
    update!(shipped {
        version: Some("v2".to_owned())
    })
    .await?;
    assert!(api.subject_changed(&refs(&shipped)).await?);

    // A trashed approver is found gone by its string key.
    let mut gone = deputy;
    update!(gone {
        deleted_at: Some(Timestamp::now())
    })
    .await?;
    let verdict = api
        .recheck_threshold(Recheck::new(refs(&shipped)))
        .await?
        .unwrap_or_else(|| panic!("a verdict"));
    assert!(!verdict.reachable);
    assert_eq!(verdict.unavailable, vec![NamedApprover::new("reviewer", gone.id, 1)]);
    Ok(())
}

#[laravel::test(app = keyed)]
async fn confirmations_name_their_person_by_string_key(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let (person, stranger) = (reviewer("ada", 1).await?, reviewer("eve", 1).await?);
    let shipped = release(None).await?;
    let api = approvals().await?;
    let confirmation = api
        .request_confirmation(RequestConfirmation::new(refs(&shipped), refs(&person), "tool-hash"))
        .await?;
    assert_eq!(confirmation.person(), refs(&person));
    assert_eq!(confirmation.subject(), refs(&shipped));
    let pending: Vec<i64> = api
        .pending_confirmations_for(&refs(&person))
        .await?
        .into_iter()
        .map(|confirmation| confirmation.id)
        .collect();
    assert_eq!(pending, vec![confirmation.id]);
    assert!(api.pending_confirmations_for(&refs(&stranger)).await?.is_empty());
    assert_eq!(api.confirmations_for(&refs(&shipped)).await?.len(), 1);
    let refused = api.confirm(&confirmation, &refs(&stranger), "tool-hash").await;
    assert_eq!(
        refused.err().and_then(|error| error.refusal()),
        Some(ConfirmationRefusal::NotThePerson)
    );
    let confirmed = api.confirm(&confirmation, &refs(&person), "tool-hash").await?;
    assert_eq!(confirmed.person_id, person.id);
    Ok(())
}

#[laravel::test(app = keyed)]
async fn a_key_this_build_does_not_store_is_refused(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let lead = reviewer("lead", 1).await?;
    let shipped = release(None).await?;
    let api = approvals().await?;

    // An integer key, or a mixed-case spelling, never names a row: refused, not a panic.
    let mixed = {
        let id = lead.id.to_string();
        let (head, tail) = id.split_at(13);
        format!("{}{}", head.to_lowercase(), tail.to_uppercase())
    };
    for actor in [ModelRef::new("reviewer", 5_i64), ModelRef::new("reviewer", mixed)] {
        let error = api
            .approve(approvals_for_rust_laravel::Approve::new(refs(&shipped), actor.clone()))
            .await
            .unwrap_err();
        assert!(matches!(error, ApprovalsError::UnsupportedKey(_)), "{error:?}");
        let expected = if host_key_type() == "uuid" { "UUID" } else { "ULID" };
        assert!(
            error.to_string().starts_with(&format!("Only {expected} model keys")),
            "{error}"
        );
        assert!(api.approvals_by(&actor).await?.is_empty());
        let opened = api.open_request(OpenRequest::new(refs(&shipped)).from([actor])).await;
        assert!(matches!(opened, Err(ApprovalsError::UnsupportedKey(_))), "{opened:?}");
    }
    assert_eq!(Approval::query().count().await?, 0);

    // The other spelling: an upper-case ULID is the same approver; an upper-case UUID
    // is refused.
    let respelled = ModelRef::new("reviewer", respelled(lead.id));
    let request = shipped
        .request_approval(vec![refs(&lead)], ApprovalRule::Unanimous, None)
        .await?;
    let decided = api
        .approve(approvals_for_rust_laravel::Approve::new(
            refs(&shipped),
            respelled.clone(),
        ))
        .await;
    if host_key_type() == "ulid" {
        let decided = decided?;
        assert_eq!(decided.actor(), refs(&lead));
        assert_eq!(decided.approval_request_id, Some(request.id));
        assert!(api.is_approved_by(&refs(&shipped), &respelled).await?);
    } else {
        assert!(matches!(decided, Err(ApprovalsError::UnsupportedKey(_))), "{decided:?}");
    }
    Ok(())
}

#[laravel::test(app = keyed)]
async fn factories_build_string_keyed_rows(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let made = Approval::factory().create().await?;
    assert!(matches!(made.actor().id, RefKey::String(_)));
    assert!(matches!(made.approvable().id, RefKey::String(_)));
    Ok(())
}

#[laravel::test]
async fn a_key_type_other_than_the_build_stores_stops_the_boot() {
    for key_type in ["bigint", "", if host_key_type() == "uuid" { "ulid" } else { "uuid" }] {
        let error = configure(key_type)
            .create()
            .boot()
            .await
            .err()
            .map_or_default(|error| error.to_string());
        assert!(error.contains("APPROVALS_KEY_TYPE"), "{key_type}: {error}");
        assert!(error.contains(host_key_type()), "{key_type}: {error}");
    }
    // PHP's spellings of the build's own type boot.
    configure(&format!(" {} ", host_key_type().to_uppercase()))
        .create()
        .boot()
        .await
        .unwrap_or_else(|error| panic!("{error}"));
}

/// The fake matches a key in either spelling the real API accepts: a ULID written upper case (as
/// `Ulid` prints it) is the lower-case one `ModelRef::of` gives.
#[cfg(feature = "ulid-keys")]
#[laravel::test(app = keyed)]
async fn the_fake_matches_a_ulid_in_either_case(app: Application) -> laravel::Result<()> {
    use std::sync::Arc;
    let fake = Arc::new(approvals_for_rust_laravel::ApprovalsFake::default());
    app.swap_as(fake.clone() as Arc<dyn approvals_for_rust_laravel::ApprovalsApi>);
    let (lead, shipped) = (reviewer("lead", 1).await?, release(None).await?);
    approvals()
        .await?
        .approve(approvals_for_rust_laravel::Approve::new(
            ModelRef::new("release", respelled(shipped.id)),
            ModelRef::new("reviewer", respelled(lead.id)),
        ))
        .await?;
    fake.assert_approved(&refs(&shipped), Some(&refs(&lead)));
    Ok(())
}

/// Q28: ULID host keys are bound and stored lower case, as PHP's `HasUlids` writes them, so rows the
/// PHP twin wrote match however the caller spells the key.
#[cfg(feature = "ulid-keys")]
#[laravel::test(app = keyed)]
async fn ulid_host_keys_are_stored_and_matched_lower_case(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let (lead, shipped) = (reviewer("lead", 1).await?, release(None).await?);
    let upper = |kind: &str, id: HostKey| ModelRef::new(kind.to_owned(), id.to_string().to_uppercase());
    approvals()
        .await?
        .approve(approvals_for_rust_laravel::Approve::new(
            upper("release", shipped.id),
            upper("reviewer", lead.id),
        ))
        .await?;
    let actors: Vec<String> = laravel::db::table("approvals")
        .select(["actor_id"])
        .pluck("actor_id")
        .await?;
    let approvables: Vec<String> = laravel::db::table("approvals")
        .select(["approvable_id"])
        .pluck("approvable_id")
        .await?;
    assert_eq!(actors, vec![lead.id.to_string().to_lowercase()]);
    assert_eq!(approvables, vec![shipped.id.to_string().to_lowercase()]);
    let lower = |kind: &str, id: HostKey| ModelRef::new(kind.to_owned(), id.to_string().to_lowercase());
    assert!(
        approvals()
            .await?
            .is_approved_by(&lower("release", shipped.id), &lower("reviewer", lead.id))
            .await?
    );
    Ok(())
}
