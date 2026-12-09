#!/usr/bin/env bash
# games.sh OUT
#
# Inside the Linux container (scripts/linux-container.sh games): the three
# reference games in release builds, each started in a window on X11 (Xvfb)
# and on Wayland (cage, headless) with a screenshot after it has drawn, the
# two 2D games' walk-throughs (`--smoke window`) in both sessions, the
# default-features build, and `ponko package` output for the 2D game started
# from an unrelated folder in both sessions. Writes OUT/games.md and the
# screenshots; exit code 1 when anything failed.
set -uo pipefail
out=${1:?usage: games.sh OUT}
mkdir -p "$out"
log="$out/games.md"
: >"$log"
failed=0
wait_s=${PONKO_GAMES_WAIT:-25}
note() { echo "$*" | tee -a "$log"; }
pass() { note "- $1: **pass**${2:+ ($2)}"; }
fail() { note "- $1: **fail**${2:+ ($2)}"; failed=1; }

note "## Reference games, $(date -u +%Y-%m-%d), $(git rev-parse --short HEAD)"
note ""
note "Vulkan: $(vulkaninfo --summary 2>/dev/null | grep -m1 deviceName | sed 's/.*= //'). OpenGL: $(DISPLAY=:99 glxinfo -B 2>/dev/null | grep -m1 'OpenGL renderer' | sed 's/.*: //')."
note ""

note "### Builds"
if cargo build --release --example coin_dash --example ember_hop --example shard_grove \
     --features physics,navmesh,physics3d >"$out/build.log" 2>&1; then
  pass "release build of coin_dash, ember_hop, shard_grove"
else
  fail "release build of the games" "see build.log"; exit 1
fi
if cargo build >"$out/build-default.log" 2>&1; then
  pass "default-features build (\`cargo build\`)"
else
  fail "default-features build (\`cargo build\`)" "see build-default.log"
fi
bin=target/release/examples

# A game in a window for wait_s seconds, then a screenshot. Pass when the
# game was still running at the screenshot and the picture isn't one colour.
shot_check() {
  local file=$1
  local colours
  colours=$(convert "$file" -format '%k' info: 2>/dev/null || echo 0)
  [ "${colours:-0}" -gt 16 ]
}

x11_game() {
  local game=$1 png="$out/$1-x11.png" pid
  DISPLAY=:99 "$bin/$game" >"$out/$game-x11.log" 2>&1 &
  pid=$!
  sleep "$wait_s"
  if ! kill -0 "$pid" 2>/dev/null; then
    fail "$game, X11 window" "exited early, see $game-x11.log"; return
  fi
  DISPLAY=:99 import -window root "$png"
  kill "$pid"; wait "$pid" 2>/dev/null
  if shot_check "$png"; then pass "$game, X11 window" "$(basename "$png")"; else fail "$game, X11 window" "blank screenshot"; fi
}

wayland_game() {
  local game=$1 png="$out/$1-wayland.png"
  if wayland-run --screenshot "$png" --after "$wait_s" "$bin/$game" >"$out/$game-wayland.log" 2>&1 && shot_check "$png"; then
    pass "$game, Wayland window" "$(basename "$png")"
  else
    fail "$game, Wayland window" "see $game-wayland.log"
  fi
}

note ""
note "### Windows and screenshots (each game ${wait_s} s after start)"
for game in coin_dash ember_hop shard_grove; do
  x11_game "$game"
  wayland_game "$game"
done

# The walk-throughs: the game plays itself and reports.
# A bare example finds its assets in the checkout's assets/ (as with
# `cargo run`), so it starts there; a package (PACKAGED=1) starts from an
# unrelated folder with its own assets beside it.
smoke() {
  local game=$1 session=$2 exe=$3 work report from
  work=$(mktemp -d)
  from=$PWD
  [ -n "${PACKAGED:-}" ] && from=$work
  report="$work/report.json"
  mkdir -p "$work/data"
  if [ "$session" = x11 ]; then
    (cd "$from" && PONKO_DATA_DIR="$work/data" DISPLAY=:99 timeout 900 "$exe" --smoke window --report "$report") >"$out/$game-smoke-$session.log" 2>&1
  else
    (cd "$from" && PONKO_DATA_DIR="$work/data" timeout 900 wayland-run "$exe" --smoke window --report "$report") >"$out/$game-smoke-$session.log" 2>&1
  fi
  if [ -f "$report" ] && python3 -c "import json,sys; r=json.load(open(sys.argv[1])); sys.exit(0 if r.get('finished') else 1)" "$report"; then
    pass "$4, $session" "$(python3 -c "import json,sys; r=json.load(open(sys.argv[1])); print(', '.join(f'{k}={v}' for k,v in r.items() if isinstance(v,(int,float,str,bool)))[:200])" "$report")"
  else
    fail "$4, $session" "see $game-smoke-$session.log"
  fi
  rm -rf "$work"
}

note ""
note "### Walk-throughs in a window (\`--smoke window\`)"
for session in x11 wayland; do
  smoke coin_dash "$session" "$PWD/$bin/coin_dash" "coin_dash walk-through"
  smoke ember_hop "$session" "$PWD/$bin/ember_hop" "ember_hop walk-through"
done

note ""
note "### \`ponko package\` output, started from an unrelated folder"
rm -rf target/linux-package
if cargo run -q -p ponko_cli -- package --example coin_dash --out target/linux-package >"$out/package.log" 2>&1; then
  archive=$(find target/linux-package -maxdepth 1 -name '*.tar.gz' | head -n1)
  pass "\`ponko package --example coin_dash\` (release, with its own smoke run)" "$(basename "$archive"), $(du -h "$archive" | cut -f1)"
  cp "$archive" "$out/"
  unpacked=$(mktemp -d)
  tar xzf "$archive" -C "$unpacked"
  exe=$(find "$unpacked" -type f -name coin_dash | head -n1)
  for session in x11 wayland; do
    PACKAGED=1 smoke coin_dash-packaged "$session" "$exe" "packaged coin_dash walk-through"
  done
else
  fail "\`ponko package --example coin_dash\`" "see package.log"
fi

note ""
note "Sound: PipeWire $(pactl info 2>/dev/null | grep -m1 'Server Name' | sed 's/.*: //'), default sink $(pactl get-default-sink 2>/dev/null) (a null sink: nobody listened)."
exit $failed
