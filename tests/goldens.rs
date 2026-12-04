//! The PHP twin's contract fixtures: stored payloads, slot keys, the rule evaluation and the
//! progress ratio.

use approvals_for_rust_laravel::support::rules;
use approvals_for_rust_laravel::{ApprovalProgress, ApprovalRule, ApprovalStatus, DecisionTally, NamedApprover};
use package_toolkit_for_rust_laravel::reference::{ModelRef, RefKey};
use serde_json::{Value, json};

const DIR: &str = env!("CARGO_MANIFEST_DIR");

fn golden(name: &str) -> Value {
    testing_for_rust_laravel::goldens::json(DIR, &format!("contract/{name}"))
}

fn named() -> Vec<NamedApprover> {
    vec![
        NamedApprover::new("user", 7, 1),
        NamedApprover::new("user", 12, 3),
        NamedApprover::new("team", "a1b2", 0),
    ]
}

#[test]
fn the_stored_payloads_match_the_php_twin() {
    let golden = golden("stored-payloads.json");
    let named = named();
    assert_eq!(
        serde_json::to_value(&named).ok(),
        Some(golden["approvers"]["named"].clone())
    );
    assert_eq!(
        NamedApprover::payload(&named),
        Some(golden["approvers"]["payload"].clone())
    );
    assert_eq!(NamedApprover::payload(&[]), None);
    assert!(golden["approvers"]["empty_payload"].is_null());

    let excluded = vec![NamedApprover::new("user", 7, 1), NamedApprover::new("member", "9", 1)];
    assert_eq!(
        NamedApprover::exclusion_payload(&excluded),
        Some(golden["excluded_approvers"]["payload"].clone())
    );
    assert_eq!(NamedApprover::exclusion_payload(&[]), None);

    let read = NamedApprover::list_from(Some(&golden["read_back"]["stored"]));
    assert_eq!(
        serde_json::to_value(&read).ok(),
        Some(golden["read_back"]["approvers"].clone())
    );
    assert_eq!(NamedApprover::list_from(None), vec![]);
    assert_eq!(NamedApprover::list_from(Some(&json!("not a list"))), vec![]);
}

#[test]
fn the_slot_keys_match_the_php_twin() {
    for vector in golden("stored-payloads.json")["decision_scope"]
        .as_array()
        .into_iter()
        .flatten()
    {
        let key = approvals_for_rust_laravel::support::scope_key(vector["request"].as_i64(), vector["stage"].as_i64());
        assert_eq!(Some(key.as_str()), vector["key"].as_str(), "{vector}");
    }
}

fn int(value: &Value) -> Option<i64> {
    value.as_i64()
}

#[test]
fn the_rule_evaluation_matches_the_php_twin() {
    let golden = golden("rule-evaluation.json");
    let vectors = golden["vectors"].as_array().cloned().unwrap_or_default();
    assert!(vectors.len() > 1000);
    for vector in vectors {
        let rule = ApprovalRule::from_value(vector[0].as_str().unwrap_or_default()).expect("a rule");
        let tally = DecisionTally {
            approved_count: int(&vector[1]).unwrap_or_default(),
            rejected_count: int(&vector[2]).unwrap_or_default(),
            approved_weight: int(&vector[3]).unwrap_or_default(),
            rejected_weight: int(&vector[4]).unwrap_or_default(),
            required: int(&vector[5]).unwrap_or_default(),
            quorum: int(&vector[6]),
            outstanding_count: int(&vector[7]).unwrap_or_default(),
            outstanding_weight: int(&vector[8]),
        };
        let outcome = rules::evaluate(rule, &tally).map(ApprovalStatus::as_str);
        assert_eq!(outcome, vector[9].as_str(), "{vector}");
    }
}

#[test]
fn the_progress_ratio_matches_the_php_twin() {
    for vector in golden("progress.json")["vectors"]
        .as_array()
        .cloned()
        .unwrap_or_default()
    {
        let status = match vector["status"].as_str() {
            Some("approved") => ApprovalStatus::Approved,
            _ => ApprovalStatus::Pending,
        };
        let progress = ApprovalProgress {
            status,
            approved: int(&vector["approved"]).unwrap_or_default(),
            rejected: 0,
            required: int(&vector["required"]).unwrap_or_default(),
            threshold: int(&vector["threshold"]),
            current_stage: None,
            total_stages: int(&vector["total_stages"]).unwrap_or_default(),
            cleared_stages: int(&vector["cleared_stages"]).unwrap_or_default(),
        };
        let ratio = (progress.ratio() * 1_000_000.0).round() / 1_000_000.0;
        let expected = vector["ratio"].as_f64().unwrap_or(-1.0);
        assert!((ratio - expected).abs() < 1e-9, "{vector}: {ratio}");
        assert_eq!(Some(progress.percentage()), int(&vector["percentage"]), "{vector}");
    }
}

#[test]
fn a_named_approver_matches_keys_as_text() {
    let approver = NamedApprover::new("user", "2", 1);
    assert!(approver.matches(&ModelRef::new("user", 2)));
    assert!(approver.matches(&ModelRef::new("user", RefKey::String("2".into()))));
    assert!(!approver.matches(&ModelRef::new("team", 2)));
    assert_eq!(approver.reference(), ModelRef::new("user", "2"));
    assert_eq!(NamedApprover::of(&ModelRef::new("user", 2)).weight, 1);
}
