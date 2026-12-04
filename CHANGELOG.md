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
