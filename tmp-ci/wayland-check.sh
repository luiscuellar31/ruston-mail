#!/usr/bin/env bash
# Temporary: runs the desktop app in demo mode under headless Weston, takes a
# screenshot of it and runs the D29 probe (a minimized window goes on checking).
#   wayland-check.sh <folder with the builds> <folder for the results>
set -u
bins=$1
out=$2
mkdir -p "$out"
runtime="$(mktemp -d)"
chmod 700 "$runtime"
export XDG_RUNTIME_DIR="$runtime"
export LIBGL_ALWAYS_SOFTWARE=1
unset DISPLAY

weston --version > "$out/versions.txt" 2>&1
fc-match "emoji" >> "$out/versions.txt" 2>&1

# Starts the app with a home and a runtime folder of its own; the
# compositor's socket is named by its full path.
start_app() { # <build> <log>
  local home own
  home="$(mktemp -d)"
  own="$(mktemp -d)"
  chmod 700 "$own"
  mkdir -p "$home/Downloads"
  HOME="$home" XDG_RUNTIME_DIR="$own" WAYLAND_DISPLAY="$runtime/wl-weston" RUSTON_DEMO=1 \
    "$bins/$1" > "$2" 2>&1 &
  app=$!
}

weston --backend=headless --renderer=gl --width=1280 --height=800 \
  --socket=wl-weston --debug --idle-time=0 > "$out/weston.log" 2>&1 &
weston=$!
for _ in $(seq 1 150); do
  [ -S "$runtime/wl-weston" ] && break
  sleep 0.2
done
[ -S "$runtime/wl-weston" ] || echo "weston did not start" | tee -a "$out/problems.txt"

start_app ruston-base "$out/frame.log"
sleep 20
kill -0 "$app" 2>/dev/null || echo "frame: the app is not running" | tee -a "$out/problems.txt"
(cd "$out" && WAYLAND_DISPLAY="$runtime/wl-weston" weston-screenshooter >> "$out/frame.log" 2>&1)
mv "$out"/wayland-screenshot-*.png "$out/frame.png" 2>/dev/null ||
  echo "frame: no screenshot" | tee -a "$out/problems.txt"
kill "$app" 2>/dev/null
wait "$app" 2>/dev/null

# D29: does the automatic refresh go on once the window is minimized?
start_app ruston-d29 "$out/d29-weston.log"
sleep 230
kill -0 "$app" 2>/dev/null || echo "d29: the app is not running" | tee -a "$out/problems.txt"
{
  echo "== D29 on weston"
  grep '^D29' "$out/d29-weston.log" || echo "(no D29 lines)"
} | tee "$out/d29.txt"
kill "$app" "$weston" 2>/dev/null
echo "== frame.log"; tail -20 "$out/frame.log"
echo "== d29 log, other lines"; grep -v '^D29' "$out/d29-weston.log" | tail -20
cat "$out/problems.txt" 2>/dev/null
exit 0
