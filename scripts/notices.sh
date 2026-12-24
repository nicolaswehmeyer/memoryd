#!/usr/bin/env bash
# Writes the files THIRD-PARTY-NOTICES, the licences of everything that is compiled into the program `memoryd`, the
# addon for Node.js and the extension for Python. Each has other dependencies and so a file of its own.
#
#   scripts/notices.sh           write the files
#   scripts/notices.sh --check   fail if one of them is not current
#
# It needs cargo-about, in the version that .github/workflows/ci.yml installs.

set -euo pipefail
cd "$(dirname "$0")/.."

raw=$(mktemp)
new=$(mktemp)
trap 'rm -f "$raw" "$new"' EXIT

# Writes or checks the file $2 for the crate with the manifest $1.
notices() {
  # --offline: only the licence files inside the crates count, so that the result is the same everywhere.
  cargo fetch --locked --manifest-path "$1"
  cargo about generate --config about.toml --manifest-path "$1" --locked --offline --fail --output-file "$raw" about.hbs

  # A crate without a licence file gets a text with a placeholder. The crates of napi-rs are such, and the copyright line
  # is that of the licence in their repository. It is filled in only where no other crate shares the text.
  awk '
    /^=+$/ { if (!header) others = 0; header = !header }
    /^- / && !/^- napi(-[a-z-]+)? / { others = 1 }
    !others { sub(/<year> <copyright holders>/, "2020-present LongYinan") }
    { print }
  ' "$raw" >"$new"

  if grep -n -B 20 '<copyright holders>' "$new" >&2; then
    echo 'A licence has no copyright holder. Add the crate to about.toml.' >&2
    exit 1
  fi

  if [ "$mode" != --check ]; then
    cat "$new" >"$2"
  elif diff -u "$2" "$new"; then
    echo "$2 is current."
  else
    echo "$2 is not current. Run scripts/notices.sh and commit the result." >&2
    exit 1
  fi
}

mode=${1:-}
notices crates/memoryd-cli/Cargo.toml THIRD-PARTY-NOTICES
notices bindings/node/Cargo.toml bindings/node/THIRD-PARTY-NOTICES
notices bindings/python/Cargo.toml bindings/python/THIRD-PARTY-NOTICES
