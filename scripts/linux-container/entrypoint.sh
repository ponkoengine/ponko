#!/usr/bin/env bash
# Starts what a Linux desktop would have before the command runs: a D-Bus
# session bus, an X server (Xvfb on :99), and PipeWire with a null sink as
# the sound card (its PulseAudio server too, for WebKit). Wayland windows
# run under cage, one program at a time: `wayland-run <command>` (below).
set -u

mkdir -p "$XDG_RUNTIME_DIR" && chmod 700 "$XDG_RUNTIME_DIR"

eval "$(dbus-launch --sh-syntax)"
export DBUS_SESSION_BUS_ADDRESS

if [ -z "${PONKO_NO_X:-}" ]; then
  Xvfb :99 -screen 0 1920x1080x24 -nolisten tcp >/tmp/xvfb.log 2>&1 &
  export DISPLAY=:99
  for _ in $(seq 50); do xdpyinfo >/dev/null 2>&1 && break; sleep 0.1; done
fi

if [ -z "${PONKO_NO_SOUND:-}" ]; then
  pipewire >/tmp/pipewire.log 2>&1 &
  sleep 0.5
  wireplumber >/tmp/wireplumber.log 2>&1 &
  pipewire-pulse >/tmp/pipewire-pulse.log 2>&1 &
  for _ in $(seq 50); do pactl info >/dev/null 2>&1 && break; sleep 0.1; done
  if pactl info >/dev/null 2>&1; then
    pactl load-module module-null-sink sink_name=ci_null >/dev/null
    pactl set-default-sink ci_null
  else
    echo "ponko-linux: PipeWire did not start; running without sound (see /tmp/pipewire*.log)" >&2
  fi
fi

exec "$@"
