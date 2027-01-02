<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/framemate-white.png">
    <img src="assets/framemate-white.png" alt="FrameMate logo" width="128">
  </picture>
</p>

<h1 align="center">FrameMate</h1>

<p align="center">
  A companion app for the <b>Steam Frame</b>. Mirror the headset to your phone, get your phone's notifications in VR, and see battery, controllers, downloads and what's playing at a glance. <a href="https://youtu.be/Tva1_8JajW4">Demo Video</a>
</p>

<p align="center">
  <img src="docs/screenshots/home.png" alt="Home: headset and controller batteries, now playing, active download" width="250">
  &nbsp;
  <img src="docs/screenshots/downloads.png" alt="Downloads: queue with progress and recently finished games" width="250">
  &nbsp;
  <img src="docs/screenshots/system.png" alt="System: headset, performance and network details" width="250">
</p>

## Mirroring and eye tracking

<p align="center">
  <img src="docs/screenshots/mirroring.png" alt="Mirroring in fullscreen landscape on a phone, with the eye tracking circle on the block the player is looking at" width="760">
</p>

You can watch what's going on in the headset from your phone or desktop, to show friends what
you're doing or to help someone who's new to VR. It's the exact headset view, passthrough
included, and you can turn on the sound as well. The Frame encodes the video in hardware, so
it barely costs any performance.

Multiple quality modes for slower connections are supported.

An eye-tracking overlay can be enabled to see where the user is looking in the mirror view.

## Notifications in VR

<p align="center">
  <img src="docs/screenshots/notif-vr.jpg" alt="A phone notification shown as a Steam toast in the SteamVR dashboard" width="760">
</p>

Your phone's notifications show up in the headset as normal Steam notifications, so you don't
miss calls and messages while you're in VR. It's opt-in (the bell in the top bar) and you can choose which apps get through.
**Android only**

## Everything else

- **Battery**: the same percentage Steam shows, charging, time left or time to full, and power draw.
- **Controllers**: battery of both, also while they're asleep (the last known level).
- **Now playing**: the running game with its artwork.
- **Downloads**: the Frame's queue with progress, speed and time left, plus recently finished
  updates.
- **System**: performance profile, CPU/GPU settings, network, SteamOS and Steam versions, battery
  temperature and health.

## Installation

You need a Steam Frame and an Android phone or a Linux desktop on the same network.

### 1. Agent on the Steam Frame

