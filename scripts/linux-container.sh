#!/usr/bin/env bash
# Run the list of checks on Linux in a container, from any machine with
# Docker (colima or Docker Desktop on a Mac, Docker on Linux).
#
#   scripts/linux-container.sh            # everything below, one after the other
#   scripts/linux-container.sh build      # build the image (done by the others too)
#   scripts/linux-container.sh checks     # python3 scripts/run-checks.py --include-windowed
#   scripts/linux-container.sh render     # the render:: tests on Vulkan (lavapipe) and OpenGL (llvmpipe)
#   scripts/linux-container.sh games      # the reference games under X11 and Wayland, with screenshots
#   scripts/linux-container.sh other-distro  # the package `games` made, played on Fedora
#   scripts/linux-container.sh shell      # a shell in the container
#   scripts/linux-container.sh run CMD..  # one command in the container
#
# The checkout is mounted at its own path (so a git worktree still finds its
# repository); Linux build output stays in a Docker volume over `target/`
# (`ponko-linux-target`, much faster than the shared folder), the cargo
# registry in `ponko-linux-cargo`. Reports and logs land on the host in
# target/linux-container/ (PONKO_LINUX_OUT to change it). The container
# shares the Docker daemon (for the server-container job) and the host
# network of the Docker machine.
#
# What a container stands in for and what it can't: book/src/contributing.md,
# "Linux in a container".
set -euo pipefail

repo=$(cd "$(dirname "$0")/.." && pwd)
image=${PONKO_LINUX_IMAGE:-ponko-linux-checks}
out=${PONKO_LINUX_OUT:-$repo/target/linux-container}
threads=${PONKO_LINUX_TEST_THREADS:-6}
mkdir -p "$out"

build() {
  local context
  context=$(mktemp -d)
  cp "$repo"/scripts/linux-container/{Dockerfile,entrypoint.sh,wayland-run} "$context"/
  cp "$repo"/web/smoke/package.json "$context"/web-smoke-package.json
  cp "$repo"/web/smoke/package-lock.json "$context"/web-smoke-package-lock.json
  local status=0
  docker build -t "$image" "$context" || status=$?
  rm -rf "$context"
  return $status
}

run() {
  local mounts=(-v "$repo:$repo" -v ponko-linux-target:"$repo/target" -v "$out:$repo/target/linux-container"
    -v ponko-linux-cargo:/opt/cargo/registry -v ponko-linux-cargo-git:/opt/cargo/git
    -v /var/run/docker.sock:/var/run/docker.sock)
  # A git worktree's repository lives elsewhere: mount it at its own path too.
  local common
  common=$(git -C "$repo" rev-parse --path-format=absolute --git-common-dir 2>/dev/null || true)
  if [ -n "$common" ] && [[ "$common" != "$repo"/* ]]; then
    mounts+=(-v "$common:$common")
  fi
  local extra=()
  [ -t 0 ] && [ -t 1 ] && extra+=(-it)
  [ -n "${CARGO_BUILD_JOBS:-}" ] && extra+=(-e CARGO_BUILD_JOBS="$CARGO_BUILD_JOBS")
  docker run --rm ${extra[@]+"${extra[@]}"} --init --network host --shm-size 2g --ulimit core=0 \
    "${mounts[@]}" -w "$repo" \
    -e CARGO_INCREMENTAL=0 -e PONKO_LINUX_TEST_THREADS="$threads" \
    "$image" "$@"
}

checks() {
  run bash -c "python3 scripts/run-checks.py --include-windowed --out target/linux-container/check-results; \
    status=\$?; python3 scripts/checklists/record_run.py checks --results target/linux-container/check-results/results.json \
      --hardware 'container on $(uname -sm), Mesa software drivers' > target/linux-container/record.md; exit \$status"
}

render() {
  # One process per test (cargo-nextest): a driver crash ends one test, not
  # the run, and several devices work at once (a software driver compiles
  # shaders on one thread each). PONKO_REQUIRE_GPU=1: a missing adapter
  # fails instead of skipping.
  run bash -c "set -o pipefail; status=0; \
    for backend in vulkan gl; do \
      WGPU_BACKEND=\$backend PONKO_REQUIRE_GPU=1 cargo nextest run -p ponko --lib --features gpu-tests -E 'test(render_test)' \
        -j $threads --no-fail-fast --success-output final --failure-output final 2>&1 \
        | tee target/linux-container/render-\$backend.log || status=1; \
    done; \
    python3 scripts/checklists/record_run.py render target/linux-container/render-vulkan.log \
      target/linux-container/render-gl.log | tee target/linux-container/render-record.md; exit \$status"
}

games() {
  run bash scripts/linux-container/games.sh target/linux-container/games
}

# The package that `games` made (on Debian), unpacked and played on another
# distribution family: Fedora with only Mesa's software drivers, Xvfb and the
# libraries a window loads. No Rust, no development packages.
other_distro() {
  local archive
  archive=$(find "$out/games" -maxdepth 1 -name 'coin-dash-*.tar.gz' | head -n1)
  if [ -z "$archive" ]; then echo "other-distro: run 'games' first (no package in $out/games)" >&2; return 1; fi
  docker run --rm -v "$out/games:/pkg" fedora:43 bash -c "set -eu; \
    dnf -q -y install mesa-vulkan-drivers vulkan-loader mesa-dri-drivers mesa-libEGL xorg-x11-server-Xvfb \
      libxkbcommon-x11 libXcursor libXi libXrandr alsa-lib python3 tar gzip >/dev/null; \
    . /etc/os-release; echo \"run on: \$PRETTY_NAME\"; \
    mkdir -p /play/data /play/elsewhere; tar xzf /pkg/$(basename "$archive") -C /play; \
    exe=\$(find /play -type f -name coin_dash | head -n1); cd /play/elsewhere; \
    PONKO_DATA_DIR=/play/data \$exe --smoke headless --report headless.json; \
    Xvfb :98 -screen 0 1280x720x24 & sleep 1; \
    PONKO_DATA_DIR=/play/data DISPLAY=:98 \$exe --smoke window --report window.json; \
    for r in headless window; do python3 -c \"import json,sys; r=json.load(open(sys.argv[1])); print(sys.argv[1], json.dumps(r)); sys.exit(0 if r['finished'] else 1)\" \$r.json; done" \
    2>&1 | tee "$out/games/other-distro.log"
}

case "${1:-all}" in
  build) build ;;
  checks) build && checks ;;
  render) build && render ;;
  games) build && games ;;
  other-distro) other_distro ;;
  shell) build && run bash ;;
  run) shift; build && run "$@" ;;
  all)
    build
    status=0
    checks || status=1
    render || status=1
    games || status=1
    other_distro || status=1
    echo "reports: $out"
    exit $status
    ;;
  *) sed -n '2,20p' "$0"; exit 2 ;;
esac
