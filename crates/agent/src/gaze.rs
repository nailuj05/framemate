//! Gaze highlight for the mirror: a glowing circle where the wearer is looking, drawn into each
//! frame before it is encoded (so it is in sync with the picture and needs nothing from viewers).
//!
//! Opt-in and off by default: where someone looks is personal. The switch lives here rather
//! than in the app because the circle is part of the one stream all viewers share.
//!
//! SteamVR reports gaze to any background application, but only through its client library,
//! which a static binary can't load. `framemate-gaze` (gaze-helper/gaze.c), a small dynamically
//! linked program installed next to the agent, does that as a child process and prints samples;
//! it only runs while the highlight is on and someone is watching.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::Context;
use serde::Serialize;

use crate::hub::Hub;

const HELPER: &str = "framemate-gaze";
/// SteamVR's per-architecture directory for the library the helper loads.
const STEAMVR_PLATFORM: &str = if cfg!(target_arch = "aarch64") { "linuxarm64" } else { "linux64" };
/// A sample older than this isn't drawn: a stalled helper must not leave the circle standing.
const MAX_AGE: Duration = Duration::from_millis(200);
/// Time constant of the circle's easing towards the gaze: enough to calm the eye tracker's
/// jitter, short enough that the circle still keeps up with a glance across the picture.
const SMOOTHING: Duration = Duration::from_millis(70);
/// After the helper ends (SteamVR not running, mostly).
const RETRY_INTERVAL: Duration = Duration::from_secs(5);

/// Where the mirror puts the left eye's picture, measured on a Frame (SteamOS 0.5.12) with a
/// head-locked marker at known directions: straight ahead of the eye lands on `CENTER`, and one
/// unit of tangent is `FOCAL` pixels on both axes. Only known for this one headset view.
const MIRROR_SIZE: (u32, u32) = (1920, 1080);
const MIRROR_FOCAL: f32 = 1081.0;
const MIRROR_CENTER: (f32, f32) = (912.25, 540.0);
const HEADSET_VIEW_LEFT: i32 = 0;

/// For the app, part of the hub state.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct GazeState {
    pub enabled: bool,
    pub status: Status,
    /// Why, for `unsupported` and `error`.
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    #[default]
    Off,
    /// On, but nobody is watching the mirror.
    Idle,
    Starting,
    Tracking,
    /// SteamVR has no valid gaze: headset not worn, eyes closed.
    NoEyes,
    /// The mirror isn't in the one layout the mapping is known for.
    Unsupported,
    Error,
}

/// The switch, kept across restarts in `$XDG_CONFIG_HOME/framemate/gaze`.
pub struct Gaze {
    hub: Arc<Hub>,
    enabled: AtomicBool,
    path: Option<PathBuf>,
}

impl Gaze {
    pub fn load(hub: Arc<Hub>) -> Arc<Self> {
        let path = crate::config::config_dir().ok().map(|dir| dir.join("gaze"));
        let enabled = path.as_ref().and_then(|p| std::fs::read_to_string(p).ok()).is_some_and(|s| s.trim() == "on");
        let gaze = Arc::new(Self { hub, enabled: AtomicBool::new(enabled), path });
        gaze.report(if enabled { Status::Idle } else { Status::Off }, None);
        gaze
    }

    pub fn enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }

    pub fn set_enabled(&self, enabled: bool) {
        if self.enabled.swap(enabled, Ordering::Relaxed) == enabled {
            return;
        }
        tracing::info!("gaze highlight {}", if enabled { "on" } else { "off" });
        if let Some(path) = &self.path
            && let Err(e) = crate::config::write_private(path, if enabled { b"on\n" } else { b"off\n" })
        {
            tracing::warn!("gaze: remembering the setting: {e:#}");
        }
        // The stream thread refines `Idle` with its next frame.
        self.report(if enabled { Status::Idle } else { Status::Off }, None);
    }

    fn report(&self, status: Status, detail: Option<String>) {
        let state = GazeState { enabled: self.enabled(), status, detail };
        self.hub.update_if_changed(|s| &mut s.gaze, state);
    }
}