Open a terminal on the Frame, over SSH (recommended) or in Desktop Mode with Konsole
([see here](TROUBLESHOOTING.md#installing-from-desktop-mode)), and run:

```sh
curl -LsSf https://raw.githubusercontent.com/nailuj05/framemate/main/scripts/install.sh | sh
```

This installs the Flatpak, sets up a user service so the agent starts with every boot, runs a
self check and prints the pairing QR code. Run it again to update. If you don't like piping
scripts into a shell, [read it first](scripts/install.sh), it only runs the commands below.

<details>
<summary>Or do it by hand</summary>

```sh
curl -LO https://github.com/nailuj05/framemate/releases/latest/download/framemate-agent.flatpak
flatpak install --user -y framemate-agent.flatpak
flatpak run --user dev.framemate.Agent install-service
flatpak run --user dev.framemate.Agent pair
rm framemate-agent.flatpak
```

The first install pulls the Freedesktop runtime from Flathub (about 270 MB). From Desktop Mode
the service can't start right away, it starts with the next reboot (the command tells you how to
start it now).
</details>

Useful commands afterwards (`flatpak run --user dev.framemate.Agent <command>`):

- `pair` prints the pairing code again, as QR code and as text. It contains the access token, so
  treat it like a password.
- `check` runs the self check again, start here when the app can't connect.
- `rotate-token` makes a new token. Run `pair` and scan again afterwards.

To remove it:

```sh
curl -LsSf https://raw.githubusercontent.com/nailuj05/framemate/main/scripts/install.sh | sh -s -- uninstall
```

### 2. App on your phone

1. Download `framemate.apk` from the [latest release](../../releases/latest) on your phone and
   open it. Android will ask you to allow installing apps from your browser or file manager.
2. In the app's **Settings**, tap **Scan pairing code** and scan the QR code from step 1. That's
   all it needs to find your Frame, log in and check its certificate.

### 3. App on your Linux desktop (optional)

The same app as a desktop window, with the mirror next to the stats.

```sh
curl -LO https://github.com/nailuj05/framemate/releases/latest/download/framemate-app.flatpak
flatpak install --user -y framemate-app.flatpak
flatpak run dev.framemate.App
```

There's no camera scan on the desktop, so paste the code that `pair` prints into **Settings**
instead.

If something doesn't work, have a look at [TROUBLESHOOTING](TROUBLESHOOTING.md).

## Good to know

- **Unofficial.** FrameMate relies on undocumented Steam internals, so a Steam or SteamOS update
  can break parts of it until I update the agent. It's tested up to SteamOS 0.5.12, and the
  app's System tab and `check` warn you when you're on something newer.
- **Local network only.** The app connects on port 7381 over TLS, so nobody else on your network
  can read the token or watch your mirror. Port 7380 is the same API as plain HTTP, but only on
  `127.0.0.1`, so only the Frame itself can reach it (set `FRAMEMATE_LISTEN=[::]:7380` to open
  it to your LAN, the token then travels unencrypted). Don't expose either port to the
  internet. The agent also refuses connections from public addresses, which matters for IPv6.
- **Developer Mode** isn't needed. If you have it on anyway: SteamOS then exposes Steam's
  debugging interface to your whole network (port 8081). FrameMate doesn't use that port.
- **Battery percentage.** FrameMate shows what Steam shows. The battery gauge's raw value is
  lower (Steam scales it), so other tools may show a different number.

## Building from source

You need Rust (`rust-toolchain.toml` pins it), Zig (cross compiles the eye tracking helper),
Deno, Flatpak and flatpak-builder, and for the Android app the Android SDK + NDK and JDK 21. On
Nix, `nix develop` (or direnv) gets you everything except the Android SDK/NDK and the JDK.

```sh
# Agent: static aarch64 binary → Flatpak bundle (no emulation needed)
scripts/flatpak.sh                  # → target/flatpak/framemate-agent.flatpak
scripts/flatpak.sh install          # build, install on the Frame via SSH, register the service

# Run the current build on the Frame without packaging
scripts/deploy.sh                   # scripts/deploy.sh logs | stop

# App
cd app
deno install
deno task tauri android build --apk --target aarch64
deno task tauri dev                 # desktop window for UI work
cd ..

# Desktop app: Flatpak on the GNOME runtime (needs org.gnome.Sdk//51 and
# org.freedesktop.Sdk.Extension.rust-stable//26.08 from Flathub)
scripts/flatpak-app.sh              # → target/flatpak/framemate-app.flatpak
scripts/flatpak-app.sh install      # build and install for the current user
```

The scripts reach the Frame as `steamos@frame.local` (change it with `FRAME_HOST`).

## iOS

There's no iOS version yet. I'm working on an experimental build, but I don't have an iPhone to
test it with. If you do and want to help, let me know!

## Contributing

Patches and bug reports are welcome, see [`CONTRIBUTING.md`](CONTRIBUTING.md).
Commits need a `Signed-off-by` line (`git commit -s`); there's no CLA.

## License

FrameMate is free software under the **GNU General Public License v3.0 or
later** ([`LICENSE`](LICENSE)). You may use, study, share and modify it. If you
distribute it, modified or not, free or for money, you must pass on the same
freedoms and make the complete source available under the same license. Closed
forks are not permitted.

Two additional terms apply, in [`LICENSE-EXCEPTION.md`](LICENSE-EXCEPTION.md):
an app store distribution permission under GPL-3.0 §7, and a reservation of the
FrameMate name, logo and application identifiers (forks must use their own).

## Future

- [x] TLS, cert pinning, QR pairing
- [x] Phone notifications in VR
- [x] Linux desktop app
- [x] Eye tracking in the mirror
- [ ] Control downloads (pause, resume, reorder)
- [ ] View and transfer screenshots
- [ ] iOS support

## AI usage

This project used AI for reversing the Steam API (for use in the agent), the frontend of the mobile app, the shell scripts and the Actions used for building the releases.
AI was also used for exploring how the video stream for mirroring and the gaze could be accessed and encoded.

## Credits

- Icons: [Material Symbols](https://github.com/google/material-design-icons) (Apache-2.0); see
  [`app/src/lib/icons/LICENSES.md`](app/src/lib/icons/LICENSES.md).
- Steam Frame controller icons: [Kenney Input Prompts](https://kenney.nl/assets/input-prompts) (CC0)
- Game artwork is loaded from Steam's public CDN.
- FrameMate icon made by me

FrameMate is not affiliated with or endorsed by Valve. Steam, SteamOS and Steam Frame are trademarks of
Valve Corporation.
