#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 The BlackOps3Patch Authors
set -euo pipefail
[ $# -eq 2 ] || { echo "usage: $0 <xwin-cache-dir> <env-file>" >&2; exit 2; }
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=msvc.env
. "$here/msvc.env"

raw="$(XWIN_CACHE_DIR="$1" cargo xwin env \
    --target x86_64-pc-windows-msvc \
    --cross-compiler clang-cl \
    --xwin-arch x86_64 \
    --xwin-version "$XWIN_VERSION" \
    --xwin-crt-version "$XWIN_CRT_VERSION" \
    --xwin-sdk-version "$XWIN_SDK_VERSION")"

printf '%s\n' "$raw" \
  | grep -v -e '_RUNNER=' -e '^export WINEDEBUG=' -e '^export CMAKE_' -e '^export PATH=' \
           -e '^export TARGET_' \
  | sed -e 's/ -C link-arg=-nodefaultlib:ucrt -C link-arg=-defaultlib:libucrt//' \
        -e "s|^\(export CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS='[^']*\)'|\1 -C target-feature=+crt-static -C link-arg=/ignore:4099'|" \
  > "$2"

grep -q "CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS=.*+crt-static" "$2" \
  || { echo "msvc-env.sh: +crt-static was not added to the target's RUSTFLAGS" >&2; exit 1; }
! grep -q 'defaultlib:libucrt' "$2" \
  || { echo "msvc-env.sh: a forced static UCRT is still in $2" >&2; exit 1; }
grep -q '^export CC_x86_64_pc_windows_msvc=clang-cl' "$2" \
  || { echo "msvc-env.sh: cargo-xwin did not set clang-cl as the target C compiler" >&2; exit 1; }
