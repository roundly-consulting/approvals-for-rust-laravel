//! Resolves a named workflow preset (the PHP `WorkflowResolver`): presets defined in code win,
//! then the configured ones are validated with the PHP twin's rules.

use serde_json::{Map, Value};

use crate::config::ApprovalsConfig;
use crate::data::{WorkflowPreset, WorkflowStagePreset};
use crate::enums::ApprovalRule;
use crate::error::ApprovalsError;

/// The preset `name`.
pub(crate) fn resolve(name: &str) -> Result<WorkflowPreset, ApprovalsError> {
    let workflows = ApprovalsConfig::current().workflows;
    if let Some(preset) = workflows.defined.get(name) {
        let mut preset = preset.clone();
        name.clone_into(&mut preset.name);
        return validate_defined(preset);
    }
    let Some(config) = workflows.configured.get(name) else {
        return Err(ApprovalsError::UnknownWorkflow(name.to_owned()));
    };
    let config = as_map(config).ok_or_else(|| invalid(name, "the preset must be an array."))?;
    let expiry = optional_int(name, &config, "expiry")?;
    if expiry.is_some_and(|expiry| expiry < 1) {
        return Err(invalid(name, "[expiry] must be a positive number of seconds."));
    }
    if config.contains_key("stages") {
        return resolve_staged(name, &config, expiry);
    }
    Ok(WorkflowPreset {
        name: name.to_owned(),
        rule: rule(name, config.get("rule"))?,
        quorum: optional_int(name, &config, "quorum")?,
        required_approvers: optional_int(name, &config, "required_approvers")?,
        expiry,
        stages: Vec::new(),
        reject_on_stage_rejection: true,
    })
}

fn validate_defined(preset: WorkflowPreset) -> Result<WorkflowPreset, ApprovalsError> {
    if preset.expiry.is_some_and(|expiry| expiry < 1) {
        return Err(invalid(&preset.name, "[expiry] must be a positive number of seconds."));
    }
    for (index, stage) in preset.stages.iter().enumerate() {
        if stage.required_approvers < 1 {
            return Err(invalid(
                &preset.name,
                &format!("stage #{index} must declare a positive integer required_approvers."),
            ));
        }
    }
    Ok(preset)
}

fn resolve_staged(
    name: &str,
    config: &Map<String, Value>,
    expiry: Option<i64>,
) -> Result<WorkflowPreset, ApprovalsError> {
    let raw_stages: Vec<Value> = match config.get("stages") {
        Some(Value::Array(list)) if !list.is_empty() => list.clone(),
        Some(Value::Object(map)) if !map.is_empty() => map.values().cloned().collect(),
        _ => return Err(invalid(name, "stages must be a non-empty array.")),
    };
    let mut stages = Vec::new();
    for (index, raw) in raw_stages.iter().enumerate() {
        let raw = as_map(raw).ok_or_else(|| invalid(name, &format!("stage #{index} must be an array.")))?;
        let required = match raw.get("required_approvers") {
            Some(Value::Number(number)) => number.as_i64().filter(|required| *required >= 1),
            _ => None,
        }
        .ok_or_else(|| {
            invalid(
                name,
                &format!("stage #{index} must declare a positive integer required_approvers."),
            )
        })?;
        let stage_name = match raw.get("name") {
            value if is_unset(value) => None,
            Some(Value::String(stage_name)) => Some(stage_name.clone()),
            _ => return Err(invalid(name, &format!("stage #{index} name must be a string."))),
        };
        stages.push(WorkflowStagePreset {
            rule: rule(name, raw.get("rule"))?,
            required_approvers: required,
            quorum: optional_int(name, &raw, "quorum")?,
            name: stage_name,
        });
    }
    Ok(WorkflowPreset {
        name: name.to_owned(),
        rule: ApprovalRule::Unanimous,
        quorum: None,
        required_approvers: None,
        expiry,
        stages,
        reject_on_stage_rejection: reject_on_stage_rejection(name, config)?,
    })
}

fn reject_on_stage_rejection(name: &str, config: &Map<String, Value>) -> Result<bool, ApprovalsError> {
    let value = config.get("reject_on_stage_rejection");
    if is_unset(value) {
        return Ok(true);
    }
    // PHP's FILTER_VALIDATE_BOOL on a scalar.
    let parsed = match value {
        Some(Value::Bool(flag)) => Some(*flag),
        Some(Value::Number(number)) => match (number.as_i64(), number.as_f64()) {
            (Some(1), _) => Some(true),
            (Some(0), _) => Some(false),
            (None, Some(n)) if (n - 1.0).abs() < f64::EPSILON => Some(true),
            (None, Some(n)) if n.abs() < f64::EPSILON => Some(false),
            _ => None,
        },
        Some(Value::String(text)) => match text.trim().to_ascii_lowercase().as_str() {
            "1" | "true" | "on" | "yes" => Some(true),
            "0" | "false" | "off" | "no" => Some(false),
            _ => None,
        },
        _ => None,
    };
    parsed.ok_or_else(|| invalid(name, "[reject_on_stage_rejection] must be a boolean."))
}

fn rule(name: &str, value: Option<&Value>) -> Result<ApprovalRule, ApprovalsError> {
    if is_unset(value) {
        return Ok(ApprovalRule::Unanimous);
    }
    value
        .and_then(Value::as_str)
        .and_then(ApprovalRule::from_value)
        .ok_or_else(|| invalid(name, "an unknown rule was given."))
}

fn optional_int(name: &str, config: &Map<String, Value>, key: &str) -> Result<Option<i64>, ApprovalsError> {
    let value = config.get(key);
    if is_unset(value) {
        return Ok(None);
    }
    match value {
        Some(Value::Number(number)) if number.is_i64() => Ok(number.as_i64()),
        _ => Err(invalid(name, &format!("[{key}] must be an integer."))),
    }
}

/// PHP arrays are both lists and maps: a JSON list reads as a map keyed by position.
fn as_map(value: &Value) -> Option<Map<String, Value>> {
    match value {
        Value::Object(map) => Some(map.clone()),
        Value::Array(list) => Some(
            list.iter()
                .enumerate()
                .map(|(index, value)| (index.to_string(), value.clone()))
                .collect(),
        ),
        _ => None,
    }
}

fn is_unset(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => true,
        Some(Value::String(text)) => text.trim().is_empty(),
        Some(_) => false,
    }
}

fn invalid(name: &str, detail: &str) -> ApprovalsError {
    ApprovalsError::InvalidWorkflow {
        name: name.to_owned(),
        detail: detail.to_owned(),
    }
}
