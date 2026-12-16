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
  window=$(timeout 45 xdotool search --onlyvisible --sync --pid "$pid" --name '^Sputnik$')
  xdotool windowfocus --sync "$window"
  sleep 1
}

app=${1:?Pass the built executable}
title="Sputnik smoke test"
launch "$app"
xdotool key ctrl+n
sleep 0.3
xdotool type "$title"
xdotool key ctrl+s
# Software-rendered CI runners need time to flush the save through the data worker.
sleep 2
kill "$pid"
wait "$pid" || true
pid=

launch "$app"
xdotool key ctrl+k
sleep 0.5
xdotool type "smoke"
# Wait for the async search reply before accepting; a slow software frame must
# not make Return get dropped while the search is still pending.
sleep 1.5
xdotool key Return
sleep 0.5
for attempt in {1..30}; do
  xdotool key ctrl+a ctrl+c
  sleep 0.3
  copied=$(timeout 2 xclip -selection clipboard -t UTF8_STRING -o 2>/dev/null || true)
  [[ "$copied" != "$title" ]] || exit 0
  # If the clipboard still holds the query, the search modal is still open
  # because Return arrived while the worker was busy. Retry it.
  if [[ -n "$copied" && "$copied" == "smoke" ]]; then
    sleep 0.4
    xdotool key Return
    sleep 0.5
  fi
done
echo "Saved title missing from the reopened editor" >&2
exit 1
