#!/usr/bin/env bash
# auga-lens -- verify the overlays in a headless wlroots session
#
# SPDX-License-Identifier: MIT
# Copyright © 2026 Josep Bigorra <jjbigorra@gmail.com>
#
#   scripts/headless-check.sh [--no-build] [--keep]
#
# Runs AugaLens inside a headless cage session (wlroots' headless backend, so a
# real layer-shell compositor with no GPU) over a flat backdrop with one known
# colour square in the middle, and reads the pixels back with grim.  What it
# checks:
#
#   - the volume/brightness card appears, has the accent bar, and its one-shot
#     process exits on its own
#   - the lens magnifies the square, dims the rest, draws its rim and readout,
#     and closes on Escape
#   - the full-screen zoom draws the square three times as wide, and a wheel-
#     sized key press zooms it in
#   - the picker draws the pixel grid (and g turns it off), copies the colour
#     under its crosshair through #:copy-command, prints it, and closes on c
#   - the resident daemon reads key events from #:input-devices, draws the key
#     HUD, hides it when a save turns the HUD off, answers a forwarded --osd,
#     re-themes on a save, refuses a broken save with --reload exiting 1, and
#     stops on --quit
#   - the now-playing card: a fake MPRIS player on the private session bus
#     changes a track, and the daemon watching it draws the card; the same
#     track announced again draws nothing; a forwarded --osd media and a
#     player that pauses both draw a card
#
# Needs cage, grim, ImageMagick (magick), wtype, dbus-run-session and python3
# with its dbus module (the fake player), a display with layer-shell support
# (cage is the one here), and a built binary.  The session bus and every XDG
# directory are private to the run, so nothing on the desktop this was started
# from is touched.
#
# cage is a kiosk compositor: it places a layer surface at the top-left of the
# output whatever its anchors and margins say.  The pixels below are therefore
# checked where the surfaces land; anchors and margins are the compositor's
# job and are what a sway, Hyprland or niri session draws.

set -euo pipefail
unset CDPATH

self=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/$(basename "${BASH_SOURCE[0]}")

cd "$(dirname "${BASH_SOURCE[0]}")/.."
root=$PWD

# A session of our own: the single-instance GApplication talks over the
# session bus, and a run must never be forwarded to a daemon of the caller's.
# This comes before the options are read so that they still reach the copy of
# this script dbus-run-session starts.
if [[ -z "${AUGA_LENS_CHECK_SESSION:-}" ]]; then
  AUGA_LENS_CHECK_SESSION=1 exec dbus-run-session -- "$self" "$@"
fi

keep=0
build=1

while [[ $# -gt 0 ]]; do
  case "$1" in
    --no-build)
      build=0
      shift
      ;;
    --keep)
      keep=1
      shift
      ;;
    -h|--help)
      sed -n '3,35p' "$self" | sed 's/^# \{0,1\}//'
      exit 0
      ;;
    *)
      printf 'headless-check: unknown option %s\n' "$1" >&2
      exit 2
      ;;
  esac
done

for tool in cage grim magick wtype dbus-run-session python3; do
  command -v "$tool" >/dev/null 2>&1 || {
    printf 'headless-check: %s is missing\n' "$tool" >&2
    exit 2
  }
done

if [[ $build -eq 1 ]]; then
  cargo build --locked --bin auga-lens
fi

binary=$root/target/debug/auga-lens
[[ -x "$binary" ]] || {
  printf 'headless-check: %s is missing; run without --no-build first\n' "$binary" >&2
  exit 1
}

work=$(mktemp -d)
cage_pid=
daemon_pid=
player_pid=

cleanup() {
  if [[ -n "$daemon_pid" ]]; then
    kill "$daemon_pid" 2>/dev/null || true
  fi
  if [[ -n "$player_pid" ]]; then
    kill "$player_pid" 2>/dev/null || true
  fi
  if [[ -n "$cage_pid" ]]; then
    # cage does not let go of its child on SIGTERM, and its child sleeps: take
    # the whole process group down, and insist.
    kill -TERM -- "-$cage_pid" 2>/dev/null || kill -TERM "$cage_pid" 2>/dev/null || true
    sleep 0.2
    kill -KILL -- "-$cage_pid" 2>/dev/null || kill -KILL "$cage_pid" 2>/dev/null || true
  fi
  if [[ $keep -eq 1 ]]; then
    printf 'headless-check: kept %s\n' "$work"
  else
    rm -rf "$work"
  fi
}
trap cleanup EXIT

mkdir -p "$work/run" "$work/config" "$work/home" "$work/cache" "$work/data"
chmod 700 "$work/run"

