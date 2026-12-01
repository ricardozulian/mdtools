# The Linux build image of mdtools: Ubuntu 22.04 (glibc 2.35), so the
# binaries run on most distributions of 2022 and later.
#
# Build the image one time (this downloads Ubuntu packages, rustup and
# the AppImage tools); after that, the release builds need no download
# except new crates:
#     docker build -t mdtools-build:22.04 packaging/linux
#
# packaging/linux/release-linux.ps1 (Windows) does this and runs the build.

FROM ubuntu:22.04

ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      build-essential ca-certificates curl file git musl-tools pkg-config \
      python3 rpm xz-utils zstd desktop-file-utils \
 && rm -rf /var/lib/apt/lists/*

# Rust (stable) with the static musl target for mdperfect
ENV RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo PATH=/opt/cargo/bin:$PATH
RUN curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs \
      | sh -s -- -y --profile minimal --default-toolchain stable \
 && rustup target add x86_64-unknown-linux-musl

# AppImage: appimagetool and the type 2 runtime, kept in the image so that
# appimagetool downloads nothing at build time. No FUSE in a container:
# the tool runs from its extracted files.
ENV APPIMAGE_EXTRACT_AND_RUN=1
RUN curl -fsSL -o /usr/local/bin/appimagetool \
      https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-x86_64.AppImage \
 && chmod +x /usr/local/bin/appimagetool \
 && curl -fsSL -o /opt/appimage-runtime-x86_64 \
      https://github.com/AppImage/type2-runtime/releases/download/continuous/runtime-x86_64 \
 && sha256sum /usr/local/bin/appimagetool /opt/appimage-runtime-x86_64 > /opt/appimage-tools.sha256

# fonts for the mdpad tests: the symbols (arrows, box lines, U+25A6) must
# come from a system font, as on a desktop. Not in the packages.
RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      fontconfig fonts-dejavu-core fonts-freefont-ttf \
 && rm -rf /var/lib/apt/lists/*

# the project is mounted at /src, the build output in a volume at /target
ENV CARGO_TARGET_DIR=/target
WORKDIR /src