/// One mirror session's tracking: owns the helper while the highlight is on.
pub struct Session {
    gaze: Arc<Gaze>,
    tracker: Option<Tracker>,
    retry_at: Instant,
    /// The last failure that was logged; retries repeat it every few seconds while SteamVR is down.
    logged: Option<String>,
    /// Where the circle was drawn last, and when.
    drawn: Option<((f32, f32), Instant)>,
}

impl Session {
    pub fn new(gaze: Arc<Gaze>) -> Self {
        Self { gaze, tracker: None, retry_at: Instant::now(), logged: None, drawn: None }
    }

    /// The circle for a frame of this size captured now, if there is one to draw.
    pub fn marker(&mut self, width: u32, height: u32) -> Option<Marker> {
        if !self.gaze.enabled() {
            self.tracker = None;
            return None;
        }
        if self.tracker.is_none() {
            if Instant::now() < self.retry_at {
                return None;
            }
            match Tracker::spawn() {
                Ok(tracker) => {
                    self.tracker = Some(tracker);
                    // Unless it fails right away, `Starting` is replaced within a frame or two.
                    if self.logged.is_none() {
                        self.gaze.report(Status::Starting, None);
                    }
                }
                Err(e) => self.failed(format!("{e:#}")),
            }
        }
        let reading = self.tracker.as_ref()?.read(width, height);
        let now = Instant::now();
        // The circle reappears where the eyes are, it doesn't glide in from where it was last.
        let previous = self.drawn.take().filter(|(_, at)| now.duration_since(*at) <= MAX_AGE);
        if !matches!(reading, Reading::Starting | Reading::Ended(_)) {
            self.logged = None; // connected
        }
        match reading {
            Reading::Point(x, y) => {
                self.gaze.report(Status::Tracking, None);
                let (x, y) = match previous {
                    Some((from, at)) => ease(from, (x, y), now.duration_since(at)),
                    None => (x, y),
                };
                self.drawn = Some(((x, y), now));
                return Some(Marker::new(x, y, height));
            }
            // While retrying, the app keeps showing why rather than flickering.
            Reading::Starting if self.logged.is_some() => {}
            Reading::Starting => self.gaze.report(Status::Starting, None),
            Reading::NoEyes => self.gaze.report(Status::NoEyes, None),
            // Keep the helper: SteamVR's view can't change under it without a restart, and
            // respawning every few seconds would only repeat the answer.
            Reading::Unsupported(why) => self.gaze.report(Status::Unsupported, Some(why)),
            Reading::Ended(why) => self.failed(why),
        }
        None
    }

    /// Drops the helper and tries a new one after `RETRY_INTERVAL`: this is how the highlight
    /// comes back after SteamVR restarts (the helper exits when SteamVR does, or crashes with it).
    fn failed(&mut self, why: String) {
        if self.logged.as_deref() != Some(why.as_str()) {
            tracing::info!("gaze: {why}; retrying every {} s", RETRY_INTERVAL.as_secs());
            self.logged = Some(why.clone());
        }
        self.tracker = None;
        self.retry_at = Instant::now() + RETRY_INTERVAL;
        self.gaze.report(Status::Error, Some(why));
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if self.gaze.enabled() {
            self.gaze.report(Status::Idle, None);
        }
    }
}

/// Exponential easing: `from` moved towards `to` by what `elapsed` allows, independent of the
/// frame rate.
fn ease(from: (f32, f32), to: (f32, f32), elapsed: Duration) -> (f32, f32) {
    let k = 1.0 - (-elapsed.as_secs_f32() / SMOOTHING.as_secs_f32()).exp();
    (from.0 + (to.0 - from.0) * k, from.1 + (to.1 - from.1) * k)
}

enum Reading {
    Point(f32, f32),
    Starting,
    NoEyes,
    Unsupported(String),
    Ended(String),
}

/// What SteamVR's headset view shows, and the left eye's raw projection (tangents).
#[derive(Debug, Clone, Copy, PartialEq)]
struct View {
    width: u32,
    height: u32,
    mode: i32,
    cropped: bool,
    left: f32,
    right: f32,
    top: f32,
    bottom: f32,
}

