use package_toolkit_for_rust_laravel::reference::{ModelRef, RefKey};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::models::Approval;
use crate::support::keys;

/// One approver named on a request or stage: the morph type and key that identify it, and the
/// weight it carried when the request was opened.
///
/// Stored as `{"type": .., "id": .., "weight": ..}` in the `approvers` JSON column, the PHP
/// twin's shape.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NamedApprover {
    /// The morph type.
    #[serde(rename = "type")]
    pub kind: String,
    /// The key.
    pub id: RefKey,
    /// The weight it carries towards a quorum or weighted threshold.
    pub weight: i64,
}

impl NamedApprover {
    /// An approver of weight `weight`.
    pub fn new(kind: impl Into<String>, id: impl Into<RefKey>, weight: i64) -> Self {
        Self {
            kind: kind.into(),
            id: id.into(),
            weight,
        }
    }

    /// The approver `reference`, with the default weight of 1.
    #[must_use]
    pub fn of(reference: &ModelRef) -> Self {
        Self::new(reference.kind.clone(), reference.id.clone(), 1)
    }

    /// Its reference.
    #[must_use]
    pub fn reference(&self) -> ModelRef {
        ModelRef::new(self.kind.clone(), self.id.clone())
    }

    /// Whether `model` is this approver. Keys compare in their canonical form, so an integer key
    /// read back from JSON matches a numeric string (`"05"`, `"+5"`, `"5 "`), and the other way
    /// round: the guards see the same actor the database does.
    #[must_use]
    pub fn matches(&self, model: &ModelRef) -> bool {
        model.kind == self.kind && keys::same(&model.id, &self.id)
    }

    /// Whether `other` names the same actor (the weight aside).
    #[must_use]
    pub fn is(&self, other: &Self) -> bool {
        self.kind == other.kind && keys::same(&self.id, &other.id)
    }

    /// Whether `decision` was recorded with this approver as its actor.
    #[must_use]
    pub fn is_actor_of(&self, decision: &Approval) -> bool {
        decision.actor_type == self.kind && keys::is_stored(decision.actor_id, &self.id)
    }

    /// The stored form: one entry of an `approvers` column.
    #[must_use]
    pub fn to_payload(&self) -> Value {
        json!({ "type": self.kind, "id": self.id, "weight": self.weight })
    }

    /// Reads an `approvers` (or `excluded_approvers`) column back, skipping any entry that isn't
    /// a well-formed approver rather than failing on one bad row. A missing or non-integer
    /// weight reads as 1.
    #[must_use]
    pub fn list_from(payload: Option<&Value>) -> Vec<Self> {
        let Some(Value::Array(entries)) = payload else {
            return Vec::new();
        };
        entries
            .iter()
            .filter_map(|entry| {
                let entry = entry.as_object()?;
                let kind = entry.get("type")?.as_str()?;
                let id = match entry.get("id")? {
                    Value::Number(number) => RefKey::Int(number.as_i64()?),
                    Value::String(id) => RefKey::String(id.clone()),
                    _ => return None,
                };
                let weight = entry.get("weight").and_then(Value::as_i64).unwrap_or(1);
                Some(Self::new(kind, id, weight))
            })
            .collect()
    }

    /// Whether any of `approvers` is `model`.
    #[must_use]
    pub fn list_includes(approvers: &[Self], model: &ModelRef) -> bool {
        approvers.iter().any(|approver| approver.matches(model))
    }

    /// The column value for a named list: `NULL` when nobody was named, which leaves the round
    /// open to any approver.
    #[must_use]
    pub fn payload(named: &[Self]) -> Option<Value> {
        (!named.is_empty()).then(|| Value::Array(named.iter().map(Self::to_payload).collect()))
    }

    /// The column value for an exclusion list (`[{type, id}]`): `NULL` when nobody is excluded.
    #[must_use]
    pub fn exclusion_payload(excluded: &[Self]) -> Option<Value> {
        (!excluded.is_empty()).then(|| {
            Value::Array(
                excluded
                    .iter()
                    .map(|actor| json!({ "type": actor.kind, "id": actor.id }))
                    .collect(),
            )
        })
    }
}
