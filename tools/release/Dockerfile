# Linux release builder. Ubuntu 24.04 keeps the glibc requirement at 2.39 or lower.
# Build arg RUST_VERSION is the rustc version of the code order files.
FROM ubuntu:24.04
ARG RUST_VERSION
ENV DEBIAN_FRONTEND=noninteractive
# Keep the main mirror on amd64 and take arm64 from the ports mirror.
RUN sed -i 's/^Types: deb$/Types: deb\nArchitectures: amd64/' /etc/apt/sources.list.d/ubuntu.sources \
 && printf 'Types: deb\nURIs: http://ports.ubuntu.com/ubuntu-ports\nSuites: noble noble-updates noble-security\nComponents: main universe\nArchitectures: arm64\nSigned-By: /usr/share/keyrings/ubuntu-archive-keyring.gpg\n' > /etc/apt/sources.list.d/ports.sources \
 && dpkg --add-architecture arm64 \
 && apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates curl build-essential pkg-config lld \
      libxkbcommon-dev libwayland-dev gcc-aarch64-linux-gnu binutils-aarch64-linux-gnu \
      libc6-dev:arm64 libxkbcommon-dev:arm64 libwayland-dev:arm64 \
 && rm -rf /var/lib/apt/lists/*
ENV RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo PATH=/opt/cargo/bin:$PATH
RUN curl -fsSL https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain "$RUST_VERSION" \
      -t x86_64-unknown-linux-gnu -t aarch64-unknown-linux-gnu
ENV CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=aarch64-linux-gnu-gcc \
    CC_aarch64_unknown_linux_gnu=aarch64-linux-gnu-gcc \
    PKG_CONFIG_ALLOW_CROSS=1 \
    PKG_CONFIG_PATH_aarch64_unknown_linux_gnu=/usr/lib/aarch64-linux-gnu/pkgconfig:/usr/share/pkgconfig