impl View {
    fn parse(fields: &str) -> Option<Self> {
        let mut f = fields.split_ascii_whitespace();
        let view = Self {
            width: f.next()?.parse().ok()?,
            height: f.next()?.parse().ok()?,
            mode: f.next()?.parse().ok()?,
            cropped: f.next()? != "0",
            left: f.next()?.parse().ok()?,
            right: f.next()?.parse().ok()?,
            top: f.next()?.parse().ok()?,
            bottom: f.next()?.parse().ok()?,
        };
        let sane = |min: f32, max: f32| min.is_finite() && max.is_finite() && min < 0.0 && max > 0.0;
        (sane(view.left, view.right) && sane(view.top, view.bottom)).then_some(view)
    }

    /// Why the measured mapping doesn't apply to frames of this size, if it doesn't.
    fn unsupported(&self, width: u32, height: u32) -> Option<String> {
        if (self.width, self.height) != MIRROR_SIZE || (width, height) != MIRROR_SIZE {
            return Some(format!(
                "mirror is {width}×{height} (headset view {}×{}), the highlight only knows {}×{}",
                self.width, self.height, MIRROR_SIZE.0, MIRROR_SIZE.1
            ));
        }
        if self.mode != HEADSET_VIEW_LEFT || self.cropped {
            return Some("the headset view isn't the uncropped left eye".into());
        }
        None
    }

    /// Left-eye NDC (x right, y up, as `GetEyeTrackedFoveationCenter` gives it) to mirror pixels.
    /// NDC spans the raw projection linearly; despite its name, `top` is the downward extent.
    fn pixel(self, ndc: (f32, f32)) -> (f32, f32) {
        let right = self.left + (ndc.0 + 1.0) / 2.0 * (self.right - self.left);
        let up = self.top + (ndc.1 + 1.0) / 2.0 * (self.bottom - self.top);
        (MIRROR_CENTER.0 + MIRROR_FOCAL * right, MIRROR_CENTER.1 - MIRROR_FOCAL * up)
    }
}

#[derive(Default)]
struct Shared {
    view: Option<View>,
    /// Latest valid gaze in NDC, and when it arrived.
    sample: Option<((f32, f32), Instant)>,
    ended: Option<String>,
}

struct Tracker {
    child: Child,
    shared: Arc<Mutex<Shared>>,
}

impl Tracker {
    fn spawn() -> anyhow::Result<Self> {
        let helper = helper_path()?;
        let steamvr = SteamVr::find()?;
        let mut child = Command::new(&helper)
            .arg(&steamvr.library)
            // The library looks its runtime up in the same registry we did.
            .env("XDG_CONFIG_HOME", &steamvr.config_home)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            // SteamVR's library complains there; that belongs in the journal.
            .stderr(Stdio::inherit())
            .spawn()
            .with_context(|| format!("starting {}", helper.display()))?;
        let stdout = child.stdout.take().expect("piped stdout");
        let shared = Arc::new(Mutex::new(Shared::default()));
        let thread_shared = shared.clone();
        std::thread::Builder::new()
            .name("gaze".into())
            .spawn(move || {
                let mut error = None;
                for line in BufReader::new(stdout).lines() {
                    let Ok(line) = line else { break };
                    let mut shared = thread_shared.lock().unwrap();
                    match line.split_once(' ').unwrap_or((&line, "")) {
                        ("g", point) => {
                            let ndc = point.split_once(' ').and_then(|(x, y)| Some((x.parse().ok()?, y.parse().ok()?)));
                            shared.sample = ndc.map(|ndc| (ndc, Instant::now()));
                        }
                        ("n", _) => shared.sample = None,
                        ("view", fields) => {
                            shared.view = View::parse(fields);
                            tracing::info!("gaze: helper connected, view {fields}");
                        }
                        ("err", text) => error = Some(text.to_owned()),
                        _ => tracing::debug!("gaze: unexpected helper output: {line}"),
                    }
                }
                let why = error.unwrap_or_else(|| "the gaze helper stopped".into());
                thread_shared.lock().unwrap().ended = Some(why);
            })
            .context("spawning the gaze reader thread")?;
        Ok(Self { child, shared })
    }

