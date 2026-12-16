//! The host models registered with the provider: how to load a stored `{type, id}` to read its
//! approval weight, its approval fingerprint, or whether it still exists.

use std::collections::BTreeMap;
use std::pin::Pin;
use std::sync::{Arc, RwLock};

use package_toolkit_for_rust_laravel::database;
use package_toolkit_for_rust_laravel::reference::ModelRef;

use crate::error::ApprovalsError;
use crate::support::keys::{HostKey, key_of};
use crate::traits::{GivesApprovals, HasApprovals};

type Boxed<T> = Pin<Box<dyn Future<Output = laravel::Result<T>> + Send>>;
type WeightFn = fn(HostKey, Option<ModelRef>) -> Boxed<Option<i64>>;
type FingerprintFn = fn(HostKey) -> Boxed<Option<String>>;
type ExistsFn = fn(HostKey) -> Boxed<bool>;

#[derive(Clone, Copy, Default)]
struct Entry {
    weight: Option<WeightFn>,
    fingerprint: Option<FingerprintFn>,
    exists: Option<ExistsFn>,
}

/// The registry, one entry per morph type.
#[derive(Default)]
pub struct HostModels {
    entries: RwLock<BTreeMap<String, Entry>>,
}

impl std::fmt::Debug for HostModels {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let names: Vec<String> = self
            .entries
            .read()
            .map_or_else(|_| Vec::new(), |entries| entries.keys().cloned().collect());
        formatter.debug_struct("HostModels").field("models", &names).finish()
    }
}

impl HostModels {
    fn change(&self, morph: &str, change: impl FnOnce(&mut Entry)) {
        if let Ok(mut entries) = self.entries.write() {
            change(entries.entry(morph.to_owned()).or_default());
        }
    }

    fn entry(&self, morph: &str) -> Option<Entry> {
        self.entries.read().ok().and_then(|entries| entries.get(morph).copied())
    }

    /// Registers an approver type: its weight and its existence.
    pub(crate) fn approver<M: GivesApprovals>(&self) {
        self.change(M::META.morph, |entry| {
            entry.weight = Some(weight_of::<M>);
            entry.exists = Some(exists::<M>);
        });
    }

    /// Registers an approvable type: its fingerprint.
    pub(crate) fn approvable<M: HasApprovals>(&self) {
        self.change(M::META.morph, |entry| entry.fingerprint = Some(fingerprint_of::<M>));
    }

    /// The weight `actor` carries on `approvable`: its `approval_weight` (at least 0), else 1.
    pub(crate) async fn weight(&self, actor: &ModelRef, approvable: Option<&ModelRef>) -> Result<i64, ApprovalsError> {
        let Some(load) = self.entry(&actor.kind).and_then(|entry| entry.weight) else {
            return Ok(1);
        };
        Ok(load(key_of(actor)?, approvable.cloned()).await?.unwrap_or(1).max(0))
    }

    /// The fingerprint `subject` provides now, read from a fresh copy; `None` when it provides
    /// none (or its type isn't registered).
    pub(crate) async fn fingerprint(&self, subject: &ModelRef) -> Result<Option<String>, ApprovalsError> {
        let Some(load) = self.entry(&subject.kind).and_then(|entry| entry.fingerprint) else {
            return Ok(None);
        };
        Ok(load(key_of(subject)?).await?)
    }

    /// Whether the approver still exists (a trashed one doesn't). An unregistered type can't be
    /// loaded, so it counts as existing.
    pub(crate) async fn exists(&self, approver: &ModelRef) -> Result<bool, ApprovalsError> {
        let Some(load) = self.entry(&approver.kind).and_then(|entry| entry.exists) else {
            return Ok(true);
        };
        let Ok(id) = key_of(approver) else {
            return Ok(false);
        };
        Ok(load(id).await?)
    }
}

/// An approver as stored now, through its own query: a trashed one ([`SoftDeletable`](crate::SoftDeletable)) is
/// hidden, as PHP's `SoftDeletes` scope hides it from `ApproverAvailability`.
async fn approver<M: GivesApprovals>(id: HostKey) -> laravel::Result<Option<M>> {
    database::query_without_trashed::<M>().find(id).await
}

fn weight_of<M: GivesApprovals>(id: HostKey, approvable: Option<ModelRef>) -> Boxed<Option<i64>> {
    Box::pin(async move {
        let model = approver::<M>(id).await?;
        Ok(model.map(|model| model.approval_weight(approvable.as_ref())))
    })
}

fn fingerprint_of<M: HasApprovals>(id: HostKey) -> Boxed<Option<String>> {
    Box::pin(async move {
        // PHP reads the fingerprint from `fresh()`, which skips global scopes: trashed or not.
        let model = database::query::<M>().find(id).await?;
        Ok(model.and_then(|model| model.approval_fingerprint()))
    })
}

fn exists<M: GivesApprovals>(id: HostKey) -> Boxed<bool> {
    Box::pin(async move { Ok(approver::<M>(id).await?.is_some()) })
}

/// The running application's registry (an empty one when the provider didn't run).
pub(crate) async fn host_models() -> Arc<HostModels> {
    match package_toolkit_for_rust_laravel::app::resolve::<HostModels>().await {
        Ok(models) => Arc::from(models),
        Err(_) => Arc::new(HostModels::default()),
    }
}
