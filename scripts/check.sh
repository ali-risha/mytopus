#!/usr/bin/env bash
# Checks on your computer what the automatic tests on GitHub check, see .github/workflows/ci.yml.
# What doesn't depend on each other runs at the same time.
#
# If something is missing on your computer, its tests are left out, and the last lines say so.

set -uo pipefail
cd "$(dirname "$0")/.." || exit

folder=$(mktemp -d)
trap 'rm -rf "$folder"' EXIT
# Ctrl+C has to stop everything that runs at the same time.
trap 'trap - TERM; kill 0' INT TERM

# Never your real memory, and never the keychain of your computer.
export MYTOPUS_KEYSTORE=file
export MYTOPUS_USER_HOME="$folder/user" MYTOPUS_HOME="$folder/home" MYTOPUS_BRAIN="$folder/brain"

# Runs one part, keeps what it prints, and says how it went.
part() {
  local name=$1 start=$SECONDS
  shift
  if "$@" >"$folder/$name.log" 2>&1; then
    echo "ok      $name ($((SECONDS - start)) s)"
  else
    echo "FAILED  $name"
    mv "$folder/$name.log" "$folder/$name.failed"
    return 1
  fi
}

left_out() {
  echo "  $1" >>"$folder/left-out"
}

part 'Format' cargo fmt --all --check &
if [ -f desktop/Cargo.toml ]; then
  part 'Format of the desktop app' cargo fmt --manifest-path desktop/Cargo.toml --all --check &
fi

if command -v cargo-deny >/dev/null; then
  part 'Libraries' cargo-deny --locked check --hide-inclusion-graph &
  if [ -f desktop/Cargo.toml ]; then
    part 'Libraries of the desktop app' \
      cargo-deny --locked --manifest-path desktop/Cargo.toml check --hide-inclusion-graph &
  fi
else
  left_out 'Libraries. For these you need cargo-deny: cargo install --locked cargo-deny'
fi

# These two play the servers in the tests of the storage.
if [ -z "${MYTOPUS_TEST_RCLONE:-}" ]; then
  if rclone=$(command -v rclone); then
    export MYTOPUS_TEST_RCLONE="$rclone"
  else
    left_out 'Storage with real servers. For these tests you need rclone: https://rclone.org/downloads/'
  fi
fi
if [ -z "${MYTOPUS_TEST_SFTP_SERVER:-}" ]; then
  for server in /usr/lib/openssh /usr/lib/ssh /usr/libexec/openssh /usr/libexec; do
    if [ -x "$server/sftp-server" ]; then
      export MYTOPUS_TEST_SFTP_SERVER="$server/sftp-server"
    fi
  done
fi
if [ -z "${MYTOPUS_TEST_SFTP_SERVER:-}" ]; then
  left_out 'Storage with SFTP. For these tests you need the server of OpenSSH.'
fi

python=python3
if [ -x .venv/bin/python ]; then
  python=.venv/bin/python
fi

if [ -z "${MYTOPUS_TEST_PYTHON:-}" ]; then
  left_out 'The official library for tools (MCP). crates/cli/tests/official/README.md says what you need for these tests.'
fi
left_out 'Opening a copy without Mytopus. CONTRIBUTING.md says how to test it.'

part 'Clippy' cargo clippy --workspace --all-targets --locked -- -D warnings
if part 'Build the tests' cargo test --workspace --locked --no-run; then
  part 'Tests' cargo test --workspace --locked &
  if ! "$python" -c 'import playwright, pytest' 2>/dev/null; then
    left_out 'Screens. ui/README.md says what you need for these tests.'
  elif part 'Build the program for the screens' cargo build --workspace --example try_the_screens --locked; then
    part 'Screens' "$python" -m pytest ui/tests -rs
  fi
fi
wait

for log in "$folder"/*.failed; do
  if [ -f "$log" ]; then
    printf '\n######## %s ########\n' "$(basename "$log" .failed)"
    cat "$log"
    failed=yes
  fi
done
if [ -f "$folder/Screens.log" ]; then
  sed -n 's/^SKIPPED \[[0-9]*\] /  Screens: /p' "$folder/Screens.log" >>"$folder/left-out"
fi
fine='Everything is fine.'
if [ -s "$folder/left-out" ]; then
  printf '\nNot checked on this computer:\n'
  cat "$folder/left-out"
  fine='Everything else is fine.'
fi
if [ -n "${failed:-}" ]; then
  printf '\nSomething failed, see above.\n'
  exit 1
fi
printf '\n%s\n' "$fine"
