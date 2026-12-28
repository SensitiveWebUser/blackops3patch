# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 The BlackOps3Patch Authors
FROM debian:bookworm-20261218-slim@sha256:8fc23199a66929a35c183c2592c022cd5a99f07fd512fc0e1b9cee4b7329fe2c AS base

ARG RUSTUP_VERSION=1.29.3
ARG RUSTUP_SHA256=b1c8cb14e30889e7e2999e6b69e62d9e9b9ffc0f4df8180564d306d9680e6c55
ARG BUN_VERSION=1.4.5
ARG BUN_SHA256=94559b3b528995a49452f9f2404cec74f2efd7d06e0a000a8cd214b02c3666eb

RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      ca-certificates curl unzip xz-utils \
      gcc libc6-dev pkg-config \
      gcc-mingw-w64-x86-64-posix binutils-mingw-w64-x86-64 \
 && rm -rf /var/lib/apt/lists/*

RUN update-alternatives --set x86_64-w64-mingw32-gcc /usr/bin/x86_64-w64-mingw32-gcc-posix \
 && x86_64-w64-mingw32-gcc -v 2>&1 | grep -q '^Thread model: posix$'

ENV RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo BUN_INSTALL=/opt/bun
ENV PATH=/opt/cargo/bin:/opt/bun/bin:$PATH
COPY rust-toolchain.toml /opt/toolchain/rust-toolchain.toml
RUN curl --proto '=https' --tlsv1.2 -fsSL -o /tmp/rustup-init \
      "https://static.rust-lang.org/rustup/archive/${RUSTUP_VERSION}/x86_64-unknown-linux-gnu/rustup-init" \
 && echo "${RUSTUP_SHA256}  /tmp/rustup-init" | sha256sum -c - \
 && chmod +x /tmp/rustup-init \
 && /tmp/rustup-init -y --no-modify-path --profile minimal --default-toolchain none \
 && rm /tmp/rustup-init \
 && cd /opt/toolchain && rustup toolchain install \
 && rustup default "$(sed -n 's/^channel *= *"\(.*\)"/\1/p' rust-toolchain.toml)" \
 && rustc --version && chmod -R a+rwX /opt/cargo /opt/rustup

RUN curl --proto '=https' --tlsv1.2 -fsSL -o /tmp/bun.zip \
      "https://github.com/oven-sh/bun/releases/download/bun-v${BUN_VERSION}/bun-linux-x64.zip" \
 && echo "${BUN_SHA256}  /tmp/bun.zip" | sha256sum -c - \
 && mkdir -p /opt/bun/bin \
 && unzip -j -q /tmp/bun.zip 'bun-linux-x64/bun' -d /opt/bun/bin \
 && rm /tmp/bun.zip \
 && chmod -R a+rX /opt/bun && bun --version

COPY msvc.env msvc-env.sh /opt/msvc/
RUN . /opt/msvc/msvc.env \
 && curl --proto '=https' --tlsv1.2 -fsSL -o /tmp/llvm.tar.xz \
      "https://github.com/llvm/llvm-project/releases/download/llvmorg-${LLVM_VERSION}/LLVM-${LLVM_VERSION}-Linux-X64.tar.xz" \
 && echo "${LLVM_SHA256}  /tmp/llvm.tar.xz" | sha256sum -c - \
 && mkdir -p /opt/llvm \
 && XZ_OPT=-T0 tar -xJf /tmp/llvm.tar.xz -C /opt/llvm --strip-components=1 --wildcards \
      '*/bin/clang' '*/bin/clang-[0-9]*' '*/bin/clang-cl' '*/bin/lld' '*/bin/lld-link' \
      '*/bin/llvm-rc' '*/bin/llvm-ar' '*/bin/llvm-lib' '*/lib/clang/*/include' \
 && rm /tmp/llvm.tar.xz \
 && chmod -R a+rX /opt/llvm \
 && /opt/llvm/bin/clang-cl --version && /opt/llvm/bin/lld-link --version
ENV PATH=/opt/llvm/bin:/opt/cargo-xwin/bin:$PATH
RUN . /opt/msvc/msvc.env \
 && cargo install --locked --root /opt/cargo-xwin cargo-xwin --version "${CARGO_XWIN_VERSION}" \
 && rm -rf /opt/cargo/registry /opt/cargo/git \
 && cd /tmp && /opt/msvc/msvc-env.sh /opt/xwin /opt/msvc/env.sh \
 && chmod -R a+rX /opt/xwin /opt/msvc /opt/cargo-xwin

ENV CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc-posix \
    CC_x86_64_pc_windows_gnu=x86_64-w64-mingw32-gcc-posix \
    AR_x86_64_pc_windows_gnu=x86_64-w64-mingw32-ar \
    CARGO_TERM_COLOR=always \
    BLACKOPS3PATCH_IN_CONTAINER=1
WORKDIR /work

FROM base AS installer
RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      libwebkit2gtk-4.1-dev libgtk-3-dev \
 && rm -rf /var/lib/apt/lists/* \
 && pkg-config --exists webkit2gtk-4.1
