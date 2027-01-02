<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/framemate-white.png">
    <img src="assets/framemate-white.png" alt="FrameMate logo" width="128">
  </picture>
</p>

<h1 align="center">FrameMate</h1>

<p align="center">
  A companion app for the <b>Steam Frame</b>: mirror the headset to your phone, receive phone notifications in VR, keep an eye on battery, controllers, downloads and what's playing. <a href="https://youtu.be/Tva1_8JajW4">Demo Video</a>
</p>

## At a glance

<p align="center">
  <img src="docs/screenshots/home.png" alt="Home: headset and controller batteries, now playing, active download" width="250">
  &nbsp;
  <img src="docs/screenshots/downloads.png" alt="Downloads: queue with progress and recently finished games" width="250">
  &nbsp;
  <img src="docs/screenshots/system.png" alt="System: headset, performance and network details" width="250">
</p>

## Mirroring

<p align="center">
  <img src="docs/screenshots/mirroring.png" alt="Mirroring in fullscreen landscape on a phone" width="760">
</p>

FrameMate can mirror your headset view to your phone. An easy way to show friends what you are doing, guide someone in VR 
or check in on a session. The mirror is the exact headset view, including the passthrough video. 
Encoding is done using hardware acceleration to minimize load.

## Notifications in VR

<p align="center">
  <img src="docs/screenshots/notif-vr.jpg" alt="A phone notification shown as a Steam toast in the SteamVR dashboard" width="760">
</p>

Notifications you get on your phone can be mirrored in VR. They will show up in the headset as Steam notifications.
This way you will never miss a bunch of calls and texts while you are immersed in VR. 
It is a opt-in feature and you can select which apps notifications you want in there.
Android only: iOS doesn't let apps read other apps' notifications.

## Features

- **Headset battery** – the same percentage Steam shows in the headset, charging state,
  time left or time to full, and current power draw.
- **Controller batteries** – both controllers, including while they sleep (the last known
  level is remembered across restarts).
- **Now playing** – the running game with its Steam artwork.
- **Downloads** – the Frame's download queue with progress, speed and time left, plus recently
  finished updates. Downloads of your other PCs (Steam Remote Downloads) are left out.
- **Mirroring** – see above. Three quality levels: High sends the headset's 1080p, Medium and
  Low send 720p with half and a quarter of the data, for when the picture stutters on weak Wi-Fi.
  The setting applies to everyone watching. When there is no picture, the mirror says why
  (headset asleep, Steam not running, connection too slow).
- **Gaze highlight** – a glowing circle in the mirrored picture shows where the wearer is looking,
  from the Frame's eye tracking. It's opt-in: off by default, you turn it on with the eye button
  on the mirror.
  looks outside the mirrored area.
- **Phone notifications in VR** (Android) – your phone's notifications show up in the headset as normal
  Steam toasts. It's opt-in: off by default, you turn it on with the bell in the app's top bar.
  Apps you don't want in there can be switched off in the settings. Turn it off again just as
  quickly, e.g. when someone else is wearing the headset. Nothing gets stored, it only goes from your phone to your Frame.
- **System** – performance profile, CPU/GPU settings, network throughput, SteamOS and Steam
  client versions, battery temperature and health.
