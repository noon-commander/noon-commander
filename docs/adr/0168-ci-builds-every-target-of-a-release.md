# 0168. CI builds every target of a release

- Status: Accepted
- Date: 2026-12-11
- Amends: [ADR 0089](0089-static-linux-binaries-with-musl.md)

## Context

A release builds `noc` for four targets: `aarch64-apple-darwin`, `x86_64-apple-darwin` cross-compiled on an ARM Mac, and `x86_64-unknown-linux-musl` and `aarch64-unknown-linux-musl`, each on a Linux runner of its architecture ([ADR 0014](0014-release-workflow-and-homebrew-tap.md), [ADR 0089](0089-static-linux-binaries-with-musl.md)). The release build of CI built two of them, the host target of macOS and `x86_64-unknown-linux-musl`. A change that broke the other two, as BLAKE3's C and assembly may for a target, showed up only in `release.yml`, after the tag: the release stopped before `publish`, with a draft and a tag to delete before tagging again.

## Decision

- **The job `release` of `ci.yml` builds the four targets of `release.yml`, on the same runners**, each with `just build-release --target`, as `release.yml` names the target of each, the host's of macOS too.
- Each target has a rust-cache of its own: the two of macOS share a host, which alone would give them one cache.
- The step of `release.yml` that checks that a Linux binary is static stays there alone: Rust links musl statically by default, and the check would need a recipe of its own ([ADR 0013](0013-just-task-runner.md)).

## Consequences

- A change that fails to build for any target of a release fails CI, before a tag.
- Each run of CI has two more jobs, one on the ARM Linux runner, a few minutes each, beside the other jobs; the job `aur` stays the longest.
- The names of the jobs are the targets, not the systems.
- The targets are listed in two workflows, changed by hand in both; each says so.
