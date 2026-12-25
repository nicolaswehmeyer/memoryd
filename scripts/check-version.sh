#!/usr/bin/env bash
# Checks that all packages have the same version.
#
#   scripts/check-version.sh          compare the manifests with each other
#   scripts/check-version.sh v1.2.3   and with a tag

set -euo pipefail
cd "$(dirname "$0")/.."

# The first `version = "…"` of a manifest is that of the package or the workspace.
toml_version() {
  sed -n 's/^version = "\(.*\)"$/\1/p' "$1" | head -n 1
}

# The first `"version": "…"` of package.json and package-lock.json is that of the package.
json_version() {
  sed -n 's/^ *"version": "\(.*\)",$/\1/p' "$1" | head -n 1
}

expected=$(toml_version Cargo.toml)
failed=0

check() {
  if [ "$2" != "$expected" ]; then
    echo "$1 has version '$2', but the workspace has '$expected'" >&2
    failed=1
  fi
}

for manifest in bindings/{node,node-models,python,python-models}/Cargo.toml; do
  check "$manifest" "$(toml_version "$manifest")"
done
for manifest in bindings/{node,node-models}/package{,-lock}.json; do
  check "$manifest" "$(json_version "$manifest")"
done
for manifest in crates/memoryd-cli/Cargo.toml bench/Cargo.toml; do
  for crate in memoryd memoryd-models; do
    check "$manifest: the dependency $crate" "$(sed -n "s/^$crate = { version = \"\([^\"]*\)\".*/\1/p" "$manifest")"
  done
done
manifest=crates/memoryd-models/Cargo.toml
check "$manifest: the dependency memoryd" "$(sed -n 's/^memoryd = { version = "\([^"]*\)".*/\1/p' "$manifest")"
if [ $# -gt 0 ]; then
  check 'The tag' "${1#v}"
fi

if [ "$failed" -ne 0 ]; then
  exit 1
fi
echo "Version $expected"
