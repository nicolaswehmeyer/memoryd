#!/usr/bin/env bash
# Looks for things that must not be in this repository: personal data, secrets, leftovers and files that do not belong.
#
#   scripts/check-tree.sh
#
# It reads every file that is tracked, or that is new and not ignored. It needs git and iconv.
#
# CHECK_TREE_PATTERNS can name a file outside the repository with more patterns: one extended regular expression per line,
# case does not matter, empty lines and lines starting with # are skipped. They are searched in contents and in paths. A
# finding shows the place and not the text, so that the output can be shared.
#
# A pattern in this file must not match its own source, because this file is checked too.

set -euo pipefail

# Read before the change of folder, so that a relative path works.
patterns=''
if [ -n "${CHECK_TREE_PATTERNS:-}" ]; then
  patterns=$(grep -vE '^[[:space:]]*(#|$)' "$CHECK_TREE_PATTERNS" || [ $? -eq 1 ])
fi

cd "$(dirname "$0")/.."

# Room for a rendered image or the summary of a benchmark run, but not for a dataset, a store or a program.
max_bytes=$((512 * 1024))
# A store of an older version, to test that it can be opened. It is written by that version from the fixtures.
stores='tests/fixtures/stores/*.store'
# The tests of the redaction need keys and tokens that look real.
secrets_allowed=':!crates/memoryd/src/redact.rs'
# Licences are quoted as they are, with the addresses of their authors.
emails_allowed=':(exclude,glob)**/THIRD-PARTY-NOTICES'

all_findings=$(mktemp)
trap 'rm -f "$all_findings"' EXIT

# Records a heading and the findings on stdin, if there are any.
report() {
  local findings
  findings=$(cat)
  if [ -n "$findings" ]; then
    printf '%s:\n%s\n' "$1" "$(printf '%s\n' "$findings" | sed 's/^/  /')" >>"$all_findings"
  fi
}

# `git grep` over all files of the check. It exits with 1 when nothing is found, which is no error here.
search() {
  git grep --untracked -I -n "$@" || [ $? -eq 1 ]
}

# As above, for a filter.
without() {
  grep -vE "$1" || [ $? -eq 1 ]
}

files() {
  git ls-files -z --cached --others --exclude-standard | sort -zu
}

# Contents

# Allowed are the names that are reserved for examples and private networks, and the addresses GitHub gives out for commits.
# The password in a URL looks like an address too.
search -oE '[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(\.[A-Za-z0-9-]+)*\.[A-Za-z]{2,}' -- "$emails_allowed" |
  without '@([A-Za-z0-9-]+\.)*(example\.(com|net|org)|example|test|invalid|localhost|internal|users\.noreply\.github\.com)$' |
  report 'Email address (use one at example.com)'

search -oE '(^|[^A-Za-z0-9._-])/(Users|home)/[A-Za-z0-9._-]+|[A-Za-z]:\\+(Users)\\+[A-Za-z0-9._-]+' |
  report 'Path of a home directory'

# Some programs write the path of the source file into an image.
LC_ALL=C search -a -lE '/(Users|home)/[A-Za-z0-9._-]+/' -- '*.png' '*.jpg' '*.jpeg' '*.gif' '*.webp' '*.ico' |
  report 'Path of a home directory in an image'

search -lE -e '-----BEGIN ([A-Z0-9]+ )*PRIVATE KEY( BLOCK)?-----' -- "$secrets_allowed" |
  report 'Private key'

# GitHub, GitLab, npm, PyPI, crates.io, AWS, Google, Slack, Stripe, and the keys of common model providers.
token='gh[opsur]_[A-Za-z0-9]{36}'
token+='|github_pat_[A-Za-z0-9_]{40}'
token+='|glpat-[A-Za-z0-9_-]{20}'
token+='|npm_[A-Za-z0-9]{36}'
token+='|pypi-[A-Za-z0-9_-]{50}'
token+='|cio[A-Za-z0-9]{32}'
token+='|(AKIA|ASIA)[A-Z0-9]{16}'
token+='|AIza[A-Za-z0-9_-]{35}'
token+='|xox[abeoprs]-[A-Za-z0-9-]{10}'
token+='|[rs]k_live_[A-Za-z0-9]{16}'
token+='|sk-[A-Za-z0-9_-]{20}'
token+='|hf_[A-Za-z0-9]{30}'
token+='|eyJ[A-Za-z0-9_-]{10,}\.eyJ[A-Za-z0-9_-]{10,}\.'
search -E "(^|[^A-Za-z0-9_-])($token)" -- "$secrets_allowed" | cut -d: -f1,2 |
  report 'Token or API key'

search -wE 'TODO|FIXME' -- crates bindings bench |
  report 'Open note in the source (open an issue instead)'

# Files

files | tr '\0' '\n' |
  { grep -E '(^|/)(\.env(\..*)?|\.DS_Store|Thumbs\.db|\.#.*|#.*#|.*~|.*\.(swp|swo|bak|orig|rej|pem|p12|pfx|key)|id_(rsa|ecdsa|ed25519))$' || [ $? -eq 1 ]; } |
  report 'File that does not belong in the repository'

while IFS= read -r -d '' file; do
  # Deleted in the working tree, or a link.
  if [ ! -f "$file" ] || [ -L "$file" ]; then continue; fi

  size=$(($(wc -c <"$file")))
  if [ "$size" -gt "$max_bytes" ]; then echo "$file: $size bytes, the limit is $max_bytes"; fi

  case "$file" in
  $stores | *.png | *.jpg | *.jpeg | *.gif | *.webp | *.ico | *.woff2) ;;
  *)
    # A zero byte is valid UTF-8, but never part of a text.
    if ! iconv -f UTF-8 -t UTF-8 "$file" >/dev/null 2>&1 || [ "$(tr -d '\0' <"$file" | wc -c)" -ne "$size" ]; then
      echo "$file: not a UTF-8 text"
    fi
    ;;
  esac
done < <(files) | report 'File too large or not readable as text'

# Patterns from outside

if [ -n "$patterns" ]; then
  search -iE -e "$patterns" | cut -d: -f1,2 | report 'Match of a pattern from CHECK_TREE_PATTERNS'
  files | tr '\0' '\n' | { grep -iE -e "$patterns" || [ $? -eq 1 ]; } |
    report 'Path that matches a pattern from CHECK_TREE_PATTERNS'
fi

if [ -s "$all_findings" ]; then
  cat "$all_findings" >&2
  exit 1
fi
echo 'The tree is clean.'
