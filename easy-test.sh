#!/usr/bin/env bash
# easy-horizon: runs the launcher's tests in a checkout of main, lightly (this PC froze once running
# them all at full speed): one test set at a time, few jobs, at low priority. Skips the upstream
# tests listed in tests-skipped.txt, which pin behaviour Easy Horizon changes on purpose.
#   ./easy-test.sh [CHECKOUT]     # default: this folder
set -euo pipefail
here="$(dirname "$(readlink -f "$0")")"
root="$(readlink -f "${1:-$here}")"
skip=()
while read -r name _; do
    [ -n "$name" ] && [ "${name:0:1}" != "#" ] && skip+=(--skip "$name")
done < "$here/tests-skipped.txt"
cd "$root/launcher"
run() { echo "== cargo test $*"; nice cargo test "$@"; }
run -j 4 --lib -- "${skip[@]}"
run -j 4 --bins -- "${skip[@]}"
run -j 2 --test '*' -- --test-threads 2 "${skip[@]}"
cd "$root/crates/horizon-release-sign" && run -j 4
echo "All tests pass (skipped: $(( ${#skip[@]} / 2 )), see tests-skipped.txt)."
