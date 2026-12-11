# 0167. CI builds the AUR package without a tag

- Status: Accepted
- Date: 2026-12-11
- Amends: [ADR 0090](0090-aur-packages.md)

## Context

The AUR packages were built only by the job `aur` of `release.yml`, after `publish` ([ADR 0090](0090-aur-packages.md)): a `PKGBUILD` that failed to build, or code whose tests failed on Arch Linux, showed up once the release was out, and then only the AUR was left behind. The package `noon-commander` downloads GitHub's archive of the tag `vX.Y.Z`, with its checksum, so checking it took a tag, and a tag `v*` starts a release, Homebrew and the AUR included.

makepkg looks for each file of `source` in the directory of the `PKGBUILD` and in `SRCDEST`, which the environment may set, before it downloads it, and checks its checksum either way.

## Decision

- **`just build-aur` builds `noon-commander` from the working tree, with no tag.** `packaging/aur/check.sh` writes a `git archive` of the tracked files, changes not yet committed included (`git stash create`, else `HEAD`), to a temporary `SRCDEST`, as `noon-commander-X.Y.Z.tar.gz` with the directory `noon-commander-X.Y.Z/`, as GitHub's archive of the tag has them, `X.Y.Z` the `version` of `Cargo.toml`; then it runs `update.sh` with that archive's checksum. The `PKGBUILD` is the one a release renders; only where its archive comes from differs.
- **`update.sh` takes its directory as optional**: without it, it renders the template and builds the package, `check()` included, and neither clones the AUR nor commits. The AUR is not reached, so its outages do not fail CI.
- **CI runs it in a job of its own**, `aur` of `ci.yml`, in the image of the `aur` job of `release.yml`, pinned by the same digest and raised with it, brought up to date by `pacman -Syu` without its sandbox, as there. `just` comes from Arch's packages, as Rust does, since the image is not pinned once updated. makepkg runs as a user of its own, who owns the checkout, so that git takes it as safe and `git stash create` can write the index. `SFTP_SERVER` names Arch's `sftp-server`, as the other jobs name theirs, so that the SFTP tests of `check()` fail rather than skip without it.
- `noon-commander-git` and `noon-commander-bin` are not built: the first compiles the same code as `noon-commander`, from a clone of `main`; the second only installs the binary of a release, which a commit has none of.

## Consequences

- `release.yml` calls `ci.yml`, so a package that fails on Arch stops the release before `publish`, Homebrew too. A failure of Arch's mirrors does as well; the job can be run again.
- Each run of CI compiles `noc` once more, as a release with tests, with no cache: several minutes, beside the other jobs.
- Built from an archive, the `noc` of the check has no commit in `noc debug version`, as the package of a release.
- `just build-aur` runs on Arch Linux only, as a user other than root; elsewhere it needs a container.
- The image's digest is now in two workflows, raised by hand in both.
