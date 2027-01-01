//! H.264 on the `iris` V4L2 stateful encoder (`/dev/video23`) via raw multiplanar M2M ioctls
//! (GStreamer's `v4l2h264enc` can't negotiate with this driver). Input is RGBA where the
//! driver takes it (kernel 6.18, SteamOS 0.4) and the encoder does the YUV conversion;
//! kernel 7.2 (SteamOS 0.5) dropped RGBA input, so there we convert to NV12 manually.
//!
//! Driver quirks: STREAMOFF on a never-started queue returns EBUSY; height is aligned to 16
//! (1080 -> 1088) and the SPS crops it back.

use std::fs::{File, OpenOptions};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::fs::OpenOptionsExt;

use anyhow::{Context, Result, bail};

use crate::gaze::Marker;
use crate::v4l2::{self, Format, Mapping, StreamParm, TYPE_CAPTURE_MPLANE, TYPE_OUTPUT_MPLANE, fourcc};

const CID_B_FRAMES: u32 = 0x0099_09ca;
const CID_GOP_SIZE: u32 = 0x0099_09cb;
const CID_BITRATE_MODE: u32 = 0x0099_09ce; // 0 VBR, 1 CBR
const CID_BITRATE: u32 = 0x0099_09cf;
const CID_FORCE_KEY_FRAME: u32 = 0x0099_09e5;
const CID_H264_PROFILE: u32 = 0x0099_0a6b; // 4 = High
const CID_PREPEND_SPS_PPS_TO_IDR: u32 = 0x0099_0b84;

const BUFFER_COUNT: u32 = 4;
/// How long `encode` waits for the frame it just queued; encoding 1080p takes a few ms.
const OUTPUT_WAIT_MS: u32 = 25;

#[derive(Debug, Clone, Copy)]
pub struct Config {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub bitrate: u32,
    pub gop: u32,
}

/// A source frame in packed 24-bit RGB.
pub struct RgbFrame<'a> {
    pub data: &'a [u8],
    pub width: usize,
    pub height: usize,
    pub stride: usize,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Input {
    Rgba,
    Nv12,
}

pub struct Encoder {
    file: File,
    input: Input,
    /// Driver-aligned input layout.
    height: usize,
    stride: usize,
    sizeimage: usize,
    outputs: Vec<Mapping>,
    free_outputs: Vec<u32>,
    captures: Vec<Mapping>,
}

impl Encoder {
    pub fn open(path: &str, config: Config) -> Result<Self> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(path)
            .with_context(|| format!("opening {path}"))?;
        let fd = file.as_raw_fd();

        // Coded format first, then the raw input format (stateful encoder sequence).
        let mut capture = Format::mplane(TYPE_CAPTURE_MPLANE, config.width, config.height, fourcc(b"H264"));
        v4l2::ioctl(fd, v4l2::VIDIOC_S_FMT, &mut capture).context("S_FMT capture")?;
        let set_input = |format: &[u8; 4]| -> Result<Option<Format>> {
            let mut output = Format::mplane(TYPE_OUTPUT_MPLANE, config.width, config.height, fourcc(format));
            output.set_rec709();
            v4l2::ioctl(fd, v4l2::VIDIOC_S_FMT, &mut output).context("S_FMT output")?;
            Ok((output.u32_at(8) == fourcc(format)).then_some(output))
        };
        let (input, output) = match set_input(b"AB24")? {
            Some(output) => (Input::Rgba, output),
            None => match set_input(b"NV12")? {
                Some(output) => (Input::Nv12, output),
                None => bail!("encoder takes neither RGBA nor NV12 input"),
            },
        };
        tracing::info!("encoder: {input:?} input");

