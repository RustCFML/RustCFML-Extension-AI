#!/usr/bin/env bash
# Build, install and run every test against a fake provider.
#
# `rustcfml ext build` is not `cargo build` — a plain cargo build leaves the
# installed .rcx stale, which shows up as a missing method rather than as a
# stale artifact.
#
# Run the whole suite, not one file: the service thread is process-global and
# a lifetime bug can hide in a single file and show in the second.
set -uo pipefail
cd "$(dirname "$0")/.."

# Stop if either step fails: otherwise the suite quietly runs against whatever
# build was installed last, and passes.
version=$(sed -n 's/^version *= *"\(.*\)"/\1/p' Cargo.toml | head -1)
build_log=$(rustcfml ext build . 2>&1) || { echo "$build_log"; echo "ext build failed"; exit 1; }
rustcfml ext install "rig-${version}.rcx" --user >/dev/null || { echo "install of rig-${version}.rcx failed"; exit 1; }

# The fake provider picks a free loopback port and writes it down. Only the
# PID started here is ever killed.
portfile=tests/.server
rm -f "$portfile"
python3 tests/fake_provider.py "$portfile" >/dev/null 2>&1 &
server=$!
trap 'kill "$server" 2>/dev/null || true; rm -f "$portfile"' EXIT
for _ in $(seq 1 100); do
  [ -s "$portfile" ] && break
  sleep 0.05
done
[ -s "$portfile" ] || { echo "the fake provider did not start"; exit 1; }
export RIG_TEST_BASE="http://127.0.0.1:$(cat "$portfile")"

status=0
for t in tests/*.cfm; do
  echo "=== $t"
  rustcfml "$t" || status=1
done
[ $status -eq 0 ] && echo "ALL TESTS PASSED" || echo "SOME TESTS FAILED"
exit $status