    fn read(&self, width: u32, height: u32) -> Reading {
        let shared = self.shared.lock().unwrap();
        if let Some(why) = &shared.ended {
            return Reading::Ended(why.clone());
        }
        let Some(view) = shared.view else {
            return Reading::Starting;
        };
        if let Some(why) = view.unsupported(width, height) {
            return Reading::Unsupported(why);
        }
        match shared.sample {
            Some((ndc, at)) if at.elapsed() <= MAX_AGE => {
                let (x, y) = view.pixel(ndc);
                Reading::Point(x, y)
            }
            _ => Reading::NoEyes,
        }
    }
}

/// Installed next to the agent (Flatpak: /app/bin); `FRAMEMATE_GAZE_HELPER` overrides.
fn helper_path() -> anyhow::Result<PathBuf> {
    if let Some(path) = std::env::var_os("FRAMEMATE_GAZE_HELPER") {
        return Ok(path.into());
    }
    let agent = std::env::current_exe().context("locating the agent binary")?;
    let path = agent.with_file_name(HELPER);
    anyhow::ensure!(path.exists(), "the gaze helper ({}) isn't installed", path.display());
    Ok(path)
}

/// Where SteamVR is, from OpenVR's path registry (`openvr/openvrpaths.vrpath`).
struct SteamVr {
    library: PathBuf,
    /// The config directory the registry was found in. The agent's own XDG_CONFIG_HOME can be
    /// another one (the Flatpak's, or the one deploy.sh sets), so the helper is told.
    config_home: PathBuf,
}

impl SteamVr {
    fn find() -> anyhow::Result<Self> {
        let home = std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config"));
        let candidates = [std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from), home];
        for config_home in candidates.into_iter().flatten() {
            let Ok(registry) = std::fs::read_to_string(config_home.join("openvr/openvrpaths.vrpath")) else {
                continue;
            };
            let library = match std::env::var_os("FRAMEMATE_OPENVR_LIB") {
                Some(path) => Some(PathBuf::from(path)),
                None => runtimes(&registry).iter().map(|runtime| client_library(runtime)).find(|lib| lib.exists()),
            };
            let library = library.context("SteamVR's client library (libopenvr_api.so) wasn't found")?;
            return Ok(Self { library, config_home });
        }
        anyhow::bail!("SteamVR isn't set up for this user (no openvrpaths.vrpath)")
    }
}

/// The runtime directories a path registry lists.
fn runtimes(registry: &str) -> Vec<PathBuf> {
    let Ok(registry) = serde_json::from_str::<serde_json::Value>(registry) else {
        return Vec::new();
    };
    let runtimes = registry.get("runtime").and_then(|r| r.as_array());
    runtimes.into_iter().flatten().filter_map(|r| r.as_str()).map(PathBuf::from).collect()
}

fn client_library(runtime: &Path) -> PathBuf {
    runtime.join("bin").join(STEAMVR_PLATFORM).join("libopenvr_api.so")
}

impl Drop for Tracker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The circle: an outline a few degrees wide (the eye tracker is about that accurate) that is
/// crisp on the inside and fades out as a glow on the outside. Nothing is drawn inside it, so
/// what is being looked at stays visible.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Marker {
    x: f32,
    y: f32,
    radius: f32,
}

/// The app's accent (`--accent` in app.css, #1a9fff), as RGB and as BT.709 limited-range YCbCr
/// (what `rgb_to_nv12` produces for it).
const COLOR_RGB: [u8; 3] = [26, 159, 255];
const COLOR_YUV: [u8; 3] = [134, 184, 66];
/// Opacity of the outline itself; the glow falls off from there.
const PEAK_ALPHA: f32 = 0.6;
/// The outline's width and how far the glow reaches beyond it, as fractions of the radius.
const LINE: f32 = 0.06;
const GLOW: f32 = 0.45;
/// Width of the antialiased inner edge, in pixels.
const EDGE: f32 = 1.5;

