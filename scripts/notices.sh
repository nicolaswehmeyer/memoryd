#!/usr/bin/env bash
# Writes the files THIRD-PARTY-NOTICES, the licences of everything that is compiled into the program `memoryd`, the
# addon for Node.js, the extension for Python, the packages with the local models for both, and the program built with the
# feature `models`. Each has other dependencies and so a file of its own.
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

# Writes or checks the file $2 for the crate with the manifest $1. With `without-store` as $3 it has no part of the
# library, and so neither SQLite nor the stemmers, which about.hbs adds by hand. $4 is a feature of the crate.
notices() {
  # --offline: only the licence files inside the crates count, so that the result is the same everywhere.
  cargo fetch --locked --manifest-path "$1"
  cargo about generate --config about.toml --manifest-path "$1" --features "${4:-}" --locked --offline --fail --output-file "$raw" about.hbs

  # A crate without a licence file gets a text with a placeholder. The crates of napi-rs and of rten are such, and the
  # copyright line is that of the licence in their repository. It is filled in only where no other crate shares the text.
  awk -v without_store="${3:-}" '
    # The line below the title of the file.
    NR == 2 { print; next }
    /^=+$/ {
      if (!header) { napi = rten = others = skipped = 0; held = $0; header = 1; next }
      if (!skipped) print
      header = 0
      next
    }
    held != "" {
      skipped = without_store == "without-store" && (/^SQLite$/ || /^Snowball /)
      if (!skipped) print held
      held = ""
    }
    /^- napi(-[a-z-]+)? / { napi = 1 }
    /^- rten(-[a-z-]+)? / { rten = 1 }
    /^- / && !/^- (napi|rten)(-[a-z-]+)? / { others = 1 }
    !others && napi && !rten { sub(/<year> <copyright holders>/, "2020-present LongYinan") }
    !others && rten && !napi { sub(/<year> <copyright holders>/, "2026 RTen project contributors") }
    !others && rten && napi { sub(/<year> <copyright holders>/, "2020-present LongYinan, 2026 RTen project contributors") }
    !skipped { print }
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
notices crates/memoryd-cli/Cargo.toml crates/memoryd-cli/models/THIRD-PARTY-NOTICES with-store models
notices bindings/node/Cargo.toml bindings/node/THIRD-PARTY-NOTICES
notices bindings/python/Cargo.toml bindings/python/THIRD-PARTY-NOTICES
notices bindings/node-models/Cargo.toml bindings/node-models/THIRD-PARTY-NOTICES without-store
notices bindings/python-models/Cargo.toml bindings/python-models/THIRD-PARTY-NOTICES without-store