        let mut parm = StreamParm { kind: TYPE_OUTPUT_MPLANE, parm: [0; 50] };
        parm.parm[2] = 1; // timeperframe numerator
        parm.parm[3] = config.fps; // timeperframe denominator
        if let Err(e) = v4l2::ioctl(fd, v4l2::VIDIOC_S_PARM, &mut parm) {
            tracing::warn!("encoder: S_PARM: {e}");
        }
        for (name, id, value) in [
            ("bitrate mode", CID_BITRATE_MODE, 1),
            ("bitrate", CID_BITRATE, config.bitrate as i32),
            ("gop", CID_GOP_SIZE, config.gop as i32),
            ("b-frames", CID_B_FRAMES, 0),
            ("profile", CID_H264_PROFILE, 4),
            // Every keyframe carries SPS/PPS, so viewers can join mid-stream.
            ("prepend sps/pps", CID_PREPEND_SPS_PPS_TO_IDR, 1),
        ] {
            if let Err(e) = v4l2::set_control(fd, id, value) {
                tracing::warn!("encoder: setting {name}: {e}");
            }
        }

        let outputs = v4l2::request_buffers(fd, TYPE_OUTPUT_MPLANE, BUFFER_COUNT)?;
        let captures = v4l2::request_buffers(fd, TYPE_CAPTURE_MPLANE, BUFFER_COUNT)?;
        for index in 0..captures.len() as u32 {
            v4l2::queue(fd, TYPE_CAPTURE_MPLANE, index, 0, 0)?;
        }
        v4l2::stream(fd, TYPE_OUTPUT_MPLANE, true).context("STREAMON output")?;
        v4l2::stream(fd, TYPE_CAPTURE_MPLANE, true).context("STREAMON capture")?;

        Ok(Self {
            input,
            height: output.u32_at(4) as usize,
            stride: output.u32_at(24) as usize,
            sizeimage: output.u32_at(20) as usize,
            free_outputs: (0..outputs.len() as u32).rev().collect(),
            outputs,
            captures,
            file,
        })
    }

    pub fn force_keyframe(&self) {
        if let Err(e) = v4l2::set_control(self.fd(), CID_FORCE_KEY_FRAME, 1) {
            tracing::warn!("encoder: force keyframe: {e}");
        }
    }

    /// `sink` gets each finished access unit (Annex B) and whether it's a keyframe.
    /// Timestamps must increase: rate control uses them (constant ones undershoot ~5×).
    /// `marker` is drawn over the picture (the gaze highlight), into the encoder's own buffer:
    /// the source frame is shared with other readers of the loopback device.
    pub fn encode(
        &mut self,
        frame: &RgbFrame,
        marker: Option<Marker>,
        timestamp_us: u64,
        sink: &mut impl FnMut(&[u8], bool),
    ) -> Result<()> {
        let index = loop {
            if let Some(index) = self.free_outputs.pop() {
                break index;
            }
            if !v4l2::poll(self.fd(), libc::POLLIN | libc::POLLOUT, 2000)? {
                bail!("encoder stalled");
            }
            self.service(sink)?;
        };
        let dst = self.outputs[index as usize].as_mut_slice();
        match self.input {
            Input::Rgba => rgb_to_rgba(frame, dst, self.stride, self.height),
            Input::Nv12 => rgb_to_nv12(frame, dst, self.stride, self.height),
        }
        if let Some(marker) = marker {
            let (width, height) = (frame.width, frame.height.min(self.height));
            match self.input {
                Input::Rgba => marker.draw_rgba(dst, self.stride, width, height),
                Input::Nv12 => marker.draw_nv12(dst, self.stride, self.height, width, height),
            }
        }
        v4l2::queue(self.fd(), TYPE_OUTPUT_MPLANE, index, self.sizeimage as u32, timestamp_us)?;
        // Hand this frame's output on now rather than with the next frame, which costs a whole frame
        // interval. Short sleeps instead of poll(): the m2m poll reports POLLERR once the encoder has
        // taken the input buffer and the output queue is empty.
        for _ in 0..OUTPUT_WAIT_MS {
            if self.service(sink)? > 0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        Ok(())
    }

    fn fd(&self) -> RawFd {
        self.file.as_raw_fd()
    }

    /// Reclaims consumed input buffers and delivers finished output, without blocking.
    /// Returns how many encoded frames went to `sink`.
    fn service(&mut self, sink: &mut impl FnMut(&[u8], bool)) -> Result<usize> {
        let fd = self.fd();
        let mut delivered = 0;
        while let Some(buf) = v4l2::dequeue(fd, TYPE_OUTPUT_MPLANE)? {
            self.free_outputs.push(buf.index);
        }
        while let Some(buf) = v4l2::dequeue(fd, TYPE_CAPTURE_MPLANE)? {
            let (start, end) = (buf.data_offset as usize, buf.bytesused as usize);
            if end > start {
                let data = &self.captures[buf.index as usize].as_slice()[start..end];
                sink(data, buf.flags & v4l2::BUF_FLAG_KEYFRAME != 0);
                delivered += 1;
            }
            if buf.flags & v4l2::BUF_FLAG_LAST == 0 {
                v4l2::queue(fd, TYPE_CAPTURE_MPLANE, buf.index, 0, 0)?;
            }
        }
        Ok(delivered)
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        // Both queues were started in open(), so STREAMOFF is safe here.
        let _ = v4l2::stream(self.fd(), TYPE_CAPTURE_MPLANE, false);
        let _ = v4l2::stream(self.fd(), TYPE_OUTPUT_MPLANE, false);
    }
}

