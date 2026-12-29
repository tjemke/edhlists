#!/bin/sh
# Drive edh-scout's browser in a terminal of its own, for blind usability testing (see README.md
# here, and the workflow beside this folder, ../tui-blind-rating.js). Each tester gets its own virtual
# display, tmux server and copy of the deck database, so several can run at once.
#
#   ux.sh setup  RUN BINARY DECKS CACHE    tools, binary and data for a run in folder RUN
#   ux.sh tester RUN NAME COLS ROWS ARGS…   a tester's start.sh, keys.sh, look.sh in RUN/NAME
#                                           (UX_BIN=path: another build than setup's, to compare)
#   ux.sh start  RUN NAME                   (re)start NAME's app fresh, wait until it draws
#   ux.sh keys   RUN NAME KEY…              press keys (tmux names: c, Up, Enter, BTab, …)
#   ux.sh look   RUN NAME                   print the screen; save a screenshot, print its path
#   ux.sh stop   RUN [NAME]                 stop NAME's app and display (all of them without NAME)
#
# The app always runs --offline, from CACHE, with a fresh copy of DECKS as its deck database:
# nothing a tester does reaches EDHREC or outlives a restart.
set -eu

cmd=${1:?usage: ux.sh setup|tester|start|keys|look|stop RUN …}
RUN=${2:?RUN folder}
shift 2

tool() { echo "$RUN/bin/$1"; }

