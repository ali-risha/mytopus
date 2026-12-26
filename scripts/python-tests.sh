#!/usr/bin/env bash
# Runs the Python tests in a folder on GitHub. Everything that they need is there, so a test that is
# skipped has not found something that it should have found, and counts as a mistake.
#
#   scripts/python-tests.sh <folder>

set -euo pipefail

log="$RUNNER_TEMP/python-tests.log"
python -m pytest "$1" -rs | tee "$log"
if grep '^SKIPPED' "$log"; then
  echo '::error::A test was skipped, but here all of them have to run.'
  exit 1
fi