/// RGB3 -> RGBA into the encoder's input buffer; rows past the source are black.
fn rgb_to_rgba(frame: &RgbFrame, dst: &mut [u8], stride: usize, height: usize) {
    for y in 0..height {
        let row = &mut dst[y * stride..y * stride + frame.width * 4];
        if y >= frame.height {
            row.fill(0);
            continue;
        }
        let src = &frame.data[y * frame.stride..y * frame.stride + frame.width * 3];
        let mut dst_chunks = row.chunks_exact_mut(16);
        let mut src_chunks = src.chunks_exact(12);
        for (d, s) in (&mut dst_chunks).zip(&mut src_chunks) {
            let px = |i: usize| [s[i], s[i + 1], s[i + 2], 255];
            d[0..4].copy_from_slice(&px(0));
            d[4..8].copy_from_slice(&px(3));
            d[8..12].copy_from_slice(&px(6));
            d[12..16].copy_from_slice(&px(9));
        }
        for (d, s) in dst_chunks.into_remainder().chunks_exact_mut(4).zip(src_chunks.remainder().chunks_exact(3)) {
            d.copy_from_slice(&[s[0], s[1], s[2], 255]);
        }
    }
}

/// RGB3 -> NV12 (BT.709 limited range, as signalled by `set_rec709`) into the encoder's input
/// buffer: `height` rows of Y, then `height / 2` rows of interleaved UV, both at `stride`.
/// Chroma comes from the rounded average of each 2×2 block. Rows past the source are black.
fn rgb_to_nv12(frame: &RgbFrame, dst: &mut [u8], stride: usize, height: usize) {
    let (luma, chroma) = dst.split_at_mut(stride * height);
    let width = frame.width & !1;
    for y in (0..height).step_by(2) {
        let uv = &mut chroma[y / 2 * stride..y / 2 * stride + width];
        if y + 1 >= frame.height {
            for row in [y, y + 1] {
                if row < height {
                    luma[row * stride..row * stride + width].fill(16);
                }
            }
            uv.fill(128);
            continue;
        }
        let (top, bottom) = luma[y * stride..(y + 2) * stride].split_at_mut(stride);
        let s0 = &frame.data[y * frame.stride..y * frame.stride + width * 3];
        let s1 = &frame.data[(y + 1) * frame.stride..(y + 1) * frame.stride + width * 3];
        nv12_rows(s0, s1, &mut top[..width], &mut bottom[..width], uv);
    }
}

/// Two source rows -> their Y rows and the shared UV row. All slices cover the same even width.
fn nv12_rows(s0: &[u8], s1: &[u8], y0: &mut [u8], y1: &mut [u8], uv: &mut [u8]) {
    #[cfg(target_arch = "aarch64")]
    let done = neon::nv12_rows(s0, s1, y0, y1, uv);
    #[cfg(not(target_arch = "aarch64"))]
    let done = 0;
    nv12_rows_scalar(&s0[done * 3..], &s1[done * 3..], &mut y0[done..], &mut y1[done..], &mut uv[done..]);
}

