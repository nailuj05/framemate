//! Downscaling for the mirror's lower quality levels: 1920×1080 becomes 1280×720 before it is
//! encoded, which is what makes a low bitrate look clean.

/// The size of a picture at two thirds, if it comes out whole (then it is even too, as the
/// encoder needs).
pub fn two_thirds_size(width: u32, height: u32) -> Option<(u32, u32)> {
    (width > 0 && height > 0 && width.is_multiple_of(3) && height.is_multiple_of(3)).then_some((width / 3 * 2, height / 3 * 2))
}

/// Packed 24-bit RGB at two thirds of the size, into `dst` (tightly packed rows). Each output
/// pixel is the average of the 1.5×1.5 source pixels it covers, so every 3×3 block becomes 2×2:
/// an exact box filter, with no shimmer on fine detail such as text.
pub fn two_thirds(src: &[u8], stride: usize, width: usize, height: usize, dst: &mut [u8]) {
    let row = width * 3;
    let out_row = width / 3 * 2 * 3;
    for (block, out) in dst.chunks_exact_mut(out_row * 2).take(height / 3).enumerate() {
        let rows = &src[block * 3 * stride..];
        let (a, b, c) = (&rows[..row], &rows[stride..stride + row], &rows[2 * stride..2 * stride + row]);
        let (top, bottom) = out.split_at_mut(out_row);
        // Three source pixels (nine bytes) of each row become two (six bytes) of each output row.
        let source = a.as_chunks::<9>().0.iter().zip(b.as_chunks::<9>().0).zip(c.as_chunks::<9>().0);
        let target = top.as_chunks_mut::<6>().0.iter_mut().zip(bottom.as_chunks_mut::<6>().0);
        for (((a, b), c), (top, bottom)) in source.zip(target) {
            for ch in 0..3 {
                let px = |row: &[u8; 9], x: usize| u32::from(row[3 * x + ch]);
                // A pixel fully covered counts four times, one covered by half twice, the
                // middle one (a quarter) once: nine in all.
                let average = |sum: u32| ((sum + 4) / 9) as u8;
                top[ch] = average(4 * px(a, 0) + 2 * px(a, 1) + 2 * px(b, 0) + px(b, 1));
                top[3 + ch] = average(2 * px(a, 1) + 4 * px(a, 2) + px(b, 1) + 2 * px(b, 2));
                bottom[ch] = average(2 * px(b, 0) + px(b, 1) + 4 * px(c, 0) + 2 * px(c, 1));
                bottom[3 + ch] = average(px(b, 1) + 2 * px(b, 2) + 2 * px(c, 1) + 4 * px(c, 2));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes() {
        assert_eq!(two_thirds_size(1920, 1080), Some((1280, 720)));
        assert_eq!(two_thirds_size(1920, 1088), None);
        assert_eq!(two_thirds_size(0, 0), None);
    }

    /// One 3×3 block with padded rows, scaled to 2×2.
    fn block(pixels: [[u8; 3]; 3]) -> [[u8; 2]; 2] {
        let stride = 12; // 9 bytes of pixels, 3 of padding that must be ignored
        let mut src = vec![0xEE; stride * 3];
        for (y, row) in pixels.iter().enumerate() {
            for (x, &value) in row.iter().enumerate() {
                src[y * stride + 3 * x..y * stride + 3 * x + 3].fill(value);
            }
        }
        let mut dst = [0u8; 12];
        two_thirds(&src, stride, 3, 3, &mut dst);
        for px in dst.as_chunks::<3>().0 {
            assert!(px[0] == px[1] && px[1] == px[2], "channels are scaled alike");
        }
        [[dst[0], dst[3]], [dst[6], dst[9]]]
    }

    #[test]
    fn keeps_flat_colours() {
        for value in [0, 1, 127, 254, 255] {
            assert_eq!(block([[value; 3]; 3]), [[value; 2]; 2]);
        }
    }

    #[test]
    fn weights_pixels_by_the_area_they_cover() {
        // A corner belongs to one output pixel, with 4 of its 9 parts.
        assert_eq!(block([[255, 0, 0], [0, 0, 0], [0, 0, 0]]), [[113, 0], [0, 0]]);
        // An edge pixel is shared by two (2 parts each), the middle one by all four (1 part).
        assert_eq!(block([[0, 255, 0], [0, 0, 0], [0, 0, 0]]), [[57, 57], [0, 0]]);
        assert_eq!(block([[0, 0, 0], [0, 255, 0], [0, 0, 0]]), [[28, 28], [28, 28]]);
        assert_eq!(block([[0, 0, 0], [0, 0, 0], [0, 0, 255]]), [[0, 0], [0, 113]]);
    }

    #[test]
    fn scales_every_block_of_a_picture() {
        // 6×6, each 3×3 block flat in its own shade.
        let (width, height, stride) = (6, 6, 20);
        let shade = |x: usize, y: usize| (40 + 50 * (x / 3) + 100 * (y / 3)) as u8;
        let mut src = vec![0; stride * height];
        for y in 0..height {
            for x in 0..width {
                src[y * stride + 3 * x..y * stride + 3 * x + 3].fill(shade(x, y));
            }
        }
        let mut dst = vec![0; 4 * 4 * 3];
        two_thirds(&src, stride, width, height, &mut dst);
        for y in 0..4 {
            for x in 0..4 {
                assert_eq!(dst[(y * 4 + x) * 3], shade(x / 2 * 3, y / 2 * 3), "pixel {x},{y}");
            }
        }
    }
}
