//! The package settings (`APPROVALS_*`), the PHP twin's `config/approvals.php`.

use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use laravel::config::Section;
use serde_json::Value;

use crate::data::WorkflowPreset;
use crate::enums::FingerprintMode;

/// The package's settings, read from the environment.
///
/// The PHP twin's four env variables keep their names. Settings PHP keeps in the config file
/// without an env variable read `APPROVALS_<KEY>` here; hosts may also set them in code with
/// `config.section_mut::<ApprovalsConfig>()` (workflow presets with
/// [`Workflows::define`]).
#[derive(Clone, Debug, Section)]
pub struct ApprovalsConfig {
    /// Run the package migrations (`APPROVALS_RUN_MIGRATIONS`); off when the host copies them.
    #[env("APPROVALS_RUN_MIGRATIONS", default = true)]
    pub run_migrations: bool,

    /// The key type of the host morph columns (`APPROVALS_KEY_TYPE`): `bigint`, `uuid` or `ulid`
    /// (case-insensitive; blank is `bigint`). It must be the type this build stores
    /// ([`host_key_type`](crate::host_key_type)): `uuid` and `ulid` need the `uuid-keys` /
    /// `ulid-keys` feature.
    #[env("APPROVALS_KEY_TYPE", default = "bigint")]
    pub key_type: String,

    /// Check the [`DecisionGate`](crate::DecisionGate) before every decision
    /// (`APPROVALS_AUTHORIZATION`; `true`, `1`, `yes` and `on` turn it on).
    #[env("APPROVALS_AUTHORIZATION", default = "false")]
    pub authorization: Flag,

    /// The ability the gate is asked about (`APPROVALS_AUTHORIZATION_ABILITY`).
    #[env("APPROVALS_AUTHORIZATION_ABILITY", default = "decide-approval")]
    pub authorization_ability: Ability,

    /// What a decision on a changed subject does (`APPROVALS_FINGERPRINT_ON_CHANGE`:
    /// `ignore`, `refuse` or `void`).
    #[env("APPROVALS_FINGERPRINT_ON_CHANGE", default = "ignore")]
    pub fingerprint_on_change: FingerprintMode,

    /// How long an approval given without an expiry stays valid, in seconds
    /// (`APPROVALS_EXPIRY_DEFAULT`; unset = for good).
    #[env("APPROVALS_EXPIRY_DEFAULT", default = "")]
    pub expiry_default: Lifetime,

    /// How long a confirmation asked for without an expiry stays open, in seconds
    /// (`APPROVALS_CONFIRMATION_EXPIRY`, 900 by default; blank = never expires).
    #[env("APPROVALS_CONFIRMATION_EXPIRY", default = "900")]
    pub confirmation_expiry: Lifetime,

    /// The named workflow presets (`APPROVALS_WORKFLOWS`: a JSON `{name: preset}` map in the
    /// PHP twin's shape), plus those defined in code.
    #[env("APPROVALS_WORKFLOWS", default = "")]
    pub workflows: Workflows,
}

impl ApprovalsConfig {
    /// The current settings.
    #[must_use]
    pub fn current() -> Self {
        laravel::config().section::<Self>().clone()
    }

    /// The key type must be one PHP accepts (`bigint`, `uuid`, `ulid`, case-insensitive; blank
    /// is `bigint`) and the one this build stores: the morph id columns' type is fixed at compile
    /// time.
    ///
    /// # Errors
    ///
    /// A message naming the setting otherwise.
    pub fn validate(&self) -> Result<(), String> {
        let key_type = match self.key_type.trim().to_ascii_lowercase() {
            blank if blank.is_empty() => "bigint".to_owned(),
            key_type => key_type,
        };
        if !matches!(key_type.as_str(), "bigint" | "uuid" | "ulid") {
            return Err(format!(
                "[APPROVALS_KEY_TYPE] must be one of [bigint, uuid, ulid] (case-insensitive), [{}] given.",
                self.key_type
            ));
        }
        let stored = crate::support::keys::host_key_type();
        if key_type != stored {
            return Err(format!(
                "[APPROVALS_KEY_TYPE] must be \"{stored}\", the key type this build stores (enable the `uuid-keys` or `ulid-keys` feature for another), [{}] given.",
                self.key_type
            ));
        }
        Ok(())
    }
}

/// A boolean setting with the PHP twin's spellings: `true`/`1`/`yes`/`on` and
/// `false`/`0`/`no`/`off`; blank is `false`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Flag(pub bool);

