#!/bin/sh
# Builds the AUR package noon-commander from the working tree with makepkg, tests included, as
# release.yml builds it from a tag (ADR 0167), but with no tag, release, or clone of the AUR.
# makepkg takes a file it finds in SRCDEST in place of the one it would download, so this puts
# there a git archive of the tracked files, changes not yet committed included, under the name
# and the directory of GitHub's archive of the tag. Needs makepkg and git, and to run as a user
# other than root.
#
#   packaging/aur/check.sh
set -eu

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "${here}/../.." && pwd)

VERSION=$(sed -n '/^version = "\(.*\)"$/{s//\1/p;q;}' "${root}/Cargo.toml")
REPOSITORY=$(sed -n 's|^repository = "https://github.com/\(.*\)"$|\1|p' "${root}/Cargo.toml")
SRCDEST=$(mktemp -d)
trap 'rm -rf "$SRCDEST"' EXIT

archive=${SRCDEST}/noon-commander-${VERSION}.tar.gz
# A commit of the changes to tracked files, or none when there are none. git stash create fails,
# saying nothing, when files differ from the index in their stat alone, as after a chown.
git -C "${root}" update-index -q --refresh
if ! tree=$(git -C "${root}" stash create); then
    echo "git stash create failed" >&2
    exit 1
fi
git -C "${root}" archive --format=tar.gz --prefix="noon-commander-${VERSION}/" \
    --output="${archive}" "${tree:-HEAD}"
sum=$(sha256sum "${archive}")
SHA256_SOURCE=${sum%% *}

export VERSION REPOSITORY SRCDEST SHA256_SOURCE
"${here}/update.sh" noon-commander
