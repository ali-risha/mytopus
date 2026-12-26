#!/usr/bin/env bash
# Downloads one file, and deletes it again if it isn't exactly the one we expect.
#
#   scripts/download.sh <address> <SHA-256 checksum> <file>

set -euo pipefail

address=$1
expected=$2
file=$3

mkdir -p "$(dirname "$file")"
curl --fail --location --silent --show-error --retry 3 --output "$file" "$address"

if command -v sha256sum >/dev/null; then
  found=$(sha256sum <"$file")
else # Mac
  found=$(shasum -a 256 <"$file")
fi
found=${found%% *}

if [ "$found" != "$expected" ]; then
  rm -f "$file"
  echo "$address is not the file we expect. Its checksum is $found instead of $expected." >&2
  exit 1
fi