impl Marker {
    fn new(x: f32, y: f32, frame_height: u32) -> Self {
        // ~2.6° at the mirror's scale.
        Self { x, y, radius: frame_height as f32 * 0.045 }
    }

    /// The same circle on a picture scaled by `factor`.
    pub fn scaled(self, factor: f32) -> Self {
        Self { x: self.x * factor, y: self.y * factor, radius: self.radius * factor }
    }

    /// Opacity at a pixel centre: nothing inside the radius, the outline at it, then the glow
    /// easing out to nothing.
    fn alpha(&self, x: usize, y: usize) -> f32 {
        let d = ((x as f32 + 0.5 - self.x).powi(2) + (y as f32 + 0.5 - self.y).powi(2)).sqrt();
        let beyond = d - self.radius;
        let shape = if beyond < 0.0 {
            (1.0 + beyond / EDGE).max(0.0)
        } else {
            let fade = ((beyond - self.radius * LINE) / (self.radius * GLOW)).clamp(0.0, 1.0);
            (1.0 - fade) * (1.0 - fade)
        };
        shape * PEAK_ALPHA
    }

    /// The pixels the circle can touch, clipped to a `width`×`height` picture.
    fn bounds(&self, width: usize, height: usize) -> Option<(std::ops::Range<usize>, std::ops::Range<usize>)> {
        if !(self.x.is_finite() && self.y.is_finite()) {
            return None;
        }
        let reach = self.radius * (1.0 + LINE + GLOW) + 1.0;
        let clip = |center: f32, limit: usize| {
            let start = (center - reach).floor().max(0.0) as usize;
            let end = ((center + reach).ceil().max(0.0) as usize).min(limit);
            (start < end).then_some(start..end)
        };
        Some((clip(self.x, width)?, clip(self.y, height)?))
    }

    /// Onto packed RGBA rows of `stride` bytes.
    pub fn draw_rgba(&self, dst: &mut [u8], stride: usize, width: usize, height: usize) {
        let Some((xs, ys)) = self.bounds(width, height) else { return };
        for y in ys {
            for x in xs.clone() {
                let alpha = self.alpha(x, y);
                if alpha > 0.0 {
                    let px = &mut dst[y * stride + x * 4..][..3];
                    for (channel, color) in px.iter_mut().zip(COLOR_RGB) {
                        *channel = blend(*channel, color, alpha);
                    }
                }
            }
        }
    }

    /// Onto NV12: `plane_height` rows of Y, then the interleaved UV rows, all `stride` bytes wide.
    pub fn draw_nv12(&self, dst: &mut [u8], stride: usize, plane_height: usize, width: usize, height: usize) {
        let (width, height) = (width & !1, height & !1);
        let Some((xs, ys)) = self.bounds(width, height) else { return };
        let (luma, chroma) = dst.split_at_mut(stride * plane_height);
        for y in ys.clone() {
            for x in xs.clone() {
                let alpha = self.alpha(x, y);
                if alpha > 0.0 {
                    let px = &mut luma[y * stride + x];
                    *px = blend(*px, COLOR_YUV[0], alpha);
                }
            }
        }
        // One chroma pair per 2×2 block, with the block's mean opacity.
        for y in (ys.start & !1..ys.end).step_by(2) {
            for x in (xs.start & !1..xs.end).step_by(2) {
                let alpha =
                    (self.alpha(x, y) + self.alpha(x + 1, y) + self.alpha(x, y + 1) + self.alpha(x + 1, y + 1)) / 4.0;
                if alpha > 0.0 {
                    let uv = &mut chroma[y / 2 * stride + x..][..2];
                    uv[0] = blend(uv[0], COLOR_YUV[1], alpha);
                    uv[1] = blend(uv[1], COLOR_YUV[2], alpha);
                }
            }
        }
    }
}