export HOME=$work/home
export XDG_RUNTIME_DIR=$work/run
export XDG_CONFIG_HOME=$work/config
export XDG_CACHE_HOME=$work/cache
export XDG_DATA_HOME=$work/data
export GDK_BACKEND=wayland
export WAYLAND_DISPLAY=wayland-0
export AUGA_LENS_SCHEME_DIR=$root/scheme

fail() {
  printf 'headless-check: FAIL: %s\n' "$*" >&2
  for log in "$work"/*.err "$work"/*.log; do
    [[ -s "$log" ]] || continue
    printf -- '--- %s ---\n' "${log##*/}" >&2
    tail -n 20 "$log" >&2
  done
  exit 1
}

ok() { printf '  ok  %s\n' "$*"; }

# ---- The backdrop -----------------------------------------------------------

# A flat backdrop with one 40x40 square in the middle: the square is what the
# lens, the zoom and the picker have to magnify, and the colour they have to
# copy.
magick -size 1280x720 xc:'#202733' -fill '#ffd166' \
  -draw 'rectangle 620,340 659,379' "$work/backdrop.png"

# ---- The settings the run uses ----------------------------------------------

# A solid card colour and a solid accent make the cards findable by colour:
# #123456 is the card, #ff00ff the accent bar, modifier pills and rim.
write_settings() { # FILE INPUT_DEVICES [ACCENT] [KEY_HUD] [OUTPUT] [STYLE_CSS] [MPRIS_PLAYER]
  local file=$1 devices=$2 accent=${3:-"#ff00ff"} keyhud=${4:-"#t"}
  local output=${5:-} stylesheet=${6:-} mpris=${7:-}
  local newline=$'\n' extra="" watching="#f"

  if [[ -n "$output" ]]; then
    extra+=" #:output \"$output\"$newline"
  fi

  if [[ -n "$stylesheet" ]]; then
    extra+=" #:style-css \"$stylesheet\"$newline"
  fi

  # Follow one player of the check's own, so a player the machine running the
  # check happens to have on the bus is not the one the cards are about.
  if [[ -n "$mpris" ]]; then
    watching="#t"
    extra+=" #:media-player \"$mpris\"$newline"
  fi

  # A settings file is written beside itself and renamed into place, the way an
  # editor saves: the watch must never see the empty file a truncating write
  # leaves for a moment, because an empty file is - by design - the defaults.
  cat >"$file.tmp" <<SCHEME
(use-modules (auga-lens config))
(auga-lens!
 #:foreground "#ffffff"
 #:background "#123456"
 #:accent "$accent"
 #:opacity 1.0
 #:radius 0
 #:margin 12
 #:top-margin 12
 #:osd-position 'top-right
 #:osd-size 240
 #:osd-timeout 1500
 #:key-hud? $keyhud
 #:key-hud-position 'bottom-center
 #:key-hud-size 28
 #:key-hud-timeout 1600
 #:watch-brightness? #f
 #:watch-volume? #f
 #:watch-media? $watching
 #:lens-size 220
 #:lens-zoom 3
 #:lens-shape 'circle
 #:lens-border 3
 #:lens-dim 0.35
 #:lens-crosshair? #t
 #:zoom-factor 3
 #:zoom-min 1.25
 #:zoom-max 8
 #:zoom-step 0.5
 #:picker-zoom 12
 #:picker-grid? #t
 #:picker-format 'hex
 #:copy-command "$work/copy.sh"$extra
 #:input-devices "$devices")
SCHEME
  mv "$file.tmp" "$file"
}

cat >"$work/copy.sh" <<'SH'
#!/usr/bin/env bash
# What #:copy-command runs: the colour arrives on stdin.
cat >"$AUGA_LENS_CHECK_COPY"
SH
chmod +x "$work/copy.sh"
export AUGA_LENS_CHECK_COPY=$work/copied

# One `struct input_event` of a 64-bit kernel: 16 bytes of timeval, then the
# type (EV_KEY is 1), the code and the value (1 pressed, 0 released).
event_record() { # CODE VALUE
  printf '\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x01\x00'
  printf "\\$(printf '%03o' $(( $1 & 255 )))\\$(printf '%03o' $(( ($1 >> 8) & 255 )))"
  printf "\\$(printf '%03o' $(( $2 & 255 )))\\$(printf '%03o' $(( ($2 >> 8) & 255 )))\\0\\0"
}

# Ctrl, Shift and A, held down and never released: the HUD keeps showing them
# until a save turns it off, which is what the daemon part of the check wants.
{ event_record 29 1; event_record 42 1; event_record 30 1; } >"$work/keys.events"
[[ "$(wc -c <"$work/keys.events")" -eq 72 ]] || fail "the event stream is not three records"

settings=$work/settings.scm
write_settings "$settings" "$work/keys.events"

# ---- The compositor ---------------------------------------------------------

# The compositor runs in a session of its own (where setsid is there to make
# one) so that its whole group -- cage, the shell it starts and the backdrop
# player -- can be taken down together when the run ends.
cage_command=(
  env WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman
  cage -- sh -c 'mpv --really-quiet --no-config --fs --loop=inf --no-audio \
    --no-osc --no-input-default-bindings --no-border "$1" >"$2/mpv.log" 2>&1 &
    sleep 600' sh "$work/backdrop.png" "$work"
)

if command -v setsid >/dev/null 2>&1; then
  setsid "${cage_command[@]}" >"$work/cage.log" 2>&1 &
else
  "${cage_command[@]}" >"$work/cage.log" 2>&1 &
fi
cage_pid=$!

pixel() { # FILE X Y
  magick "$1" -format "%[hex:p{$2,$3}]" info: 2>/dev/null || true
}

# The number of pixels of one exact colour, or 0.
colour_count() { # FILE HEX
  local count
  count=$( (magick "$1" -format %c histogram:info:- 2>/dev/null || true) |
    grep -i "#$2" | awk -F: '{print $1}' | tr -d ' ' | head -n 1 || true)
  printf '%s' "${count:-0}"
}

expect_pixel() { # FILE X Y HEX LABEL
  local got
  got=$(pixel "$1" "$2" "$3")
  [[ ${got^^} == ${4^^} ]] || fail "$5: pixel ($2,$3) is ${got:-missing}, expected $4"
  ok "$5"
}

# Screenshot until the pixel at X,Y has the expected colour, or fail.  The
# compositor and GTK need a moment to map a surface; polling for the first
# pixel is what makes the check independent of how loaded the machine is.
wait_pixel() { # FILE X Y HEX LABEL [TRIES]
  local tries=${6:-25} i
  for i in $(seq 1 "$tries"); do
    grim "$1" 2>/dev/null || true
    if [[ "$(pixel "$1" "$2" "$3")" == "$4" ]]; then
      ok "$5"
      return 0
    fi
    sleep 0.2
  done
  fail "$5: pixel ($2,$3) never became $4"
}

wait_colour() { # FILE HEX MIN LABEL [TRIES]
  local tries=${5:-25} i count=0
  for i in $(seq 1 "$tries"); do
    grim "$1" 2>/dev/null || true
    count=$(colour_count "$1" "$2")
    if [[ "$count" -ge "$3" ]]; then
      ok "$4"
      return 0
    fi
    sleep 0.2
  done
  fail "$4: fewer than $3 pixels of #$2 ever appeared (last: $count)"
}

wait_gone() { # PID LABEL [TRIES]
  local pid=$1 label=$2 tries=${3:-25} i rc=0
  for i in $(seq 1 "$tries"); do
    kill -0 "$pid" 2>/dev/null || break
    sleep 0.1
  done
  if kill -0 "$pid" 2>/dev/null; then
    kill "$pid" 2>/dev/null || true
    fail "$label: still running"
  fi
  wait "$pid" || rc=$?
  [[ $rc -eq 0 ]] || fail "$label: exited $rc"
  ok "$label"
}

# Send a key to the overlay until its process exits.  A compositor may take a
# moment to hand the keyboard to a surface that has just appeared, so a press
# that lands in that moment is sent again, the way a second press would be in
# a real session; an overlay that ignores the key altogether still fails.
close_with() { # PID LABEL WYPE-ARGS...
  local pid=$1 label=$2 attempt i rc
  shift 2
  for attempt in 1 2 3 4; do
    wtype "$@" >/dev/null 2>&1 || true
    for i in $(seq 1 12); do
      kill -0 "$pid" 2>/dev/null || break
      sleep 0.1
    done
    if ! kill -0 "$pid" 2>/dev/null; then
      rc=0
      wait "$pid" || rc=$?
      [[ $rc -eq 0 ]] || fail "$label: exited $rc"
      ok "$label"
      return 0
    fi
  done
  kill "$pid" 2>/dev/null || true
  fail "$label: still running after $attempt key presses"
}

# Wait for the backdrop to be on screen.
wait_pixel "$work/backdrop.png" 640 360 FFD166 "the backdrop draws the square"
expect_pixel "$work/backdrop.png" 100 100 202733 "the backdrop is flat around it"

# ---- The volume/brightness card, one-shot -----------------------------------

"$binary" --config "$settings" --osd volume 40 >"$work/osd.out" 2>"$work/osd.err" &
osd_pid=$!

wait_colour "$work/osd.png" 123456 20000 "the OSD card is drawn"
[[ "$(colour_count "$work/osd.png" FF00FF)" -ge 100 ]] ||
  fail "the OSD card has no accent bar"
ok "the OSD card has its accent bar"

wait_gone "$osd_pid" "the one-shot OSD exits when its card is gone" 40

grim "$work/osd-after.png" 2>/dev/null || true
[[ "$(colour_count "$work/osd-after.png" 123456)" -eq 0 ]] ||
  fail "the OSD card stayed on screen after its process exited"
ok "the OSD card is gone after its timeout"

# ---- The lens ---------------------------------------------------------------

"$binary" --config "$settings" --lens >"$work/lens.out" 2>"$work/lens.err" &
lens_pid=$!

# The lens starts at the middle of the output until the pointer moves, and at
# three times the yellow square covers the whole lens: the point 40 logical
# pixels to the left of the centre is inside it.
wait_pixel "$work/lens.png" 600 360 FFD166 "the lens magnifies the square"
expect_pixel "$work/lens.png" 100 100 151921 "the rest of the output is dimmed"
expect_pixel "$work/lens.png" 530 360 FF00FF "the lens rim is the accent colour"
[[ "$(colour_count "$work/lens.png" 123456)" -ge 2000 ]] ||
  fail "the lens readout chip is missing"
ok "the lens readout chip is drawn"

close_with "$lens_pid" "the lens closes on Escape" -k Escape

# A capture and the overlay it feeds share one monitor: a named connector that
# is connected is captured by name, and a name nothing answers to falls back to
# the display's first monitor with a line saying so.
write_settings "$work/lens-output.scm" "$work/keys.events" "#ff00ff" "#f" "HEADLESS-1"
"$binary" --config "$work/lens-output.scm" --lens >"$work/lens-output.out" 2>"$work/lens-output.err" &
lens_pid=$!

wait_pixel "$work/lens-output.png" 600 360 FFD166 "the lens captures the output #:output names"
close_with "$lens_pid" "the named-output lens closes on Escape" -k Escape

write_settings "$work/lens-missing.scm" "$work/keys.events" "#ff00ff" "#f" "NO-SUCH-OUTPUT"
"$binary" --config "$work/lens-missing.scm" --lens >"$work/lens-missing.out" 2>"$work/lens-missing.err" &
lens_pid=$!

wait_pixel "$work/lens-missing.png" 600 360 FFD166 "a missing #:output falls back to the first monitor"
grep -q "output 'NO-SUCH-OUTPUT' is not connected" "$work/lens-missing.err" ||
  fail "the fallback from a missing #:output was not reported"
ok "a missing #:output says which connector it fell back to"
close_with "$lens_pid" "the fallback lens closes on Escape" -k Escape

# ---- The full-screen zoom ---------------------------------------------------

"$binary" --config "$settings" --zoom 3 >"$work/zoom.out" 2>"$work/zoom.err" &
zoom_pid=$!

# Zoom 3 around the centre puts the square's edges at 580 and 700.
wait_pixel "$work/zoom.png" 585 360 FFD166 "zoom 3 draws the square wider"
expect_pixel "$work/zoom.png" 575 360 202733 "the square starts where 3x says"
expect_pixel "$work/zoom.png" 695 360 FFD166 "the square ends at 700"
expect_pixel "$work/zoom.png" 705 360 202733 "past the square is the backdrop"

# One + key press adds the configured zoom-step (0.5): 3.5x moves the left
# edge to 570.  The press is repeated only while the pixel says it did not
# arrive, so a key lost while the compositor hands over the keyboard cannot
# zoom twice.
sleep 0.5
for attempt in 1 2 3 4; do
  wtype -k plus >/dev/null 2>&1 || true
  sleep 0.5
  grim "$work/zoom-in.png" 2>/dev/null || true
  [[ "$(pixel "$work/zoom-in.png" 575 360)" == FFD166 ]] && break
done
expect_pixel "$work/zoom-in.png" 575 360 FFD166 "a + press zooms the full-screen zoom in"
expect_pixel "$work/zoom-in.png" 565 360 202733 "and the edge moves with it"

close_with "$zoom_pid" "the zoom closes on q" q

# ---- The colour picker ------------------------------------------------------

rm -f "$work/copied"
"$binary" --config "$settings" --pick >"$work/pick.out" 2>"$work/pick.err" &
pick_pid=$!

# The picker's grid draws a line through the middle of the lens, so the YELLOW
# is sampled a pixel off both grid lines and clear of the crosshair.
wait_pixel "$work/pick.png" 602 358 FFD166 "the picker magnifies the square"

# The grid is drawn in the foreground over the captured pixels: turning it off
# with g leaves fewer colours inside the lens.  As with +, a press is repeated
# only while the picture says it did not arrive.
grid_on=$(magick "$work/pick.png" -crop 200x200+540+260 +repage -format '%k' info: 2>/dev/null || true)
sleep 0.5
grid_off=$grid_on
for attempt in 1 2 3 4; do
  wtype g >/dev/null 2>&1 || true
  sleep 0.5
  grim "$work/pick-nogrid.png" 2>/dev/null || true
  grid_off=$(magick "$work/pick-nogrid.png" -crop 200x200+540+260 +repage -format '%k' info: 2>/dev/null || true)
  [[ "${grid_on:-0}" -gt "${grid_off:-0}" ]] && break
done
[[ "${grid_on:-0}" -gt "${grid_off:-0}" ]] ||
  fail "g did not turn the pixel grid off ($grid_on colours with it, $grid_off without)"
ok "the picker draws the pixel grid, and g turns it off ($grid_on -> $grid_off colours)"

close_with "$pick_pid" "the picker copies on c and closes" c

[[ "$(cat "$work/copied" 2>/dev/null)" == "#ffd166" ]] ||
  fail "#:copy-command received '$(cat "$work/copied" 2>/dev/null)', expected #ffd166"
ok "#:copy-command received the colour under the crosshair"
grep -qx '#ffd166' "$work/pick.out" ||
  fail "the picker printed '$(cat "$work/pick.out")', expected #ffd166"
ok "the picker printed the colour on stdout"

# ---- The resident daemon ----------------------------------------------------

"$binary" --config "$settings" >"$work/daemon.out" 2>"$work/daemon.err" &
daemon_pid=$!

# The key events in #:input-devices are Ctrl, Shift and A held down: the HUD
# shows them as two modifier pills and one key pill.
wait_colour "$work/keyhud.png" 123456 1000 "the key HUD is drawn from #:input-devices"
# The modifier pill is the accent at ninety percent over the card: #ff00ff
# over #123456 blends to #e805ee (or #e705ee with the other rounding).
modifier_pixels=$(( $(colour_count "$work/keyhud.png" E805EE) + $(colour_count "$work/keyhud.png" E705EE) ))
[[ "$modifier_pixels" -ge 100 ]] ||
  fail "the key HUD has no modifier pills (found $modifier_pixels accent pixels)"
ok "the key HUD paints the held modifiers in the accent colour"
[[ "$(colour_count "$work/keyhud.png" FFFFFF)" -ge 100 ]] ||
  fail "the key HUD has no key text"
ok "the key HUD prints the key names"

grep -q "auga-lens: settings from" "$work/daemon.err" ||
  fail "the daemon did not read the settings file"
grep -q "key HUD listening to 1 input device(s)" "$work/daemon.err" ||
  fail "the daemon did not read the named input device"
ok "the daemon read its settings and its named input device"

# A save that turns the HUD off hides it: the file is watched.
sed 's/#:key-hud? #t/#:key-hud? #f/' "$settings" >"$work/settings.tmp"
mv "$work/settings.tmp" "$settings"
for i in $(seq 1 25); do
  [[ "$(grep -c "auga-lens: settings from" "$work/daemon.err")" -ge 2 ]] && break
  sleep 0.2
done
[[ "$(grep -c "auga-lens: settings from" "$work/daemon.err")" -ge 2 ]] ||
  fail "the daemon did not reload on a save"
grim "$work/daemon-after.png" 2>/dev/null || true
[[ "$(colour_count "$work/daemon-after.png" 123456)" -eq 0 ]] ||
  fail "the key HUD stayed on screen after a save turned it off"
ok "a save reloads the settings and hides the key HUD"

# A forwarded --osd is drawn by the daemon, not by the process that asked.
"$binary" --osd brightness 70 >"$work/forward.out" 2>"$work/forward.err" ||
  fail "the forwarded --osd exited non-zero"
wait_colour "$work/forward.png" 123456 20000 "the daemon draws a forwarded --osd card"
[[ "$(colour_count "$work/forward.png" FF00FF)" -ge 100 ]] ||
  fail "the forwarded card has no accent bar"
ok "the forwarded card has its accent bar"

# A save that changes the accent re-themes the running daemon: the next card
# is drawn in the new colour and not the old one.
sed -e 's/#:accent "#ff00ff"/#:accent "#00ff00"/' "$settings" >"$work/settings.tmp"
mv "$work/settings.tmp" "$settings"
for i in $(seq 1 25); do
  [[ "$(grep -c "auga-lens: settings from" "$work/daemon.err")" -ge 3 ]] && break
  sleep 0.2
done
[[ "$(grep -c "auga-lens: settings from" "$work/daemon.err")" -ge 3 ]] ||
  fail "the daemon did not reload after the accent changed"
# Let the card the previous command drew time out first.
for i in $(seq 1 25); do
  grim "$work/wait.png" 2>/dev/null || true
  [[ "$(colour_count "$work/wait.png" 123456)" -eq 0 ]] && break
  sleep 0.2
done
"$binary" --osd brightness 50 >/dev/null 2>&1 ||
  fail "the second forwarded --osd exited non-zero"
wait_colour "$work/rethemed.png" 123456 20000 "the daemon draws a second card"
[[ "$(colour_count "$work/rethemed.png" 00FF00)" -ge 100 ]] ||
  fail "the reloaded accent is not on the card"
[[ "$(colour_count "$work/rethemed.png" FF00FF)" -eq 0 ]] ||
  fail "the old accent is still on the card"
ok "a save re-themes the daemon: the card wears the new accent"

# A save that raises is reported, --reload exits 1, and the daemon stays.
printf '(use-modules (auga-lens config))\n(auga-lens! #:lens-shape (list\n' >"$work/broken.tmp"
mv "$work/broken.tmp" "$settings"
sleep 0.6
kill -0 "$daemon_pid" 2>/dev/null || fail "the daemon died on a broken save"
rc=0
"$binary" --reload >/dev/null 2>"$work/reload.err" || rc=$?
[[ $rc -eq 1 ]] || fail "--reload on a broken save exited $rc, expected 1"
ok "a broken save is reported and --reload exits 1"
grep -q "Scheme raised an exception" "$work/daemon.err" ||
  fail "the daemon did not report the broken save"

# The good file comes back and the daemon keeps working.
write_settings "$settings" "$work/keys.events" "#00ff00" "#f"
rc=0
for i in $(seq 1 25); do
  "$binary" --reload >/dev/null 2>&1 && break
  rc=1
  sleep 0.2
done
[[ $rc -eq 0 ]] || fail "--reload did not succeed once the file was valid again"
ok "--reload succeeds once the settings are valid again"

# And --quit stops the daemon.
"$binary" --quit >/dev/null 2>&1 || fail "--quit exited non-zero"
wait_gone "$daemon_pid" "the daemon stops on --quit" 40
daemon_pid=

# ---- The now-playing card ---------------------------------------------------

# A fake MPRIS player on the private session bus: it owns a name under
# org.mpris.MediaPlayer2, exports the player interface at
# /org/mpris/MediaPlayer2, and takes one `title|artist|album|PlaybackStatus`
# line on stdin per change, announcing it the way a real player does.
cat >"$work/player.py" <<'PY'
import sys

import dbus
import dbus.mainloop.glib
import dbus.service
from gi.repository import GLib

PLAYER = "/org/mpris/MediaPlayer2"
IFACE = "org.mpris.MediaPlayer2.Player"


class Player(dbus.service.Object):
    def __init__(self, bus_name):
        super().__init__(bus_name, PLAYER)
        self.track("First Song", "First Artist", "First Album", "Playing")

    def track(self, title, artist, album, status):
        self.status = dbus.String(status)
        self.metadata = dbus.Dictionary(
            {
                "mpris:trackid": dbus.ObjectPath("/org/mpris/MediaPlayer2/Track/1"),
                "xesam:title": dbus.String(title),
                "xesam:artist": dbus.Array([artist], signature="s"),
                "xesam:album": dbus.String(album),
            },
            signature="sv",
        )

    @dbus.service.method(
        "org.freedesktop.DBus.Properties", in_signature="s", out_signature="a{sv}"
    )
    def GetAll(self, interface):
        return dbus.Dictionary(
            {"PlaybackStatus": self.status, "Metadata": self.metadata}, signature="sv"
        )

    @dbus.service.method(
        "org.freedesktop.DBus.Properties", in_signature="ss", out_signature="v"
    )
    def Get(self, interface, prop):
        return self.GetAll(interface)[prop]

    @dbus.service.signal("org.freedesktop.DBus.Properties", signature="sa{sv}as")
    def PropertiesChanged(self, interface, changed, invalidated):
        pass

    def announce(self):
        self.PropertiesChanged(
            IFACE,
            dbus.Dictionary(
                {"Metadata": self.metadata, "PlaybackStatus": self.status},
                signature="sv",
            ),
            dbus.Array([], signature="s"),
        )


def main():
    dbus.mainloop.glib.DBusGMainLoop(set_as_default=True)
    bus = dbus.SessionBus()
    name = dbus.service.BusName("org.mpris.MediaPlayer2.auga-lens-check", bus)
    player = Player(name)
    print("ready", flush=True)

    def on_line(channel, condition):
        line = channel.readline()
        if not line:
            loop.quit()
            return False
        fields = (line.rstrip("\n").split("|") + ["", "", "", ""])[:4]
        player.track(*fields)
        player.announce()
        return True

    channel = GLib.IOChannel.unix_new(sys.stdin.fileno())
    GLib.io_add_watch(
        channel, GLib.IO_IN | GLib.IO_HUP, lambda ch, cond: on_line(ch, cond)
    )
    loop = GLib.MainLoop()
    loop.run()


main()
PY

mkfifo "$work/player.fifo"
exec 3<>"$work/player.fifo"
python3 "$work/player.py" <>"$work/player.fifo" >"$work/player.out" 2>"$work/player.err" &
player_pid=$!

for i in $(seq 1 25); do
  grep -q ready "$work/player.out" 2>/dev/null && break
  sleep 0.2
done
grep -q ready "$work/player.out" ||
  fail "the fake MPRIS player did not start: $(tail -n 3 "$work/player.err")"
ok "the fake MPRIS player owns org.mpris.MediaPlayer2.auga-lens-check"

write_settings "$work/media-settings.scm" "$work/keys.events" "#ff00ff" "#f" "" "" "auga-lens-check"
"$binary" --config "$work/media-settings.scm" >"$work/media.out" 2>"$work/media.err" &
daemon_pid=$!
for i in $(seq 1 25); do
  grep -q "auga-lens: settings from" "$work/media.err" && break
  sleep 0.2
done
grep -q "auga-lens: settings from" "$work/media.err" ||
  fail "the daemon did not start on the media settings"

# The track the player started on is noted, not drawn: the card is for a
# change.  A new track is a change.
printf 'Second Song|Test Artist|Test Album|Playing\n' >&3
wait_colour "$work/media-card.png" 123456 20000 "the daemon draws a card when the track changes"
[[ "$(colour_count "$work/media-card.png" FF00FF)" -ge 100 ]] ||
  fail "the now-playing card has no accent bar"
ok "the now-playing card has its accent bar"
[[ "$(colour_count "$work/media-card.png" FFFFFF)" -ge 60 ]] ||
  fail "the now-playing card has no text"
ok "the now-playing card prints the track"

# Wait for the card to time out before the next change.
for i in $(seq 1 30); do
  grim "$work/media-gone.png" 2>/dev/null || true
  [[ "$(colour_count "$work/media-gone.png" 123456)" -eq 0 ]] && break
  sleep 0.2
done

# The same track announced again is not a change, and draws nothing: a player
# that repeats its metadata is not news.
printf 'Second Song|Test Artist|Test Album|Playing\n' >&3
sleep 1.2
grim "$work/media-same.png" 2>/dev/null || true
[[ "$(colour_count "$work/media-same.png" 123456)" -eq 0 ]] ||
  fail "the same track announced again drew a card"
ok "the same track announced again draws nothing"

# A paused player is a change too: the card comes back with the play state.
printf 'Second Song|Test Artist|Test Album|Paused\n' >&3
wait_colour "$work/media-paused.png" 123456 20000 "a pause draws the card again"

# And a bare --osd media asks the player what is on: the card is the track,
# not a card of its own kind.
for i in $(seq 1 30); do
  grim "$work/media-gone2.png" 2>/dev/null || true
  [[ "$(colour_count "$work/media-gone2.png" 123456)" -eq 0 ]] && break
  sleep 0.2
done
"$binary" --osd media >"$work/media-now.out" 2>"$work/media-now.err" ||
  fail "the forwarded --osd media exited non-zero"
wait_colour "$work/media-now.png" 123456 20000 "a forwarded --osd media draws the now-playing card"

"$binary" --quit >/dev/null 2>&1 || fail "--quit exited non-zero"
wait_gone "$daemon_pid" "the media daemon stops on --quit" 40
daemon_pid=
kill "$player_pid" 2>/dev/null || true
player_pid=
exec 3>&-

# ---- Smart settings: a stylesheet that appears, and a save of it ------------

# A stylesheet named by the settings is watched even before it exists, and
# saving it re-themes the daemon while not one setting changes.
write_settings "$work/style-settings.scm" "$work/keys.events" "#ff00ff" "#f" "" "$work/style.css"
"$binary" --config "$work/style-settings.scm" >"$work/style.out" 2>"$work/style.err" &
daemon_pid=$!
sleep 0.6
kill -0 "$daemon_pid" 2>/dev/null || fail "the daemon did not start with a stylesheet that is not there yet"

"$binary" --osd volume 30 >/dev/null 2>&1 || fail "the first card could not be asked for"
wait_colour "$work/style-before.png" 123456 20000 "the card starts in the settings card colour"

printf '.auga-lens-card { background-color: #abcdef; }\n' >"$work/style.css"
sleep 0.6
"$binary" --osd volume 30 >/dev/null 2>&1 || fail "the second card could not be asked for"
wait_colour "$work/style-after.png" ABCDEF 20000 "a stylesheet created later re-themes the card"

printf '.auga-lens-card { background-color: #fedcba; }\n' >"$work/style.css"
sleep 0.6
"$binary" --osd volume 30 >/dev/null 2>&1 || fail "the third card could not be asked for"
wait_colour "$work/style-again.png" FEDCBA 20000 "saving the stylesheet re-themes the card again"

"$binary" --quit >/dev/null 2>&1 || fail "--quit exited non-zero"
wait_gone "$daemon_pid" "the stylesheet daemon stops on --quit" 40
daemon_pid=

# ---- Smart settings: a file that appears, and the reader that follows -------

# A daemon started on a settings file that is not there yet runs on the
# defaults and watches the path: creating the file is a save like any other.
mkdir -p "$work/future"
future=$work/future/settings.scm

"$binary" --config "$future" >"$work/future.out" 2>"$work/future.err" &
daemon_pid=$!
sleep 0.7
kill -0 "$daemon_pid" 2>/dev/null || fail "the daemon did not start on a settings file that is not there yet"
grep -q "auga-lens: settings from" "$work/future.err" ||
  fail "the daemon did not report the defaults it started on"

write_settings "$future" "$work/keys.events" "#ff00ff" "#f"
for i in $(seq 1 25); do
  [[ "$(grep -c "auga-lens: settings from" "$work/future.err")" -ge 2 ]] && break
  sleep 0.2
done
[[ "$(grep -c "auga-lens: settings from" "$work/future.err")" -ge 2 ]] ||
  fail "a settings file created after the daemon started was not picked up"
ok "a settings file created after the daemon started is picked up"

"$binary" --osd brightness 40 >/dev/null 2>&1 || fail "a card could not be asked for on the new file"
wait_colour "$work/future-card.png" 123456 20000 "the created settings file is in force"

# The card is drawn in the same colour the key HUD's is, and the compositor
# puts both in one place: let it time out, so what the check reads back from
# the next screenshot is the HUD and not a card that has not gone yet.
for i in $(seq 1 30); do
  grim "$work/future-wait.png" 2>/dev/null || true
  [[ "$(colour_count "$work/future-wait.png" 123456)" -eq 0 ]] && break
  sleep 0.2
done

# The settings start with the key HUD off: no reader is running yet.  A save
# that turns it on starts one, which reads the recorded device.
grep -q "key HUD listening to 1 input device" "$work/future.err" &&
  fail "the key reader started while the key HUD was off"

sed 's/#:key-hud? #f/#:key-hud? #t/' "$future" >"$work/settings.tmp"
mv "$work/settings.tmp" "$future"
wait_colour "$work/future-hud.png" 123456 1000 "a save that turns the key HUD on shows the recorded keys"
grep -q "key HUD listening to 1 input device" "$work/future.err" ||
  fail "the key reader did not start when the key HUD was turned on"
ok "turning the key HUD on starts the key reader"

# Turning it off again hides the HUD and retires the reader.
sed 's/#:key-hud? #t/#:key-hud? #f/' "$future" >"$work/settings.tmp"
mv "$work/settings.tmp" "$future"
sleep 0.6
grim "$work/future-after.png" 2>/dev/null || true
[[ "$(colour_count "$work/future-after.png" 123456)" -eq 0 ]] ||
  fail "the key HUD stayed up after a save turned it off"
ok "turning the key HUD off hides it again"

"$binary" --quit >/dev/null 2>&1 || fail "--quit exited non-zero"
wait_gone "$daemon_pid" "the future-settings daemon stops on --quit" 40
daemon_pid=

printf 'headless-check: ok\n'
