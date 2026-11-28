#!/usr/bin/env bash
# Check a built .rcx and run smoke.cfm against the copy the engine has
# installed. Shared by ci.yml (Linux) and release.yml (every platform), so the
# check a release passes is the one a branch passed.
#
#   .github/smoke.sh <engine> <file.rcx>
#
# The extension must already be installed where <engine> finds it. Runs under
# Git Bash on Windows, so paths stay relative and nothing needs coreutils
# beyond what that ships.
set -euo pipefail
engine=$1
rcx=$2
here=$(dirname "$0")

# `python` first: on Windows `python3` can be the Microsoft Store stub.
py=$(command -v python || command -v python3) || { echo "python is needed for the fake provider"; exit 1; }

# The archive is what an operator installs, so what has to travel with the
# library is checked in the archive, not the repository: the licence, the
# notices, and cfml/Invoker.cfc (mounted as /rig/, which tools depend on).
# Exactly one library: a published .rcx carries one platform.
"$py" - "$rcx" <<'PY'
import sys, zipfile
names = zipfile.ZipFile(sys.argv[1]).namelist()
print(sys.argv[1] + ":")
for n in names:
    print("  " + n)
want = ["module.json", "cfml/Invoker.cfc", "README.md", "LICENSE", "NOTICE", "THIRD-PARTY.txt"]
missing = [w for w in want if w not in names]
if missing:
    sys.exit("missing from the .rcx: " + ", ".join(missing))
libs = [n for n in names if n.startswith("lib/")]
if len(libs) != 1:
    sys.exit("expected exactly one platform library, found: " + (", ".join(libs) or "none"))
PY

# The fake provider picks a free loopback port and writes it down. Only the
# PID started here is ever stopped.
portfile=rig-smoke.port
serverlog=rig-smoke.log
rm -f "$portfile" "$serverlog"
"$py" "$here/../tests/fake_provider.py" "$portfile" >"$serverlog" 2>&1 &
server=$!
trap 'kill "$server" 2>/dev/null || true; rm -f "$portfile" "$serverlog" 2>/dev/null || true' EXIT
for _ in $(seq 1 300); do
  [ -s "$portfile" ] && break
  sleep 0.1
done
[ -s "$portfile" ] || { echo "the fake provider did not start:"; cat "$serverlog"; exit 1; }
export RIG_TEST_BASE="http://127.0.0.1:$(cat "$portfile")"

out=$("$engine" "$here/smoke.cfm" 2>&1) || { echo "$out"; exit 1; }
echo "$out"
# The engine's CLI can print an error page and still exit 0; the last line is
# only written when every check passed.
grep -qE '^smoke test passed.?$' <<<"$out"
