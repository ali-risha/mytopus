#!/usr/bin/env bash
# Shows what the tests say, and fails if one of them was skipped. On GitHub, everything that the tests
# need is there. So a test that is skipped has not found something, and must not look like a success.
#
#   cargo test -- --show-output | scripts/nothing-skipped.sh [the variable of tests that run elsewhere]
#   python -m pytest -rs | scripts/nothing-skipped.sh

set -euo pipefail

log=$(mktemp)
trap 'rm -f "$log"' EXIT
tee "$log"

if grep -E '^SKIPPED|skipped, because' "$log" | grep -v "${1:-^$}"; then
  echo '::error::These tests were skipped, but here all of them have to run.'
  exit 1
fi