case $cmd in
setup)
  binary=${1:?BINARY}; decks=${2:?DECKS}; cache=${3:?CACHE}
  mkdir -p "$RUN/bin"
  # Each tool from PATH if it's there, else from nixpkgs.
  for t in tmux:tmux xterm:xterm import:imagemagick Xvfb:xorg.xvfb; do
    tool=${t%%:*}; pkg=${t#*:}
    if command -v "$tool" >/dev/null; then
      ln -sf "$(command -v "$tool")" "$RUN/bin/$tool"
    else
      for out in $(nix build --no-link --print-out-paths "nixpkgs#$pkg"); do
        [ -x "$out/bin/$tool" ] && ln -sf "$out/bin/$tool" "$RUN/bin/$tool"
      done
    fi
    [ -x "$RUN/bin/$tool" ] || { echo "no $tool on PATH, and nix couldn't get $pkg" >&2; exit 1; }
  done
  cp "$binary" "$RUN/bin/edh-scout"
  # A monospaced font the terminal can find: the system's, if fontconfig knows DejaVu Sans Mono,
  # else nixpkgs' (some systems' fontconfig has none).
  mkdir -p "$RUN/fonts/cache"
  if fc-list 2>/dev/null | grep -q "DejaVu Sans Mono"; then
    : > "$RUN/fonts/system"
  else
    fonts=$(nix build --no-link --print-out-paths nixpkgs#dejavu_fonts | head -1)
    printf '<?xml version="1.0"?><!DOCTYPE fontconfig SYSTEM "fonts.dtd">\n<fontconfig><dir>%s/share/fonts</dir><cachedir>%s/fonts/cache</cachedir></fontconfig>\n' \
      "$fonts" "$RUN" > "$RUN/fonts/fonts.conf"
  fi
  # tmux without its status line, so the app gets every row.
  echo "set -g status off" > "$RUN/tmux.conf"
  {
    echo "DECKS='$decks'"
    echo "CACHE='$cache'"
    echo "NEXT_DISPLAY=101"
  } > "$RUN/env"
  echo "set up $RUN"
  ;;

tester)
  name=${1:?NAME}; cols=${2:?COLS}; rows=${3:?ROWS}; shift 3
  . "$RUN/env"
  dir="$RUN/$name"
  mkdir -p "$dir/shots"
  # A display of its own: numbers handed out in order, one tester at a time.
  until mkdir "$RUN/.lock" 2>/dev/null; do sleep 0.1; done
  . "$RUN/env"
  display=$NEXT_DISPLAY
  sed -i "s/^NEXT_DISPLAY=.*/NEXT_DISPLAY=$((display + 1))/" "$RUN/env"
  rmdir "$RUN/.lock"
  {
    echo "COLS=$cols"
    echo "ROWS=$rows"
    echo "DISPLAY_NUM=$display"
    echo "BIN='${UX_BIN:-$RUN/bin/edh-scout}'"
  } > "$dir/env"
  printf '%s\n' "$@" > "$dir/args"
  here=$(cd "$(dirname "$0")" && pwd)/$(basename "$0")
  for c in start keys look; do
    printf '#!/bin/sh\nexec "%s" %s "%s" "%s" "$@"\n' "$here" "$c" "$RUN" "$name" > "$dir/$c.sh"
    chmod +x "$dir/$c.sh"
  done
  echo "$dir"
  ;;

start)
  name=${1:?NAME}
  . "$RUN/env"; dir="$RUN/$name"; . "$dir/env"
  sock="$dir/tmux.sock"
  "$(tool tmux)" -S "$sock" kill-server 2>/dev/null || true
  [ -f "$dir/xterm.pid" ] && kill "$(cat "$dir/xterm.pid")" 2>/dev/null || true
  rm -f "$sock"
  # The display, once, big enough for any size at the font below (~7x13 px a cell).
  if ! [ -f "$dir/xvfb.pid" ] || ! kill -0 "$(cat "$dir/xvfb.pid")" 2>/dev/null; then
    setsid "$(tool Xvfb)" ":$DISPLAY_NUM" -screen 0 2600x1600x24 -nolisten tcp >/dev/null 2>&1 &
    echo $! > "$dir/xvfb.pid"
    sleep 1
  fi
  rm -rf "$dir/state"; mkdir -p "$dir/state"
  cp --reflink=auto "$DECKS" "$dir/state/decks.sqlite"
  set --
  while IFS= read -r a; do set -- "$@" "$a"; done < "$dir/args"
  app=$(printf "'%s' " "$BIN" "$@" --offline --cache-dir "$CACHE" --state-dir "$dir/state")
  "$(tool tmux)" -f "$RUN/tmux.conf" -S "$sock" new-session -d -x "$COLS" -y "$ROWS" "$app"
  if [ -f "$RUN/fonts/fonts.conf" ]; then export FONTCONFIG_FILE="$RUN/fonts/fonts.conf"; fi
  DISPLAY=":$DISPLAY_NUM" setsid "$(tool xterm)" -geometry "${COLS}x${ROWS}+0+0" -fa "DejaVu Sans Mono" -fs 8 \
    -e sh -c "echo \$WINDOWID > '$dir/window'; exec '$(tool tmux)' -S '$sock' attach" >/dev/null 2>&1 &
  echo $! > "$dir/xterm.pid"
  # Until the app has drawn its frame (or 30 s).
  i=0
  while [ $i -lt 60 ]; do
    "$(tool tmux)" -S "$sock" capture-pane -p 2>/dev/null | grep -q '[┌╭]' && break
    sleep 0.5; i=$((i + 1))
  done
  sleep 1
  echo started
  ;;

keys)
  name=${1:?NAME}; shift
  sock="$RUN/$name/tmux.sock"
  for k in "$@"; do "$(tool tmux)" -S "$sock" send-keys "$k"; sleep 0.25; done
  sleep 0.6
  ;;

look)
  name=${1:?NAME}
  dir="$RUN/$name"; . "$dir/env"
  "$(tool tmux)" -S "$dir/tmux.sock" capture-pane -p
  n=$(ls "$dir/shots" | wc -l)
  shot="$dir/shots/$(printf %03d "$n").png"
  DISPLAY=":$DISPLAY_NUM" "$(tool import)" -window "$(cat "$dir/window")" "$shot" 2>/dev/null
  echo "screenshot: $shot"
  ;;

stop)
  for dir in "$RUN"/${1:-*}/; do
    [ -f "$dir/env" ] || continue
    "$(tool tmux)" -S "$dir/tmux.sock" kill-server 2>/dev/null || true
    for p in xterm xvfb; do
      [ -f "$dir/$p.pid" ] && kill "$(cat "$dir/$p.pid")" 2>/dev/null || true
      rm -f "$dir/$p.pid"
    done
    rm -rf "$dir/state"
  done
  ;;

*) echo "unknown command $cmd" >&2; exit 2 ;;
esac