fn blend(under: u8, over: u8, alpha: f32) -> u8 {
    (f32::from(under) + (f32::from(over) - f32::from(under)) * alpha).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As the helper printed it on the Frame the mapping was measured on.
    const VIEW: &str = "1920 1080 0 0 -1.690950 1.197370 -1.702700 1.190500";

    fn view() -> View {
        View::parse(VIEW).unwrap()
    }

    /// The wearer fixated a head-locked marker at seven directions: SteamVR's left-eye NDC
    /// against where the marker showed up in the mirror. The eye tracker is a few degrees off
    /// (19 px ≈ 1°), so this pins the axes, signs and scale, not exact pixels.
    #[test]
    fn gaze_lands_on_the_fixated_marker() {
        let measured: [((f32, f32), (f32, f32)); 7] = [
            ((0.1797, 0.1707), (936.0, 540.0)),
            ((0.4937, 0.1915), (1368.0, 540.0)),
            ((-0.0989, 0.1112), (503.0, 540.0)),
            ((0.1875, 0.3778), (936.0, 215.0)),
            ((0.1802, -0.0479), (936.0, 864.0)),
            ((0.4087, 0.2888), (1260.0, 323.0)),
            ((-0.0365, 0.0180), (611.0, 756.0)),
        ];
        let view = view();
        let (mut sum_x, mut sum_y) = (0.0, 0.0);
        for (ndc, marker) in measured {
            let (x, y) = view.pixel(ndc);
            let (dx, dy) = (x - marker.0, y - marker.1);
            assert!(dx.abs() < 60.0 && dy.abs() < 110.0, "{ndc:?} -> ({x:.0}, {y:.0}), marker at {marker:?}");
            sum_x += dx.abs();
            sum_y += dy.abs();
        }
        assert!(sum_x / 7.0 < 25.0 && sum_y / 7.0 < 40.0, "mean error {:.0}, {:.0} px", sum_x / 7.0, sum_y / 7.0);
    }

    #[test]
    fn straight_ahead_of_the_eye_is_the_measured_centre() {
        let v = view();
        // NDC of tangent (0, 0) for this projection.
        let ndc = (-(v.left + v.right) / (v.right - v.left), -(v.top + v.bottom) / (v.bottom - v.top));
        let (x, y) = v.pixel(ndc);
        assert!((x - MIRROR_CENTER.0).abs() < 0.01 && (y - MIRROR_CENTER.1).abs() < 0.01);
        // Looking up moves the circle up the picture, looking right moves it right.
        assert!(v.pixel((ndc.0, ndc.1 + 0.1)).1 < y);
        assert!(v.pixel((ndc.0 + 0.1, ndc.1)).0 > x);
    }

    #[test]
    fn reads_the_path_registry() {
        let registry = r#"{
            "config": ["/home/steamos/.config/openvr/config"],
            "external_drivers": ["/home/steamos/some-driver"],
            "jsonid": "vrpathreg",
            "runtime": ["/opt/steamvr", 7, "/other/steamvr"],
            "version": 1
        }"#;
        assert_eq!(runtimes(registry), [PathBuf::from("/opt/steamvr"), PathBuf::from("/other/steamvr")]);
        assert!(runtimes(r#"{"runtime": "/opt/steamvr"}"#).is_empty());
        assert!(runtimes("not json").is_empty());
        let library = client_library(Path::new("/opt/steamvr"));
        assert!(library.starts_with("/opt/steamvr/bin") && library.ends_with("libopenvr_api.so"));
    }

    #[test]
    fn eases_towards_the_gaze() {
        let (from, to) = ((100.0, 500.0), (400.0, 200.0));
        assert_eq!(ease(from, to, Duration::ZERO), from);
        // One time constant covers 63 % of the way, on both axes.
        let (x, y) = ease(from, to, SMOOTHING);
        assert!((x - 289.6).abs() < 0.5 && (y - 310.4).abs() < 0.5, "({x}, {y})");
        // Two 30 fps frames get as far as one frame of twice the length.
        let frame = Duration::from_secs_f32(1.0 / 30.0);
        let twice = ease(ease(from, to, frame), to, frame);
        let once = ease(from, to, frame * 2);
        assert!((twice.0 - once.0).abs() < 0.01 && (twice.1 - once.1).abs() < 0.01);
        // A glance is all but there within a quarter of a second.
        let (x, _) = ease(from, to, Duration::from_millis(250));
        assert!((x - to.0).abs() < 10.0, "{x}");
    }

    #[test]
    fn only_the_measured_view_is_supported() {
        let v = view();
        assert_eq!(v.unsupported(1920, 1080), None);
        assert!(v.unsupported(1280, 720).is_some());
        assert!(View { mode: 2, ..v }.unsupported(1920, 1080).is_some());
        assert!(View { cropped: true, ..v }.unsupported(1920, 1080).is_some());
        assert!(View { width: 1280, height: 720, ..v }.unsupported(1920, 1080).is_some());
    }

    #[test]
    fn rejects_garbled_views() {
        assert!(View::parse("1920 1080 0 0 -1.69 1.19").is_none());
        assert!(View::parse("1920 1080 0 0 nan 1.19 -1.7 1.19").is_none());
        assert!(View::parse("1920 1080 0 0 0 0 0 0").is_none());
    }

    #[test]
    fn draws_an_outline_that_glows_outwards() {
        let (w, h) = (128, 96);
        let marker = Marker { x: 64.0, y: 48.0, radius: 20.0 };
        let mut rgba = vec![0u8; w * h * 4];
        marker.draw_rgba(&mut rgba, w * 4, w, h);
        let blue = |x: usize| rgba[(48 * w + x) * 4 + 2];
        assert!((140..=160).contains(&blue(84)), "the outline, at its peak opacity: {}", blue(84));
        assert!(blue(84) > blue(88) && blue(88) > blue(92) && blue(92) > 0, "the glow fades outwards");
        assert_eq!(blue(96), 0, "and ends");
        assert_eq!(blue(64), 0, "nothing in the middle");
        assert_eq!(blue(80), 0, "crisp on the inside");
        assert_eq!(rgba[(48 * w + 84) * 4 + 3], 0, "alpha byte left alone");

        // Black NV12 (Y 16, UV 128) with two padding rows, as the encoder aligns its input.
        let plane = h + 2;
        let mut nv12 = vec![16u8; w * plane];
        nv12.extend(vec![128u8; w * plane / 2]);
        marker.draw_nv12(&mut nv12, w, plane, w, h);
        assert!(nv12[48 * w + 84] > 70, "luma on the outline");
        assert_eq!(nv12[48 * w + 64], 16);
        assert_eq!(nv12[48 * w + 100], 16);
        let uv = &nv12[w * plane + 24 * w + 84..][..2];
        assert!(uv[0] > 145 && uv[1] < 110, "blue chroma on the outline: {uv:?}");
        assert_eq!(&nv12[w * plane + 24 * w + 100..][..2], &[128, 128]);
    }

    #[test]
    fn clips_at_the_edges() {
        let (w, h) = (64, 48);
        for (x, y) in [(-5.0, -5.0), (63.0, 47.0), (200.0, 20.0), (20.0, -200.0), (f32::NAN, 10.0)] {
            let marker = Marker { x, y, radius: 12.0 };
            let mut rgba = vec![0u8; w * h * 4];
            marker.draw_rgba(&mut rgba, w * 4, w, h);
            let mut nv12 = vec![16u8; w * h * 3 / 2];
            marker.draw_nv12(&mut nv12, w, h, w, h);
        }
        // An odd picture size: the last column and row have no chroma and stay untouched.
        let marker = Marker { x: 62.0, y: 46.0, radius: 12.0 };
        let mut nv12 = vec![16u8; 64 * 48 * 3 / 2];
        marker.draw_nv12(&mut nv12, 64, 48, 63, 47);
        assert!((0..48).all(|y| nv12[y * 64 + 63] == 16));
    }

    #[test]
    fn marker_color_matches_the_encoder_conversion() {
        // BT.709 limited range, the same integer arithmetic as encoder::nv12_rows_scalar's luma.
        let [r, g, b] = COLOR_RGB.map(u32::from);
        let y = ((47 * r + 157 * g + 16 * b + 128) >> 8) + 16;
        assert!((y as i32 - i32::from(COLOR_YUV[0])).abs() <= 2, "luma {y}");
    }
}
