use laravel::db::Condition;
use laravel::model::{Faker, IntoCreate, create, factory, model, update};
use laravel::time::Timestamp;
use package_toolkit_for_rust_laravel::reference::ModelRef;
use subtle::ConstantTimeEq;

use crate::enums::ConfirmationStatus;
use crate::error::ApprovalsError;
use crate::events::ApprovalConfirmationExpired;
use crate::support::keys::{self, key_of, reference};
use crate::support::time;

/// The stored payload hash of a confirmation. Its `Debug` is redacted, so the model, the
/// confirmation events and any log line that prints them never carry it; read it with
/// [`as_str`](Self::as_str), and compare with [`ApprovalConfirmation::matches_payload`].
#[derive(Clone, Default, PartialEq, Eq, laravel::Newtype)]
pub struct PayloadHash(String);

impl PayloadHash {
    /// The hash.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for PayloadHash {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("PayloadHash(<redacted>)")
    }
}

impl std::ops::Deref for PayloadHash {
    type Target = str;

    fn deref(&self) -> &str {
        &self.0
    }
}

impl From<String> for PayloadHash {
    fn from(hash: String) -> Self {
        Self(hash)
    }
}

impl From<&str> for PayloadHash {
    fn from(hash: &str) -> Self {
        Self(hash.to_owned())
    }
}

impl PartialEq<str> for PayloadHash {
    fn eq(&self, other: &str) -> bool {
        self.0 == other
    }
}

impl PartialEq<&str> for PayloadHash {
    fn eq(&self, other: &&str) -> bool {
        self.0 == *other
    }
}

/// A single-use confirmation (`approval_confirmations`): one person confirms one exact action
/// (its payload hash) on a subject, once. The hash never serializes.
#[model(table = "approval_confirmations", morph = "approval_confirmation")]
pub struct ApprovalConfirmation {
    /// The key.
    pub id: i64,
    /// The subject's morph type.
    pub subject_type: String,
    /// The subject's key.
    pub subject_id: i64,
    /// The person's morph type.
    pub person_type: String,
    /// The person's key.
    pub person_id: i64,
    /// The hash of the exact action.
    #[serde(skip)]
    pub payload_hash: PayloadHash,
    /// Its status.
    #[default]
    pub status: ConfirmationStatus,
    /// The decline reason.
    pub reason: Option<String>,
    /// When it lapses.
    pub expires_at: Option<Timestamp>,
    /// When it was answered (or lapsed).
    pub resolved_at: Option<Timestamp>,
    /// Created.
    pub created_at: Option<Timestamp>,
    /// Updated.
    pub updated_at: Option<Timestamp>,
}

fn none() -> Condition {
    laravel::db::any(Vec::<Condition>::new())
}

impl ApprovalConfirmation {
    /// Confirmations still open at `at`.
    #[must_use]
    pub fn pending_at(at: Timestamp) -> Condition {
        Self::status.eq(ConfirmationStatus::Pending) & (Self::expires_at.is_null() | Self::expires_at.gt(Some(at)))
    }

    /// Confirmations open at `at` and addressed to `person`.
    #[must_use]
    pub fn pending_for(person: &ModelRef, at: Timestamp) -> Condition {
        let addressed = key_of(person).map_or_else(
            |_| none(),
            |id| Self::person_type.eq(person.kind.as_str()) & Self::person_id.eq(id),
        );
        addressed & Self::pending_at(at)
    }

    /// Confirmations about `subject`.
    #[must_use]
    pub fn for_subject(subject: &ModelRef) -> Condition {
        key_of(subject).map_or_else(
            |_| none(),
            |id| Self::subject_type.eq(subject.kind.as_str()) & Self::subject_id.eq(id),
        )
    }

    /// Pending confirmations past their expiry at `at`.
    #[must_use]
    pub fn overdue_at(at: Timestamp) -> Condition {
        Self::status.eq(ConfirmationStatus::Pending) & Self::expires_at.is_not_null() & Self::expires_at.le(Some(at))
    }

    /// The subject.
    #[must_use]
    pub fn subject(&self) -> ModelRef {
        reference(&self.subject_type, self.subject_id)
    }

    /// The person.
    #[must_use]
    pub fn person(&self) -> ModelRef {
        reference(&self.person_type, self.person_id)
    }

