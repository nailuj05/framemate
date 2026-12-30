#!/usr/bin/env bash
# Builds the desktop app as a Flatpak bundle (GNOME runtime: WebKitGTK + GStreamer included,
# so it runs on any distro). The frontend is built on the host, the Rust shell in the SDK.
#
#   scripts/flatpak-app.sh            build target/flatpak/framemate-app.flatpak
#   scripts/flatpak-app.sh install    ...then install it for the current user
#
# Needs flatpak-builder and, from Flathub: org.gnome.Platform//51, org.gnome.Sdk//51,
# org.freedesktop.Sdk.Extension.rust-stable//26.08.
set -euo pipefail

APP_ID=dev.framemate.App
cd "$(dirname "$0")/.."
OUT=target/flatpak
BUILD="$OUT/app-build"
REPO="$OUT/repo"
BUNDLE="$OUT/framemate-app.flatpak"

(cd app && deno install && deno task build)

flatpak-builder --user --force-clean --disable-rofiles-fuse --state-dir="$OUT/.flatpak-builder" \
  --repo="$REPO" "$BUILD" flatpak/$APP_ID.yml
flatpak build-bundle --runtime-repo=https://dl.flathub.org/repo/flathub.flatpakrepo \
  "$REPO" "$BUNDLE" "$APP_ID"
echo "Built $BUNDLE"

[[ "${1:-}" == install ]] || exit 0
flatpak install --user --reinstall --noninteractive -y "$BUNDLE"
echo "Run with: flatpak run $APP_ID"
