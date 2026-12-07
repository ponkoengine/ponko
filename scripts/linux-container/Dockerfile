# A Linux machine for the list of checks (scripts/checks.yml), in a container.
#
# Debian 13 (trixie) with Mesa's software drivers: lavapipe for Vulkan and
# llvmpipe for OpenGL (EGL), Xvfb for X11 windows, cage (a wlroots kiosk
# compositor, headless backend) for Wayland windows, PipeWire with a null sink
# for sound, D-Bus and AT-SPI for the accessibility lane, and the Rust
# toolchains and tools the list asks for. It runs on arm64 (Apple silicon,
# through colima or Docker Desktop) and on x86-64.
#
# Don't build it by hand: scripts/linux-container.sh builds it, mounts the
# checkout and runs a command in it. book/src/contributing.md, "Linux in a
# container", says what it can and cannot stand in for.
FROM debian:trixie

ARG DEBIAN_FRONTEND=noninteractive

# System packages. The first line is the getting-started chapter's list;
# the rest are the GPU, display, sound and accessibility stacks and the tools
# of the native, web and package jobs.
RUN apt-get update && apt-get install -y --no-install-recommends \
      libasound2-dev libudev-dev pkg-config \
      build-essential clang lld cmake ninja-build git curl ca-certificates xz-utils zstd unzip file jq \
      python3 python3-venv python-is-python3 \
      mesa-vulkan-drivers libvulkan1 vulkan-tools libegl1 libegl-mesa0 libgl1-mesa-dri libgles2 mesa-utils \
      xvfb xauth x11-utils x11-xserver-utils xdotool imagemagick \
      libxkbcommon0 libxkbcommon-x11-0 libxcursor1 libxi6 libxrandr2 libxinerama1 libx11-xcb1 \
      libwayland-client0 libwayland-cursor0 libwayland-egl1 cage grim wlr-randr \
      pipewire pipewire-pulse pipewire-alsa wireplumber pulseaudio-utils alsa-utils \
      dbus dbus-x11 at-spi2-core libdbus-1-dev \
      libsdl3-dev \
      nodejs npm \
      docker-cli docker-buildx \
    && rm -rf /var/lib/apt/lists/*

# Rust: stable for most jobs, 1.95 (the MSRV), 1.99.1 (the semver job), a
# nightly for Miri and the threaded web build, and the API snapshots'
# pinned nightly. The versions follow scripts/checks.yml and
# scripts/api-snapshots.py; change them there first.
ENV RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo PATH=/opt/cargo/bin:$PATH
RUN curl -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain stable \
      --component clippy,rustfmt \
    && rustup toolchain install 1.95 1.99.1 --profile minimal \
    && rustup toolchain install nightly --profile minimal \
         --component miri,rust-src,clippy,rustfmt --target wasm32-unknown-unknown \
    && rustup toolchain install nightly-2026-11-06 --profile minimal \
    && rustup target add wasm32-unknown-unknown \
    && chmod -R a+rwX /opt/rustup /opt/cargo

# The pinned tools (versions from scripts/checks.yml, Cargo.lock and
# scripts/api-snapshots.py), prebuilt where cargo-binstall finds them.
RUN curl -L --proto '=https' --tlsv1.2 -sSf \
      https://raw.githubusercontent.com/cargo-bins/cargo-binstall/main/install-from-binstall-release.sh | bash \
    && cargo binstall -y --locked \
         mdbook@0.5.4 wasm-bindgen-cli@0.2.130 cbindgen@0.29.2 \
         cargo-semver-checks@0.51.0 cargo-public-api@0.52.0 cargo-nextest \
    && rm -rf /opt/cargo/registry /opt/cargo/git \
    && chmod -R a+rwX /opt/cargo

# The WASI SDK for the C++ web game (the web-smoke job).
RUN arch=$(uname -m | sed 's/aarch64/arm64/') \
    && curl -sSfL "https://github.com/WebAssembly/wasi-sdk/releases/download/wasi-sdk-34/wasi-sdk-34.0-${arch}-linux.tar.gz" \
       | tar xz -C /opt \
    && ln -s "/opt/wasi-sdk-34.0-${arch}-linux" /opt/wasi-sdk
ENV WASI_SDK_PATH=/opt/wasi-sdk

# Playwright's browsers (the web-smoke job) and their system libraries, from
# the version web/smoke/package-lock.json pins.
COPY web-smoke-package.json web-smoke-package-lock.json /opt/web-smoke/
RUN cd /opt/web-smoke && mv web-smoke-package.json package.json && mv web-smoke-package-lock.json package-lock.json \
    && npm ci --no-audit --no-fund \
    && PLAYWRIGHT_BROWSERS_PATH=/opt/ms-playwright \
       node node_modules/playwright-core/cli.js install --with-deps chromium firefox webkit \
    && chmod -R a+rwX /opt/ms-playwright \
    && rm -rf /var/lib/apt/lists/*
ENV PLAYWRIGHT_BROWSERS_PATH=/opt/ms-playwright

# Software rendering everywhere: lavapipe is the only Vulkan device, llvmpipe
# the only OpenGL one.
ENV LIBGL_ALWAYS_SOFTWARE=1 \
    GALLIUM_DRIVER=llvmpipe \
    XDG_RUNTIME_DIR=/tmp/xdg-runtime

COPY entrypoint.sh /usr/local/bin/ponko-linux-entrypoint
COPY wayland-run /usr/local/bin/wayland-run
RUN chmod +x /usr/local/bin/ponko-linux-entrypoint /usr/local/bin/wayland-run \
    && git config --system --add safe.directory '*'
ENTRYPOINT ["/usr/local/bin/ponko-linux-entrypoint"]
CMD ["bash"]
