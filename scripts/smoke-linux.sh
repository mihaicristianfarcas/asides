#!/bin/bash
# Checks an installed asides on Linux, as after installing a package: on an X11 display of its own
# (Xvfb), the app starts and says it's running, `asides open` freezes the screen (a full-screen
# window of its overlay), and `asides quit` ends it. Settings and history of its own; the user's
# are untouched. Prints what it saw, and any problem the app logged.
#
#   scripts/smoke-linux.sh            the packages' copy (/usr/lib/asides/asides-app)
#   APP=~/.local/lib/asides/asides-app scripts/smoke-linux.sh    install.sh's copy
#
# Needs Xvfb, xdotool and dbus-run-session. How 2.2.0 was checked: guide/tested-2.2.0.md.
set -u
S=$(mktemp -d /tmp/asides-smoke.XXXX)
export XDG_CONFIG_HOME=$S/config XDG_DATA_HOME=$S/data XDG_STATE_HOME=$S/state XDG_CACHE_HOME=$S/cache ASIDES_HOME=$S/home
mkdir -p "$XDG_CONFIG_HOME" "$XDG_DATA_HOME" "$XDG_STATE_HOME" "$XDG_CACHE_HOME" "$ASIDES_HOME"
# Xvfb writes its display's number once it's ready (-displayfd), on a free one.
mkfifo "$S/ready"
Xvfb -displayfd 5 -screen 0 1280x800x24 5>"$S/ready" >/dev/null 2>&1 &
X=$!
trap 'kill $X 2>/dev/null' EXIT
read -r N <"$S/ready"
export DISPLAY=:$N
# asides says nothing when it's running, or when it has quit: its status is asked every 250 or 500 ms.
APP=${APP:-/usr/lib/asides/asides-app}
dbus-run-session -- bash -c '
  "$0" > "$1/app.log" 2>&1 &
  for _ in $(seq 1 60); do asides status 2>/dev/null | grep -q "is running" && break; sleep 0.5; done
  echo "status: $(asides status 2>&1 | head -1)"
  asides open >/dev/null 2>&1
  full=""
  for _ in $(seq 1 20); do
    for w in $(xdotool search --onlyvisible --name "" 2>/dev/null); do
      g=$(xdotool getwindowgeometry "$w" 2>/dev/null | grep -o "Geometry: [0-9x]*")
      [ "$g" = "Geometry: 1280x800" ] && full=$w
    done
    [ -n "$full" ] && break
    sleep 0.25
  done
  echo "frozen screen: ${full:+a full-screen window (}${full:-none}${full:+)}"
  xdotool key Escape
  asides quit >/dev/null 2>&1
  for _ in $(seq 1 20); do asides status 2>/dev/null | grep -q "is running" || break; sleep 0.25; done
  echo "after quit: $(asides status 2>&1 | head -1)"
' "$APP" "$S"
grep -h " ! \|panic" "$S"/state/asides/*.log 2>/dev/null | head -5
