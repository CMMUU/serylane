#!/bin/bash
# Run under xvfb-run. Weston's headless backend has no wl_seat on Ubuntu 24.04.
set -euo pipefail
XDG_RUNTIME_DIR=$(mktemp -d)
export XDG_RUNTIME_DIR WAYLAND_DISPLAY=gpui-qa XDG_SESSION_TYPE=wayland
weston --backend=x11-backend.so --socket=gpui-qa --idle-time=0 --width=1440 --height=900 &
pid=$!
trap 'kill "$pid" 2>/dev/null || true' EXIT
for _ in {1..50}; do
  if test -S "$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY"; then break; fi
  sleep .2
done
test -S "$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY"
unset DISPLAY
wayland-info >"$XDG_RUNTIME_DIR/interfaces"
grep wl_seat "$XDG_RUNTIME_DIR/interfaces"
python preview.py smoke
python preview.py visible