impl FromStr for Flag {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.trim().to_ascii_lowercase().as_str() {
            "1" | "true" | "yes" | "on" => Ok(Self(true)),
            "" | "0" | "false" | "no" | "off" => Ok(Self(false)),
            other => Err(format!(
                "expected a boolean (true/false, 1/0, yes/no, on/off), got [{other}]"
            )),
        }
    }
}

impl From<&str> for Flag {
    /// A default written in code.
    ///
    /// # Panics
    ///
    /// On a value that isn't a boolean: a bug in the package.
    fn from(value: &str) -> Self {
        match value.parse() {
            Ok(flag) => flag,
            Err(error) => panic!("{error}"),
        }
    }
}

impl fmt::Display for Flag {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.0)
    }
}

/// The gate ability: blank reads as the default, `decide-approval`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ability(pub String);

impl FromStr for Ability {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let value = value.trim();
        Ok(Self(
            if value.is_empty() { "decide-approval" } else { value }.to_owned(),
        ))
    }
}

impl From<&str> for Ability {
    fn from(value: &str) -> Self {
        let value = value.trim();
        Self(if value.is_empty() { "decide-approval" } else { value }.to_owned())
    }
}

impl fmt::Display for Ability {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// A number of seconds (at least 1), or none (blank).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Lifetime(pub Option<i64>);

impl FromStr for Lifetime {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let value = value.trim();
        if value.is_empty() {
            return Ok(Self(None));
        }
        match value.parse::<i64>() {
            Ok(seconds) if seconds >= 1 => Ok(Self(Some(seconds))),
            _ => Err(format!(
                "expected a whole number of seconds of at least 1, got [{value}]"
            )),
        }
    }
}

impl From<&str> for Lifetime {
    /// A default written in code.
    ///
    /// # Panics
    ///
    /// On a value that isn't a lifetime: a bug in the package.
    fn from(value: &str) -> Self {
        match value.parse() {
            Ok(lifetime) => lifetime,
            Err(error) => panic!("{error}"),
        }
    }
}

impl fmt::Display for Lifetime {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Some(seconds) => write!(formatter, "{seconds}"),
            None => Ok(()),
        }
    }
}

/// The workflow presets: those read from `APPROVALS_WORKFLOWS` (the PHP twin's array shape,
/// validated with its rules when a preset is used) and those defined in code, which win on a
/// shared name.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Workflows {
    pub(crate) configured: BTreeMap<String, Value>,
    pub(crate) defined: BTreeMap<String, WorkflowPreset>,
}

impl Workflows {
    /// Defines (or replaces) a preset in code.
    pub fn define(&mut self, preset: WorkflowPreset) -> &mut Self {
        self.defined.insert(preset.name.clone(), preset);
        self
    }

    /// Adds (or replaces) a preset in the PHP twin's array shape, validated when it is used.
    pub fn configure(&mut self, name: impl Into<String>, preset: Value) -> &mut Self {
        self.configured.insert(name.into(), preset);
        self
    }

    /// Every preset name, sorted.
    #[must_use]
    pub fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = self.configured.keys().chain(self.defined.keys()).cloned().collect();
        names.sort();
        names.dedup();
        names
    }
}

impl FromStr for Workflows {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let value = value.trim();
        if value.is_empty() || value == "null" {
            return Ok(Self::default());
        }
        let parsed: Value = serde_json::from_str(value)
            .map_err(|error| format!("Configuration value [approvals.workflows] is not valid JSON: {error}"))?;
        match parsed {
            Value::Object(map) => Ok(Self {
                configured: map.into_iter().collect(),
                defined: BTreeMap::new(),
            }),
            // PHP's empty array is both an empty list and an empty map.
            Value::Array(list) if list.is_empty() => Ok(Self::default()),
            other => Err(format!(
                "Configuration value [approvals.workflows] must be a name => preset map, [{}] given.",
                json_type(&other)
            )),
        }
    }
}

impl From<&str> for Workflows {
    /// A default written in code.
    ///
    /// # Panics
    ///
    /// On a value that isn't a preset map: a bug in the package.
    fn from(value: &str) -> Self {
        match value.parse() {
            Ok(workflows) => workflows,
            Err(error) => panic!("{error}"),
        }
    }
}

impl fmt::Display for Workflows {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.names().join(", "))
    }
}

/// PHP's `get_debug_type()` for a JSON value.
pub(crate) fn json_type(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "bool",
        Value::Number(number) if number.is_f64() => "float",
        Value::Number(_) => "int",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}
