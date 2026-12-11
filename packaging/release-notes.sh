#!/bin/sh
# Prints the section of a version in CHANGELOG.md, without its heading, as the notes of its
# GitHub release (ADR 0014).
#
#   packaging/release-notes.sh VERSION [CHANGELOG]
#
# GitHub renders every line break of release notes as a break, so CHANGELOG.md keeps each
# paragraph and list item on one line, which rumdl checks; the lines go out as they are. Fails
# when CHANGELOG (default CHANGELOG.md) has no section for VERSION, or an empty one.
set -eu

if [ $# -lt 1 ] || [ $# -gt 2 ]; then
    echo "usage: $0 VERSION [CHANGELOG]" >&2
    exit 2
fi
version=$1
changelog=${2:-CHANGELOG.md}

if ! awk -v version="${version}" '
    /^## / { if (found) exit; found = index($0, "## [" version "]") == 1; next }
    !found { next }
    # Blank lines are held back, so that none starts or ends the notes.
    /^[[:space:]]*$/ { held = held $0 "\n"; next }
    { if (printed) printf "%s", held; held = ""; print; printed = 1 }
    END { if (!printed) exit 1 }
' "${changelog}"; then
    echo "${changelog} has no section for ${version}" >&2
    exit 1
fi
