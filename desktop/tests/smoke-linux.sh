#!/usr/bin/env bash
# Run inside a dedicated Xvfb display. Exercise GPUI, keyboard focus, the
# data worker and persistence by finding a saved title after a cold restart.
set -euo pipefail
unset WAYLAND_DISPLAY
export XDG_DATA_HOME
XDG_DATA_HOME=$(mktemp -d)
pid=
app=${1:?Pass the built executable}
daemon="$(dirname "$app")/sputnik-sync"
cleanup() {
  if [[ -n "$pid" ]]; then kill "$pid" 2>/dev/null || true; wait "$pid" || true; fi
  "$daemon" --stop
  rm -rf "$XDG_DATA_HOME"
}
trap cleanup EXIT

library="$XDG_DATA_HOME/notatnik/library.v1"
title="Sputnik smoke test"

launch() {
  "$1" &
  pid=$!
  window=$(timeout 45 xdotool search --onlyvisible --sync --pid "$pid" --name '^Sputnik$')
  xdotool windowfocus --sync "$window"
  # Let the initial snapshot finish even on slow software-rendered runners.
  for _ in {1..200}; do
    [[ -s "$library" ]] && break
    sleep 0.1
  done
  sleep 1
}

stop() {
  kill "$pid" 2>/dev/null || true
  wait "$pid" || true
  pid=
}

clipboard() {
  timeout 5 xclip -selection clipboard -t UTF8_STRING -o 2>/dev/null || true
}

saved_new_note() {
  launch "$app"
  local before after attempt
  before=$(sha256sum "$library" | cut -d' ' -f1)
  xdotool key ctrl+n
  sleep 0.5
  xdotool type --delay 60 "$title"
  sleep 0.3
  xdotool key ctrl+a ctrl+c
  sleep 0.3
  if [[ "$(clipboard)" == "$title" ]]; then
    # Ctrl+C leaves the title selected; Ctrl+S still reaches the notebook.
    for attempt in 1 2; do
      xdotool key ctrl+s
      for _ in {1..100}; do
        after=$(sha256sum "$library" | cut -d' ' -f1)
        [[ "$after" == "$before" ]] || break
        sleep 0.1
      done
      if [[ "$after" != "$before" ]]; then
        stop
        if flock -n "$XDG_DATA_HOME/notatnik/sync.lock" true; then
          echo "Sync service exited with the app" >&2
          return 1
        fi
        return 0
      fi
      # A slow software frame may have dropped the save shortcut.
      sleep 0.5
    done
  fi
  stop
  return 1
}

for attempt in {1..4}; do
  if saved_new_note; then break; fi
  echo "Create attempt $attempt did not save the note; retrying with fresh data" >&2
  "$daemon" --stop
  rm -rf "$XDG_DATA_HOME"
  mkdir -p "$XDG_DATA_HOME"
  if [[ "$attempt" == 4 ]]; then
    echo "Note was not saved to $library" >&2
    exit 1
  fi
done

launch "$app"
# Software-rendered runners can drop a keystroke while the search worker is
# busy. Retry the whole search flow from the list if the reopened title is not
# in the clipboard; Escape closes either the search modal or the opened note.
for attempt in {1..5}; do
  xdotool key ctrl+k
  sleep 0.8
  xdotool type --delay 80 "smoke"
  sleep 1.5
  xdotool key Return
  sleep 0.8
  xdotool key ctrl+a ctrl+c
  sleep 0.4
  copied=$(clipboard)
  [[ "$copied" != "$title" ]] || exit 0
  echo "Smoke attempt $attempt did not reopen the note (clipboard: ${copied:-<empty>})" >&2
  xdotool key Escape
  sleep 0.6
done
echo "Saved title missing from the reopened editor" >&2
exit 1