    /// Whether it is pending past its expiry at `at`.
    #[must_use]
    pub fn is_overdue_at(&self, at: Timestamp) -> bool {
        self.status == ConfirmationStatus::Pending && self.expires_at.is_some_and(|expires| expires <= at)
    }

    /// Whether it is pending past its expiry now.
    #[must_use]
    pub fn is_overdue(&self) -> bool {
        self.is_overdue_at(time::now())
    }

    /// Whether it has expired (or is overdue).
    #[must_use]
    pub fn is_expired(&self) -> bool {
        self.status == ConfirmationStatus::Expired || self.is_overdue()
    }

    /// Whether it can still be answered.
    #[must_use]
    pub fn is_pending(&self) -> bool {
        self.status == ConfirmationStatus::Pending && !self.is_overdue()
    }

    /// Its status as it reads now: expired once overdue.
    #[must_use]
    pub fn effective_status(&self) -> ConfirmationStatus {
        if self.is_overdue() {
            ConfirmationStatus::Expired
        } else {
            self.status
        }
    }

    /// Whether `person` is the one it is addressed to.
    #[must_use]
    pub fn is_addressed_to(&self, person: &ModelRef) -> bool {
        self.person_type == person.kind && keys::is_stored(self.person_id, &person.id)
    }

    /// Whether it is about `subject`.
    #[must_use]
    pub fn is_for(&self, subject: &ModelRef) -> bool {
        self.subject_type == subject.kind && keys::is_stored(self.subject_id, &subject.id)
    }

    /// Whether `hash` is its payload hash, compared in constant time.
    #[must_use]
    pub fn matches_payload(&self, hash: &str) -> bool {
        self.payload_hash.len() == hash.len() && bool::from(self.payload_hash.as_bytes().ct_eq(hash.as_bytes()))
    }

    /// Moves it from pending to `outcome` with one conditional update (an expiry only once it
    /// is overdue, an answer only while it is not) and reads it back.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn claim(
        &mut self,
        outcome: ConfirmationStatus,
        reason: Option<String>,
        at: Option<Timestamp>,
    ) -> Result<bool, ApprovalsError> {
        let at = at.unwrap_or_else(time::now);
        let window = if outcome == ConfirmationStatus::Expired {
            Self::expires_at.is_not_null() & Self::expires_at.le(Some(at))
        } else {
            Self::expires_at.is_null() | Self::expires_at.gt(Some(at))
        };
        let query = ApprovalConfirmation::query()
            .filter(ApprovalConfirmation::id.eq(self.id))
            .filter(ApprovalConfirmation::status.eq(ConfirmationStatus::Pending))
            .filter(window);
        let claimed = match reason {
            Some(reason) => {
                update!(query {
                    status: outcome,
                    resolved_at: Some(at),
                    reason: Some(reason)
                })
                .await?
            }
            None => {
                update!(query {
                    status: outcome,
                    resolved_at: Some(at)
                })
                .await?
            }
        };
        self.refresh().await?;
        Ok(claimed == 1)
    }

    /// Lapses it when it is overdue at `at` (now when `None`), announcing
    /// `ApprovalConfirmationExpired`.
    ///
    /// # Errors
    ///
    /// A database error, or a listener's.
    pub async fn lapse_if_overdue(&mut self, at: Option<Timestamp>) -> Result<bool, ApprovalsError> {
        let at = at.unwrap_or_else(time::now);
        if !self.is_overdue_at(at) || !self.claim(ConfirmationStatus::Expired, None, Some(at)).await? {
            return Ok(false);
        }
        ApprovalConfirmationExpired {
            confirmation: self.clone(),
        }
        .dispatch()
        .await?;
        Ok(true)
    }
}

/// Builds confirmations: a pending one, due in 15 minutes.
#[factory(ApprovalConfirmation)]
pub struct ApprovalConfirmationFactory;

impl ApprovalConfirmationFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<ApprovalConfirmation> {
        create!(ApprovalConfirmation {
            subject_type: "post",
            subject_id: fake.number(1_i64..=1_000_000),
            person_type: "user",
            person_id: fake.number(1_i64..=1_000_000),
            payload_hash: PayloadHash::from(fake.alphanumeric(64)),
            status: ConfirmationStatus::Pending,
            expires_at: Some(time::plus_seconds(time::now(), 900)),
        })
    }
}
