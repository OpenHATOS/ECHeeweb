#!/usr/bin/env bash
# Capture a screenshot of the real ECHeeweb window, without touching the
# user's desktop session.
#
# Mutter (GNOME) does not allow other programs to read the screen. Instead,
# this script starts a private headless Weston compositor on its own socket
# and runtime directory, runs the browser as a client of that compositor, and
# captures the compositor output with weston-screenshooter.
#
# usage: window-screenshot.sh URL OUT.png [SECONDS_TO_WAIT] [WIDTH] [HEIGHT]
set -euo pipefail

url=${1:?usage: window-screenshot.sh URL OUT.png [SECONDS] [WIDTH] [HEIGHT]}
out=$(realpath -m "${2:?usage: window-screenshot.sh URL OUT.png}")
wait_s=${3:-8}
width=${4:-1280}
height=${5:-900}
bin=${ECHEEWEB_BIN:-./target/release/echeeweb}

rt=$(mktemp -d /tmp/echeeweb-wl.XXXXXX)
chmod 700 "$rt"
sock=echeeweb-test
export XDG_RUNTIME_DIR=$rt
unset DISPLAY

cleanup() {
    kill "${app_pid:-}" "${weston_pid:-}" 2>/dev/null || true
    wait 2>/dev/null || true
    rm -rf "$rt"
}
trap cleanup EXIT

weston --backend=headless --renderer=pixman --shell=kiosk --no-config \
    --width="$width" --height="$height" --socket="$sock" --idle-time=0 \
    --debug >"$rt/weston.log" 2>&1 &
weston_pid=$!

for _ in $(seq 1 50); do
    [ -S "$rt/$sock" ] && break
    sleep 0.1
done
[ -S "$rt/$sock" ] || { echo "weston did not start" >&2; cat "$rt/weston.log" >&2; exit 1; }

WAYLAND_DISPLAY=$sock "$bin" "$url" >"$rt/app.log" 2>&1 &
app_pid=$!

sleep "$wait_s"
kill -0 "$app_pid" 2>/dev/null || { echo "browser exited early" >&2; cat "$rt/app.log" >&2; exit 1; }

# weston-screenshooter writes wayland-screenshot-*.png into the current directory.
(cd "$rt" && WAYLAND_DISPLAY=$sock weston-screenshooter) >"$rt/shot.log" 2>&1 || {
    cat "$rt/shot.log" >&2
    exit 1
}
shots=("$rt"/wayland-screenshot-*.png)
[ -e "${shots[0]}" ] || { echo "weston-screenshooter wrote no file" >&2; cat "$rt/shot.log" >&2; exit 1; }
# The file names hold a timestamp, so the last match is the newest.
shot=${shots[-1]}
mkdir -p "$(dirname "$out")"
cp "$shot" "$out"
echo "saved $out"
