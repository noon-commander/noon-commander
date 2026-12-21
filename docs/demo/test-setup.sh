#!/bin/sh
# Run with sh docs/demo/test-setup.sh. No noc build, network or screenshot tools needed.
set -eu

setup=$(CDPATH='' cd "$(dirname "$0")" && pwd -P)/setup.sh
root=$(mktemp -d) || exit 1
cd -P "${root}" || exit 1
root=${PWD}
cleanup() {
    status=$?
    if [ ! -L "${root}" ] && [ "${root}" -ef . ]; then
        find . -mindepth 1 -delete
        if [ "${root}" -ef . ]; then
            rmdir -- "${root}"
        fi
    fi
    exit "${status}"
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM
export NOC_BIN=/bin/echo
# Building the demo alone must work even before the server is installed.
export SFTP_SERVER="${root}/missing sftp-server"

refuse() {
    if "${setup}" "$1" >/dev/null 2>&1; then
        printf 'setup accepted an existing path: %s\n' "$1" >&2
        exit 1
    fi
    [ -f "${root}/old/keep" ]
}

mkdir -p "${root}/old/run/noc"
: >"${root}/old/keep"
: >"${root}/old/.noc-demo"
printf '%s\n' "$$" >"${root}/old/run/noc/cm-1-test"
refuse "${root}/old"
ln -s old "${root}/link"
refuse "${root}/link"
ln -s missing "${root}/dangling"
refuse "${root}/dangling"
[ ! -e "${root}/missing" ]
rm "${root}/old/.noc-demo"
ln -s keep "${root}/old/.noc-demo"
refuse "${root}/old"

# Fail just after claiming the directory, with and without another directory taking its name.
cat >"${root}/id" <<'EOF'
#!/bin/sh
set -eu
if [ -n "${REPLACE_DEMO}" ]; then
    mv "${REPLACE_DEMO}" "${REPLACE_DEMO}.moved"
    mkdir "${REPLACE_DEMO}"
    : >"${REPLACE_DEMO}/keep"
fi
exit 1
EOF
chmod +x "${root}/id"
fail_setup() {
    if REPLACE_DEMO=$1 PATH="${root}:${PATH}" "${setup}" "${root}/unfinished" >/dev/null 2>&1; then
        printf 'setup succeeded despite a failed id command\n' >&2
        exit 1
    fi
}
fail_setup ''
[ ! -e "${root}/unfinished" ]
fail_setup "${root}/unfinished"
[ -f "${root}/unfinished/keep" ]

# Exactly one setup can claim the same new name; the loser must leave the winner's files alone.
dir="${root}/new demo"
"${setup}" "${dir}" >/dev/null 2>&1 &
first=$!
if "${setup}" "${dir}" >/dev/null 2>&1; then
    if wait "${first}"; then
        printf 'both setups claimed the same directory\n' >&2
        exit 1
    fi
else
    wait "${first}"
fi
private=$(find "${dir}" -prune -perm 0700 -print)
[ "${private}" = "${dir}" ]
grep -Fq "FAKE_SSH_SFTP_SERVER='${SFTP_SERVER}'" "${dir}/bin/ssh"
"${dir}/bin/noc" >/dev/null
