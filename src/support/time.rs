//! The package clock: UTC, whole seconds (the PHP twin's `timestamp` columns), honouring test
//! time travel.

use laravel::time::Timestamp;
use laravel::time::tz::TimeZone;

/// Now, in UTC, truncated to the second.
#[must_use]
pub fn now() -> Timestamp {
    second(laravel::now().timestamp())
}

/// `instant` truncated to the whole second.
#[must_use]
pub fn second(instant: Timestamp) -> Timestamp {
    Timestamp::from_second(instant.as_second()).unwrap_or(instant)
}

/// `seconds` after `instant`, saturating at the last (or first) whole second a timestamp can
/// hold: a lifetime too long to represent means "practically never", never "now".
#[must_use]
pub fn plus_seconds(instant: Timestamp, seconds: i64) -> Timestamp {
    instant
        .checked_add(laravel::time::SignedDuration::from_secs(seconds))
        .unwrap_or_else(|_| second(if seconds < 0 { Timestamp::MIN } else { Timestamp::MAX }))
}

/// `instant` as `2026-10-02T08:00:00+00:00` (PHP's `toIso8601String()` in UTC).
#[must_use]
pub fn iso(instant: Timestamp) -> String {
    instant
        .to_zoned_datetime(TimeZone::UTC)
        .strftime("%Y-%m-%dT%H:%M:%S+00:00")
        .to_string()
}