/// Reference for the NEON path; the arithmetic matches it bit for bit.
fn nv12_rows_scalar(s0: &[u8], s1: &[u8], y0: &mut [u8], y1: &mut [u8], uv: &mut [u8]) {
    let luma = |p: &[u8]| ((47 * u32::from(p[0]) + 157 * u32::from(p[1]) + 16 * u32::from(p[2]) + 128) >> 8) as u8 + 16;
    for x in 0..y0.len() / 2 {
        let (i, j) = (6 * x, 6 * x + 3);
        y0[2 * x] = luma(&s0[i..]);
        y0[2 * x + 1] = luma(&s0[j..]);
        y1[2 * x] = luma(&s1[i..]);
        y1[2 * x + 1] = luma(&s1[j..]);
        let avg = |c: usize| {
            ((u32::from(s0[i + c]) + u32::from(s0[j + c]) + u32::from(s1[i + c]) + u32::from(s1[j + c]) + 2) >> 2) as i32
        };
        let (r, g, b) = (avg(0), avg(1), avg(2));
        uv[2 * x] = (((112 * b - 26 * r - 86 * g + 128) >> 8) + 128) as u8;
        uv[2 * x + 1] = (((112 * r - 102 * g - 10 * b + 128) >> 8) + 128) as u8;
    }
}

#[cfg(target_arch = "aarch64")]
mod neon {
    use std::arch::aarch64::*;

    /// Converts the largest multiple of 16 pixels; returns how many pixels it did.
    pub fn nv12_rows(s0: &[u8], s1: &[u8], y0: &mut [u8], y1: &mut [u8], uv: &mut [u8]) -> usize {
        let n = y0.len() / 16 * 16;
        assert!(s0.len() >= n * 3 && s1.len() >= n * 3 && y1.len() >= n && uv.len() >= n);
        // SAFETY: NEON is part of the aarch64 baseline; the slice lengths are checked above.
        unsafe { blocks(s0, s1, y0, y1, uv, n) };
        n
    }

    /// # Safety
    /// `s0`/`s1` hold at least `n * 3` bytes, `y0`/`y1`/`uv` at least `n`; `n` is a multiple of 16.
    #[target_feature(enable = "neon")]
    unsafe fn blocks(s0: &[u8], s1: &[u8], y0: &mut [u8], y1: &mut [u8], uv: &mut [u8], n: usize) {
        let offset = vdupq_n_s16(128);
        for x in (0..n).step_by(16) {
            // SAFETY: within the bounds the caller guarantees.
            let (p0, p1) = unsafe { (vld3q_u8(s0.as_ptr().add(x * 3)), vld3q_u8(s1.as_ptr().add(x * 3))) };
            let (l0, l1) = (luma(p0), luma(p1));
            let (r, g, b) = (average(p0.0, p1.0), average(p0.1, p1.1), average(p0.2, p1.2));
            // |terms| ≤ 112 · 255 = 28560: fits i16. vrshrq = (x + 128) >> 8, arithmetic.
            let u = vmlsq_n_s16(vmlsq_n_s16(vmulq_n_s16(b, 112), r, 26), g, 86);
            let v = vmlsq_n_s16(vmlsq_n_s16(vmulq_n_s16(r, 112), g, 102), b, 10);
            let u = vqmovun_s16(vaddq_s16(vrshrq_n_s16::<8>(u), offset));
            let v = vqmovun_s16(vaddq_s16(vrshrq_n_s16::<8>(v), offset));
            // SAFETY: within the bounds the caller guarantees.
            unsafe {
                vst1q_u8(y0.as_mut_ptr().add(x), l0);
                vst1q_u8(y1.as_mut_ptr().add(x), l1);
                vst2_u8(uv.as_mut_ptr().add(x), uint8x8x2_t(u, v));
            }
        }
    }