- **Encrypted** – the phone talks to the Frame over TLS, pinned to the Frame's own key from the
  pairing code. Implementation inspired by KDEConnect
  - **Lightweight** – the agent on the Frame is a single static binary (~6.5 MB, a few MB of
  RAM) that idles at practically zero CPU. The gaze highlight adds a small helper process
  (about 14 MB of RAM, nearly all of it SteamVR's own client library) that only runs while the
  highlight is on and someone is watching.

## Installation

You need a Steam Frame and an Android phone, an iPhone (experimental) or a Linux desktop on the same network.

### 1. Agent on the Steam Frame

Open a terminal on the Frame via SSH (recommended), or Desktop Mode -> Konsole
([see here](TROUBLESHOOTING.md#installing-from-desktop-mode)), and run:

```sh
curl -LsSf https://raw.githubusercontent.com/nailuj05/framemate/main/scripts/install.sh | sh
```

That installs the Flatpak, registers the user service, runs a self check and prints the pairing
QR code. Re-run the same command to update. If you'd rather not pipe a script into a shell,
[read it first](scripts/install.sh); it only runs the manual commands below.

<details>
<summary>Or do it by hand</summary>

```sh
curl -LO https://github.com/nailuj05/framemate/releases/latest/download/framemate-agent.flatpak
flatpak install --user -y framemate-agent.flatpak
flatpak run --user dev.framemate.Agent install-service
flatpak run --user dev.framemate.Agent pair
rm framemate-agent.flatpak
```
</details>

- `flatpak install` pulls the Freedesktop runtime from Flathub if it isn't installed yet
  (about 270 MB, once).
- `install-service` registers a user service, so the agent starts with every boot (in
  Game Mode too) and restarts it right away, then runs a self check.
  In Desktop Mode it can't start the agent right away (the nested desktop has no access to the
  user's systemd); the agent then starts with the next restart, and the command prints how to
  start it immediately. Either way `pair` prints the pairing code afterwards.
- `flatpak run --user dev.framemate.Agent pair` prints the pairing code again, as a QR code and
  as plain text for terminals too narrow to draw it. It contains the access token, so treat it
  like a password.
- `flatpak run --user dev.framemate.Agent check` repeats the self check, which helps when the app
  can't connect. `token` prints just the token. `rotate-token` replaces it, so run `pair`
  afterwards and scan again: the app takes the token from the pairing code. Rotating leaves the
  encryption key alone, so it doesn't change who the app trusts.

To **remove** it:

```sh
curl -LsSf https://raw.githubusercontent.com/nailuj05/framemate/main/scripts/install.sh | sh -s -- uninstall
```

### 2. App on your phone

1. Download `framemate.apk` from the [latest release](../../releases/latest) on your phone.
2. Open it and allow your browser/file manager to install apps when Android asks.
3. In the app's **Settings** tab, tap **Scan pairing code** and point the camera at the QR code
   from step 1. The code contains all information the app needs to find your frame, authenticate with it and verify its certificate.

#### Or on your iPhone (experimental)

There is no App Store version: the release has an unsigned `framemate-unsigned.ipa` that you sign
with your own (free) Apple ID while installing it, through [SideStore](https://sidestore.io) or
[AltStore](https://altstore.io). The iOS build hasn't been tested much yet, so please report what
works and what doesn't. Phone notifications in VR aren't available on iOS.

1. Set up SideStore (or AltStore) on your iPhone, following its own guide.
2. In SideStore, add this source:
   ```
   https://github.com/nailuj05/framemate/releases/latest/download/sidestore.json
   ```
   and install FrameMate from it. It shows new releases there as updates. (Or download
   `framemate-unsigned.ipa` from the [latest release](../../releases/latest) and open it in
   SideStore.)
3. Turn on **Developer Mode** when iOS asks for it (Settings → Privacy & Security).
4. Open FrameMate, allow access to the local network, then pair like on Android: **Settings** →
   **Scan pairing code**.

With a free Apple ID the signature lasts 7 days: SideStore/AltStore refresh it in the background
(AltStore needs AltServer running on your computer for that). If it lapses, the app won't open
until it's refreshed; its pairing stays. Free Apple IDs allow up to 3 sideloaded apps at once.

### 3. App on your Linux desktop (optional)

The same app also runs as a desktop window, with the mirrored picture next to the stats.

```sh
curl -LO https://github.com/nailuj05/framemate/releases/latest/download/framemate-app.flatpak
flatpak install --user -y framemate-app.flatpak
flatpak run dev.framemate.App
```

There is no camera scan on the desktop: in **Settings**, paste the pairing code that `flatpak run --user dev.framemate.Agent pair` prints on the Frame.

### Troubleshooting

If you encounter any issues please check out [TROUBLESHOOTING](TROUBLESHOOTING.md).

## Good to know

- **Unofficial.** FrameMate relies on undocumented Steam internals. A Steam or SteamOS update can
  break parts of it until the agent is updated. Tested up to SteamOS 0.5.12; on a newer
  release the app's System tab and the agent's `check` say so.
- **Encrypted, local network only.** The app connects on port 7381 over TLS, pinned to the key
  whose fingerprint came from the pairing code, so nobody else on the network can read the token
  or watch your Mirroring. Port 7380 serves the same API in plain HTTP but binds to `127.0.0.1`,
  so only the Frame itself can reach it. Set `FRAMEMATE_LISTEN=[::]:7380` to expose it on your
  LAN, and remember the token then travels in clear. Don't expose either port to the internet.
  The agent also rejects connections from public addresses outside your network, which matters
  for IPv6, where the Frame is globally addressable.
- **Developer Mode.** FrameMate doesn't depend on it. Note that while it is on, SteamOS's devkit
  service exposes Steam's debugging interface to your whole network (port 8081); FrameMate never
  uses that port.
- **Battery percentage.** FrameMate shows the percentage Steam shows. The raw value of the
  battery gauge is lower (Steam scales it), so other tools may report a different number.

## Building from source

Requirements: Rust (`rust-toolchain.toml` pins the toolchain and target), Zig (as the C cross
compiler for the gaze helper), Deno, Flatpak, and for
the app the Android SDK + NDK and JDK 21. On Nix, `nix develop` (or direnv) gives you the pinned Rust
toolchain with the musl and Android targets, Deno and the rest; the Android SDK/NDK and JDK are not
included.

```sh
# Agent: static aarch64 binary → Flatpak bundle (no flatpak-builder or emulation needed)
scripts/flatpak.sh                  # → target/flatpak/framemate-agent.flatpak
scripts/flatpak.sh install          # build, install on the Frame via SSH, register the service

# Development loop: run the current build on the Frame without packaging
scripts/deploy.sh                   # scripts/deploy.sh logs | stop

# App
cd app
deno install
deno task tauri android build --apk --target aarch64
deno task tauri dev                   # desktop window for UI work
cd ..

# iOS app (macOS + Xcode only; CI does this on a macOS runner)
cd app
deno task tauri ios init
deno task tauri ios build --no-sign   # unsigned .ipa, as released
cd ..

# Desktop app: Flatpak bundle on the GNOME runtime (needs flatpak-builder, org.gnome.Sdk//51 and
# org.freedesktop.Sdk.Extension.rust-stable//26.08 from Flathub)
scripts/flatpak-app.sh              # → target/flatpak/framemate-app.flatpak
scripts/flatpak-app.sh install      # build and install for the current user
```

`scripts/*.sh` reach the Frame as `steamos@frame.local` (override with `FRAME_HOST`).

### Agent API

| Endpoint | |
|---|---|
| `GET /api/state` | full state as JSON |
| `GET /api/ws` | the same, pushed on every change |
| `GET /api/stream/ws` | mirroring: `{codec}` header, fMP4 init segment, one fragment per frame |
| `POST /api/notify` | toast in the headset: `{app, title, body, icon}` → `{"result": "shown"}`, `"saved"` (headset asleep: no toast, but in its notification list) or `"headset_asleep"` |
| `GET /healthz` | liveness, the only route without auth |

Reachable off the Frame on `https://<frame>:7381`. The agent signs its own certificate and the
app pins it by fingerprint, so other clients need to skip chain verification (`curl -k`). Plain
HTTP lives on `127.0.0.1:7380`, which only the Frame itself can reach.

Authenticate with `?token=<token>` or `Authorization: Bearer <token>`.

## iOS Support

An unsigned iOS build is released with every version, built on a macOS CI runner (see
[installation](#or-on-your-iphone-experimental)). I don't have an iPhone to test it on, so it's
experimental: if you try it, please report what works, especially pairing and mirroring.
Notifications in VR are Android only, iOS doesn't allow reading other apps' notifications.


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

- [x] TLS Support, Cert pinning, QR pairing
- [x] Mobile Notifications in VR
- [ ] PWA for the mobile client (light version)
- [ ] Control Downloads (pause, resume, reorder)
- [ ] View and Transfer Screenshots
- [ ] iOS Support (experimental build available, needs testing)

## AI usage

This project used AI for reversing the Steam API (for use in the agent), the frontend of the mobile app, the shell scripts and the Actions used for building the releases. 
AI was also used for exploring how the Video Stream for Mirroring and the Gaze could be accessed and encoded.

## Credits

- Icons: [Material Symbols](https://github.com/google/material-design-icons) (Apache-2.0); see
  [`app/src/lib/icons/LICENSES.md`](app/src/lib/icons/LICENSES.md).
- Steam Frame Controller Icons: [Kenney Input Prompts](https://kenney.nl/assets/input-prompts) (CC0)
- Game artwork is loaded from Steam's public CDN.
- FrameMate Icon made by me

FrameMate is not affiliated with or endorsed by Valve. Steam, SteamOS and Steam Frame are trademarks of
Valve Corporation.
