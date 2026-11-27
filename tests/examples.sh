#!/usr/bin/env bash
# Run every example in examples/ against the fake provider and check that each
# one completes: exit status 0, no CFML error, and no skip unless the example
# is listed below as skipping without a service the fake does not play.
#
# The fake serves an "examples mode" under /examples (see the docstring of
# tests/fake_provider.py): it answers ordinary prompts the way a model
# might, deterministically, so tools, structured output, approvals, hooks
# and vector search all take their real paths. Interactive examples get their
# terminal input from the INPUT table below.
#
#   ./tests/examples.sh              build, install, run them all
#   ./tests/examples.sh rag chain    run only these
#   RIG_VECTOR_DATASOURCE=mysql://user:pass@host:3306/db ./tests/examples.sh
#                                    include custom_vector_store's MariaDB store
set -uo pipefail
cd "$(dirname "$0")/.."

# Always build and install first, as tests/run.sh does: an example run against
# a stale .rcx passes or fails for the wrong reason.
version=$(sed -n 's/^version *= *"\(.*\)"/\1/p' Cargo.toml | head -1)
build_log=$(rustcfml ext build . 2>&1) || { echo "$build_log"; echo "ext build failed"; exit 1; }
rustcfml ext install "rig-${version}.rcx" --user >/dev/null || { echo "install of rig-${version}.rcx failed"; exit 1; }

# Only the PID started here is ever killed.
portfile=tests/.examples-server
rm -f "$portfile"
python3 tests/fake_provider.py "$portfile" >/dev/null 2>&1 &
server=$!
scratch=$(mktemp -d)
trap 'kill "$server" 2>/dev/null || true; rm -f "$portfile"; rm -rf "$scratch"' EXIT
for _ in $(seq 1 100); do
  [ -s "$portfile" ] && break
  sleep 0.05
done
[ -s "$portfile" ] || { echo "the fake provider did not start"; exit 1; }
base="http://127.0.0.1:$(cat "$portfile")"

# Everything an example reads comes from here, so a developer's own keys and
# settings never reach a test run.
run_env=(
  env -i PATH="$PATH" HOME="$HOME" TMPDIR="$scratch"
  RIG_PROVIDER=openai-compatible RIG_BASE_URL="$base/examples/v1" RIG_API_KEY=test-key
  RIG_MODEL=fake-chat RIG_EMBED_MODEL=fake-embed RIG_TIMEOUT=20000
  GEMINI_API_KEY=test-key GEMINI_BASE_URL="$base/examples"
  RIG_MCP_URL="$base/examples/mcp" JEV_TOKEN=test-token JEV_BASE_URL="$base/examples/jev"
  LITELLM_API_KEY=unused LITELLM_BASE_URL="$base/examples/v1" LITELLM_MODEL=fake-chat
  OPENAI_API_KEY=test-key OPENAI_BASE_URL="$base/examples/v1" OPENAI_MODEL=fake-chat
  RIG_EXAMPLE_FAST=1 RIG_CUT_AT=40
)

# custom_vector_store needs a MariaDB 11.7+; it runs when the caller names one.
if [ -n "${RIG_VECTOR_DATASOURCE:-}" ]; then
  run_env+=( RIG_VECTOR_DATASOURCE="$RIG_VECTOR_DATASOURCE" )
fi

# Terminal input for the interactive examples, one line per \n.
input_for() {
  case "$1" in
    calculator_chatbot)          printf 'Calculate 7 multiply 6\nexit\n' ;;
    multi_agent)                 printf 'Bonjour, comment ca va?\nexit\n' ;;
    pdf_agent)                   printf 'What does the document say about the second page?\nexit\n' ;;
    agent_with_human_in_the_loop) printf 'a\nd\nnot today\n' ;;
    agent_with_durable_approval) printf 'a\na\n' ;;
    agent_with_echochambers)     printf 'exit\n' ;;
    typesafeai_chat)             printf 'I was charged twice for my upgrade\n/quit\n' ;;
    *)                           printf '' ;;
  esac
}

# Examples that skip by design when a service is not configured.
may_skip=" custom_vector_store agent_with_echochambers "

# A command with a deadline, without coreutils' timeout.
with_deadline() { perl -e 'alarm shift; exec @ARGV' "$@"; }

pass=0
fail=0
failed=()
if [ $# -gt 0 ]; then
  files=()
  for n in "$@"; do files+=("examples/$n.cfm"); done
else
  files=(examples/[a-z]*.cfm)
fi
for f in "${files[@]}"; do
  name=$(basename "$f" .cfm)
  out=$(input_for "$name" | with_deadline 120 "${run_env[@]}" rustcfml "$f" 2>&1)
  status=$?
  if [ $status -ne 0 ] || grep -qE "^(Runtime|Expression|Application|Template) Error|Stack trace" <<<"$out"; then
    echo "  FAIL  $name (exit $status)"
    sed 's/^/        /' <<<"$out" | tail -15
    fail=$((fail + 1)); failed+=("$name")
  elif grep -q "^skipped:" <<<"$out" && [[ "$may_skip" != *" $name "* ]]; then
    echo "  FAIL  $name skipped: $(grep '^skipped:' <<<"$out")"
    fail=$((fail + 1)); failed+=("$name")
  else
    echo "  ok    $name$(grep -q '^skipped:' <<<"$out" && echo ' (skipped by design)')"
    pass=$((pass + 1))
  fi
done
echo
echo "  $pass passed, $fail failed"
[ $fail -eq 0 ] && echo "ALL EXAMPLES PASSED" || { echo "FAILED: ${failed[*]}"; exit 1; }