    /// Y = ((47 R + 157 G + 16 B + 128) >> 8) + 16 for 16 pixels; the sum fits u16 (≤ 56228).
    #[target_feature(enable = "neon")]
    fn luma(p: uint8x16x3_t) -> uint8x16_t {
        let lo = luma8(vget_low_u8(p.0), vget_low_u8(p.1), vget_low_u8(p.2));
        let hi = luma8(vget_high_u8(p.0), vget_high_u8(p.1), vget_high_u8(p.2));
        vaddq_u8(vcombine_u8(lo, hi), vdupq_n_u8(16))
    }

    #[target_feature(enable = "neon")]
    fn luma8(r: uint8x8_t, g: uint8x8_t, b: uint8x8_t) -> uint8x8_t {
        vrshrn_n_u16::<8>(vmlal_u8(vmlal_u8(vmull_u8(r, vdup_n_u8(47)), g, vdup_n_u8(157)), b, vdup_n_u8(16)))
    }

    /// Rounded averages of 2×2 blocks (16 pixels of two rows -> 8): (sum + 2) >> 2.
    #[target_feature(enable = "neon")]
    fn average(top: uint8x16_t, bottom: uint8x16_t) -> int16x8_t {
        vreinterpretq_s16_u16(vrshrq_n_u16::<2>(vaddq_u16(vpaddlq_u8(top), vpaddlq_u8(bottom))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn convert(rgb: [u8; 3]) -> (u8, u8, u8) {
        let data: Vec<u8> = rgb.repeat(4);
        let frame = RgbFrame { data: &data, width: 2, height: 2, stride: 6 };
        let mut dst = [0u8; 6];
        rgb_to_nv12(&frame, &mut dst, 2, 2);
        assert!(dst[..4].iter().all(|&y| y == dst[0]));
        (dst[0], dst[4], dst[5])
    }

    #[test]
    fn nv12_matches_bt709_limited() {
        assert_eq!(convert([0, 0, 0]), (16, 128, 128));
        assert_eq!(convert([255, 255, 255]), (235, 128, 128));
        // BT.709 limited: red (63, 102, 240), green (173, 42, 26), blue (32, 240, 118), ±1.
        for (rgb, want) in [([255, 0, 0], (63, 102, 240)), ([0, 255, 0], (173, 42, 26)), ([0, 0, 255], (32, 240, 118))] {
            let got = convert(rgb);
            for (g, w) in [(got.0, want.0), (got.1, want.1), (got.2, want.2)] {
                assert!(g.abs_diff(w) <= 1, "{rgb:?}: got {got:?}, want {want:?}");
            }
        }
    }

    type RowsFn = fn(&[u8], &[u8], &mut [u8], &mut [u8], &mut [u8]);

    /// Meaningful on aarch64 (cross-build the tests and run them on the Frame); elsewhere both are scalar.
    #[test]
    fn nv12_neon_matches_scalar() {
        let width = 1920 + 6; // NEON blocks plus a scalar tail
        let mut seed = 0x2545_f491_u32;
        let mut rand = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as u8
        };
        let (s0, s1): (Vec<u8>, Vec<u8>) = ((0..width * 3).map(|_| rand()).collect(), (0..width * 3).map(|_| rand()).collect());
        let run = |f: RowsFn| {
            let (mut y0, mut y1, mut uv) = (vec![0; width], vec![0; width], vec![0; width]);
            f(&s0, &s1, &mut y0, &mut y1, &mut uv);
            (y0, y1, uv)
        };
        assert!(run(nv12_rows) == run(nv12_rows_scalar));
    }

    #[test]
    fn nv12_pads_rows_past_the_source() {
        let data = [255u8; 12];
        let frame = RgbFrame { data: &data, width: 2, height: 2, stride: 6 };
        let mut dst = [0u8; 12];
        rgb_to_nv12(&frame, &mut dst, 2, 4);
        assert_eq!(&dst[4..8], &[16; 4]);
        assert_eq!(&dst[10..12], &[128; 2]);
    }
}
