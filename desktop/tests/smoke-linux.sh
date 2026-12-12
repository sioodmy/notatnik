#!/usr/bin/env bash
# Run inside a dedicated Xvfb display. Exercise GPUI, keyboard focus, the
# data worker and persistence by finding a saved title after a cold restart.
set -euo pipefail
unset WAYLAND_DISPLAY
export XDG_DATA_HOME
XDG_DATA_HOME=$(mktemp -d)
pid=
cleanup() {
  if [[ -n "$pid" ]]; then kill "$pid" 2>/dev/null || true; wait "$pid" || true; fi
  rm -rf "$XDG_DATA_HOME"
}
trap cleanup EXIT

launch() {
  "$1" &
  pid=$!
  window=$(timeout 45 xdotool search --onlyvisible --sync --pid "$pid" --name '^Notatnik$')
  xdotool windowfocus --sync "$window"
  sleep 1
}

app=${1:?Pass the built executable}
title="Notatnik smoke test"
launch "$app"
xdotool key ctrl+n
sleep 0.3
xdotool type "$title"
xdotool key ctrl+s
sleep 1
kill "$pid"
wait "$pid" || true
pid=

launch "$app"
xdotool key ctrl+k
sleep 0.3
xdotool type "smoke"
sleep 0.6
xdotool key Return
sleep 0.3
xdotool key ctrl+a ctrl+c
copied=$(timeout 5 xclip -selection clipboard -o)
[[ "$copied" == "$title" ]]
