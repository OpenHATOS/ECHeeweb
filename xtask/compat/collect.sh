#!/usr/bin/env bash
# Run from a clean checkout with the pinned inputs outside the source tree.
set -euo pipefail
export PYTHONDONTWRITEBYTECODE=1 TZ=UTC LC_ALL=C.UTF-8
unset WAYLAND_DISPLAY
: "${DISPLAY:?Use an isolated Xvfb display}"
inputs=$(realpath -e "${1:?Expected the acquisition directory}")
out=$(realpath -m "${2:?Expected a new report directory}")
mkdir "$out"
test -z "$(git status --porcelain)" || { echo "Need a clean checkout" >&2; exit 1; }
cargo build --locked --target-dir target -p xtask -p compat-boa-shell -p echeeweb --features echeeweb/compat-fixtures
# Exercise the actual window discovery path before 45 headed attempts.
# Only this built-in page can send startup diagnostics to the console.
target/debug/echeeweb --javascript echeeweb://newtab &
window_pid=$!
trap 'kill "$window_pid" 2>/dev/null || true' EXIT
timeout 12 xdotool search --sync --onlyvisible --pid "$window_pid" >/dev/null
kill "$window_pid"
wait "$window_pid" || true
trap - EXIT
tool=target/debug/xtask
here=xtask/compat
python "$here/measure.py" --binary target/debug/compat-boa-shell --out "$out/measure.json"
shell_suite() {
  "$tool" compat-run shell --runner "$1" --binary "$2" --test262 "$inputs/test262" \
    --suite "$inputs/suite" --max-cases 32 --out "$out/$1"
}
shell_suite boa target/debug/compat-boa-shell
shell_suite spidermonkey "$inputs/sm/js"
if [[ -n "${ECHEEWEB_D8:-}" ]]; then
  shell_suite d8 "$ECHEEWEB_D8"
fi
# Retain all configurations for diagnosis when a browser reports an
# incomplete case. Never override a nonzero adapter exit with a comparison.
failed=0
browser_suite() {
  local runner=$1 mode
  shift
  for mode in headless headed; do
    python -u "$here/browser/run.py" --runner "$runner" --mode "$mode" "$@" \
      --wpt "$inputs/wpt" --validator "$tool" --out "$out/$runner-$mode" --verbose || failed=1
  done
}
browser_suite echeeweb --backend boa --binary target/debug/echeeweb
browser_suite chrome --binary "$inputs/refs/chrome-linux64/chrome" --driver "$inputs/refs/chromedriver-linux64/chromedriver"
browser_suite firefox --binary "$inputs/refs/firefox/firefox" --driver "$inputs/refs/geckodriver"
python "$here/baseline.py" "$out"
exit "$failed"
