{
  description = "FrameMate: Steam Frame agent (Rust, static aarch64 musl) and companion app (Tauri + SvelteKit)";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs = { nixpkgs, rust-overlay, ... }:
    let
      systems = [ "x86_64-linux" "aarch64-linux" ];
      forAllSystems = f: nixpkgs.lib.genAttrs systems (system: f (import nixpkgs {
        inherit system;
        overlays = [ rust-overlay.overlays.default ];
      }));
    in
    {
      devShells = forAllSystems (pkgs:
        let
          # The same toolchain rustup would install from rust-toolchain.toml (channel, components,
          # the Frame's musl target), plus the Android targets `tauri android` builds for.
          rust = (pkgs.rust-bin.fromRustupToolchainFile ./rust-toolchain.toml).override {
            targets = [
              "aarch64-unknown-linux-musl"
              "aarch64-linux-android"
              "armv7-linux-androideabi"
              "i686-linux-android"
              "x86_64-linux-android"
            ];
          };
        in
        {
          default = pkgs.mkShell {
            nativeBuildInputs = with pkgs; [
              rust
              # ring (via rustls/rcgen) is C + asm; nix's cc-wrapper injects host glibc headers
              # and breaks --target builds, so the unwrapped clang compiles it.
              llvmPackages.clang-unwrapped
              # Cross-compiles the gaze helper (scripts/gaze-helper.sh), the one glibc binary.
              zig
              pkg-config

              deno
              flatpak
              # Desktop Flatpak (scripts/flatpak-app.sh); flatpak-builder runs appstreamcli compose.
              flatpak-builder
              appstream
              shellcheck
            ];

            # Tauri desktop builds and the app's relay tests (app/src-tauri).
            buildInputs = with pkgs; [
              glib
              gtk3
              libsoup_3
              webkitgtk_4_1
              openssl
            ];

            # WebKitGTK decodes video through GStreamer: without these, mirroring reports
            # "can't play avc1…" (no appsink, no H.264 decoder) for both WebCodecs and MSE.
            GST_PLUGIN_SYSTEM_PATH_1_0 = pkgs.lib.makeSearchPath "lib/gstreamer-1.0" (with pkgs.gst_all_1; [
              gstreamer.out
              gst-plugins-base
              gst-plugins-good
              gst-plugins-bad
              gst-libav
            ]);

            CC_aarch64_unknown_linux_musl = "clang";
          };
        });
    };
}
