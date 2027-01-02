#!/usr/bin/env bash
# Cross-builds the gaze helper (gaze-helper/gaze.c) for the Frame: target/gaze-helper/framemate-gaze.
#
# Unlike the agent it is dynamically linked against glibc, because it has to load SteamVR's
# client library. `zig cc` brings the cross toolchain and lets the glibc baseline be pinned, so
# the binary runs on the Frame itself and inside the agent's Flatpak runtime.
#
# Env: GAZE_CC (default "zig cc -target aarch64-linux-gnu.2.34"), any C compiler command that
# produces aarch64 glibc binaries.
set -euo pipefail

cd "$(dirname "$0")/.."
OUT=target/gaze-helper
read -ra CC <<< "${GAZE_CC:-zig cc -target aarch64-linux-gnu.2.34}"
command -v "${CC[0]}" >/dev/null || {
  echo "${CC[0]} not found: the gaze helper needs zig (or set GAZE_CC)." >&2
  exit 1
}

mkdir -p "$OUT"
"${CC[@]}" -std=c11 -O2 -s -Wall -Wextra -Werror gaze-helper/gaze.c -ldl -o "$OUT/framemate-gaze"
echo "Built $OUT/framemate-gaze"
