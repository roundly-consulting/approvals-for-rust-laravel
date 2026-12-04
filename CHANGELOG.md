# Changelog

All notable changes to `approvals-for-rust-laravel` are documented in this file. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses
[Semantic Versioning](https://semver.org/).

## Unreleased

### Added

- The port of `approvals-for-laravel` 2.4: standalone approve, reject, ask, cancel and toggle;
  flat rounds under the unanimous, quorum, any and weighted rules; staged rounds; workflow
  presets; delegations, optionally limited to a scope; per-round and resolver exclusions; subject
  fingerprints; threshold re-checks; closing; expiry; single-use confirmations;
  `ApprovalRoundOpened`; the `approvals:expire` and `approvals:expire-confirmations` commands; and
  a recording `ApprovalsFake`. Same tables, rules and messages as the PHP twin.
- `models::PayloadHash`, the confirmation's payload hash with a redacted `Debug`.

### Fixed

- A numeric string key (`"05"`, `"+5"`, `"5 "`) no longer slips past the exclusion guard or names
  one approver twice: identity checks compare keys in their integer form.
- A decision whose host listener fails after the commit resolves its round and fires its events
  (the listener error is reported); repeating a recorded decision resolves a round left pending.
- An expiry or lifetime too long for a timestamp saturates instead of expiring at once.
- Huge `requiring(..)` counts and approver weights no longer overflow.
- `Debug` on a confirmation, its events and `RequestConfirmation` no longer prints the payload hash.
- The confirmation sweep reads overdue rows in pages of 200.
