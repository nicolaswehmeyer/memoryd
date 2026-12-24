#!/usr/bin/env bash
# Writes THIRD-PARTY-NOTICES, the licences of everything that is compiled into the program `memoryd`.
#
#   scripts/notices.sh           write the file
#   scripts/notices.sh --check   fail if the file is not current
#
# It needs cargo-about, in the version that .github/workflows/ci.yml installs.

set -euo pipefail
cd "$(dirname "$0")/.."

new=$(mktemp)
trap 'rm -f "$new"' EXIT

# --offline: only the licence files inside the crates count, so that the result is the same everywhere.
cargo fetch --locked
cargo about generate --config about.toml --manifest-path crates/memoryd-cli/Cargo.toml \
  --locked --offline --fail --output-file "$new" about.hbs

# The text for a crate without a licence file of its own.
if grep -n -B 20 '<copyright holders>' "$new" >&2; then
  echo 'A licence has no copyright holder. Add the crate to about.toml.' >&2
  exit 1
fi

if [ "${1:-}" = --check ]; then
  if ! diff -u THIRD-PARTY-NOTICES "$new"; then
    echo 'THIRD-PARTY-NOTICES is not current. Run scripts/notices.sh and commit the result.' >&2
    exit 1
  fi
  echo 'THIRD-PARTY-NOTICES is current.'
else
  cat "$new" >THIRD-PARTY-NOTICES
fi
