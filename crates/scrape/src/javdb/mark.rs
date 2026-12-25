//! LC-45: the JavDB watermark test on the lower-left corner strip.
//!
//! The mark is a half-transparent `javdb.com` in the lower-left corner. The
//! template is the mark alone (fitted letters, no cover pixels), stored as a
//! 167 x 37 mask with 4 levels, 2 bits per pixel. On 37 measured corners the
//! correlation was 0.210 to 0.354 for 5 marked strips and at most 0.055 for 32
//! clean strips; the limit is 0.12 and a strip that cannot be read counts as
//! marked, because a wrong "marked" only costs the picture.

use std::sync::OnceLock;

/// The width of every measured cover. The site draws the mark at a fixed size,
/// width the strip proves nothing.
const COVER_WIDTH: usize = 800;
pub const STRIP_X: usize = 11;
pub const STRIP_WIDTH: usize = 167;
/// Rows 7..=43 above the lower edge; `STRIP_HEIGHT` rows starting at
/// `STRIP_TOP_ABOVE` above the lower edge.
pub const STRIP_TOP_ABOVE: usize = 43;
pub const STRIP_HEIGHT: usize = 37;
pub const MARK_THRESHOLD: f64 = 0.12;

const MASK_LEVELS: [u8; 4] = [0, 85, 170, 255];

/// Packed 2-bit levels of the 167 x 37 mark mask, one 84-hex-char row each.
const MARK_MASK: [&str; STRIP_HEIGHT] = [
    "000000000000000000000000000000000000000000000000000000000000000000000000000000000000",
    "000000000000000000000000000000000000000000000000000000000000000000000000000000000000",
    "000000000000000000000000000000e007c00f0000000000000000000000000000000000000000000000",
    "007f00000000000000000000000000e007c00f0000000000000000000000000000000000000000000000",
    "007f00000000000000000000000000e007c00f0000000000000000000000000000000000000000000000",
    "007f00000000000000000000000000e007c00f0000000000000000000000000000000000000000000000",
    "000000000000000000000000000000e007c00f0000000000000000000000000000000000000000000000",
    "000000000000000000000000000000e007c00f0000000000000000000000000000000000000000000000",
    "54150050aa1a0050010000150040aae107c00fa41a000000000040aa050040aa06004005a40a00a90600",
    "fd3f00f8ffff01d00b00003f00f4ffff07c04fffbf0000000000f4ff7f00e4ff2f00c04fff7fd0ff2f00",
    "fd3f00f8afff07c00f00802f00feffff07c0efffff0200000000feebbf00fdefff01c0effffff9ffbf00",
    "543f006800e00f801f00c00f40bf01f907c0ff06f907000000807f00b900bf00f803c0ff06f9bf01fe00",
    "003e000000801f403f00d00bc02f00e007c02f00e00b000000d01f0090802f00e007c06f00f01f00f801",
    "003e000000801f007f00e007d00f00e007c00f00c00f000000e0070000c00f00d00fc00f00e00700f802",
    "003e000000901f00bd00f003e00700e007c00f00801f000000f0030000d00b00c01fc00f00e00700f402",
    "003e0000f9ff1f00fc00f402f00300e007c00f00801f000000f4030000d00b00801fc00f00e00700f402",
    "003e00e0ffff1f00f801f800f00300e007c00f00801f000000f4020000e00700801fc00f00e00700f402",
    "003e00fdaf951f00f402bd00f00300e007c00f00801f000000f4020000e00700802fc00f00e00700f402",
    "003e00fe01401f00f0077e00f00300e007c00f00801f000000f4020000e00700801fc00f00e00700f402",
    "003e003f00401f00d00b3f00f00300e007c00f00801f000000f4030000d00b00801fc00f00e00700f402",
    "003e402f00401f00c04f1f00e00700e007c00f00c00f000000f0030000d00b00c01fc00f00e00700f402",
    "003e402f00401f00809f0f00e00b00e007c00f00d00b005500e0070000c00f00d00fc00f00e00700f402",
    "003e403f00d01f0040ef0b00d01f00f407c00f00f00700fe00d00f0090802f00e007c00f00e00700f402",
    "003e00bf01f91f0000ff0700807f40fe07c06f01fd0200fe00807f00b900bf00f903c00f00e00700f402",
    "003e00fdffbf1f0000fd030000ffffff07c0ffffff0000fe0000ffebbf00fdefff01c00f00e00700f402",
    "003e00f4ff4b1f0000fc010000fdffe207c0efff2f0000fe0000f8ff6f00e4ff2f00c00f00e00700f402",
    "003e00406a0105000054000000906a40014005a906000055000040aa050040aa06004005004001005000",
    "003f00000000000000000000000000000000000000000000000000000000000000000000000000000000",
    "003f00000000000000000000000000000000000000000000000000000000000000000000000000000000",
    "802f00000000000000000000000000000000000000000000000000000000000000000000000000000000",
    "fa1f00000000000000000000000000000000000000000000000000000000000000000000000000000000",
    "ff0700000000000000000000000000000000000000000000000000000000000000000000000000000000",
    "bf0100000000000000000000000000000000000000000000000000000000000000000000000000000000",
    "000000000000000000000000000000000000000000000000000000000000000000000000000000000000",
    "000000000000000000000000000000000000000000000000000000000000000000000000000000000000",
    "000000000000000000000000000000000000000000000000000000000000000000000000000000000000",
    "000000000000000000000000000000000000000000000000000000000000000000000000000000000000",
];

fn build_template() -> Vec<u8> {
    let mut strip = vec![0_u8; STRIP_WIDTH * STRIP_HEIGHT];
    for (row, encoded) in MARK_MASK.iter().enumerate() {
        for byte_index in 0..STRIP_WIDTH.div_ceil(4) {
            let packed = encoded
                .get(byte_index * 2..byte_index * 2 + 2)
                .and_then(|pair| u8::from_str_radix(pair, 16).ok())
                .unwrap_or(0);
            for pixel in 0..4 {
                let x = byte_index * 4 + pixel;
                if x >= STRIP_WIDTH {
                    continue;
                }
                let level = (packed >> (pixel * 2)) & 3;
                strip[row * STRIP_WIDTH + x] = MASK_LEVELS[usize::from(level)];
            }
        }
    }
    strip
}

/// The stored mark template as luma (`STRIP_WIDTH * STRIP_HEIGHT`, four
/// levels 0, 85, 170, 255).
pub fn template_strip() -> &'static [u8] {
    static TEMPLATE: OnceLock<Vec<u8>> = OnceLock::new();
    TEMPLATE.get_or_init(build_template)
}

fn template_high_pass() -> &'static [f32] {
    static HIGH: OnceLock<Vec<f32>> = OnceLock::new();
    HIGH.get_or_init(|| {
        let luma: Vec<f32> = template_strip()
            .iter()
            .map(|value| f32::from(*value))
            .collect();
        high_pass(&luma, STRIP_WIDTH, STRIP_HEIGHT)
    })
}

fn high_pass(values: &[f32], width: usize, height: usize) -> Vec<f32> {
    let mut out = vec![0.0_f32; values.len()];
    const RADIUS: usize = 2;
    for y in 0..height {
        let y0 = y.saturating_sub(RADIUS);
        let y1 = (y + RADIUS).min(height - 1);
        for x in 0..width {
            let x0 = x.saturating_sub(RADIUS);
            let x1 = (x + RADIUS).min(width - 1);
            let mut sum = 0.0_f32;
            let mut count = 0_u32;
            for row in y0..=y1 {
                for column in x0..=x1 {
                    sum += values[row * width + column];
                    count += 1;
                }
            }
            out[y * width + x] = values[y * width + x] - sum / count as f32;
        }
    }
    out
}

fn ncc(left: &[f32], right: &[f32]) -> f64 {
    if left.len() != right.len() || left.is_empty() {
        return 0.0;
    }
    let n = left.len() as f32;
    let left_mean = left.iter().sum::<f32>() / n;
    let right_mean = right.iter().sum::<f32>() / n;
    let mut numerator = 0.0_f64;
    let mut left_energy = 0.0_f64;
    let mut right_energy = 0.0_f64;
    for (a, b) in left.iter().zip(right) {
        let da = f64::from(*a) - f64::from(left_mean);
        let db = f64::from(*b) - f64::from(right_mean);
        numerator += da * db;
        left_energy += da * da;
        right_energy += db * db;
    }
    if left_energy <= f64::EPSILON || right_energy <= f64::EPSILON {
        // A flat readable strip carries no mark signal; it is clean.
        return 0.0;
    }
    numerator / (left_energy.sqrt() * right_energy.sqrt())
}

/// Normalised correlation of one lower-left corner strip with the template.
/// `None` means the strip cannot be read (wrong geometry) and counts as marked.
pub fn correlation(strip: &[u8], width: usize, height: usize) -> Option<f64> {
    if width != STRIP_WIDTH || height != STRIP_HEIGHT || strip.len() != width * height {
        return None;
    }
    let luma: Vec<f32> = strip.iter().map(|value| f32::from(*value)).collect();
    let strip_high = high_pass(&luma, width, height);
    Some(ncc(&strip_high, template_high_pass()))
}

/// True when the strip is marked or cannot be read.
pub fn strip_is_marked(strip: &[u8], width: usize, height: usize) -> bool {
    correlation(strip, width, height).is_none_or(|value| value >= MARK_THRESHOLD)
}

// reuse-ignore: decodes through image_decode::decode_jpeg with the limits of the mark test (LC-45)
fn extract_strip(bytes: &[u8]) -> Option<Vec<u8>> {
    let image = crate::image_decode::decode_jpeg(
        bytes,
        mypikpak_domain::limits::SCRAPE_MARK_MAX_SIDE,
        mypikpak_domain::limits::SCRAPE_MARK_MAX_ALLOC_BYTES,
    )?;
    let (width, height) = (image.width() as usize, image.height() as usize);
    if width != COVER_WIDTH || height < STRIP_TOP_ABOVE {
        return None;
    }
    let luma = image.to_luma8();
    let top = height - STRIP_TOP_ABOVE;
    let mut strip = Vec::with_capacity(STRIP_WIDTH * STRIP_HEIGHT);
    for y in top..top + STRIP_HEIGHT {
        for x in STRIP_X..STRIP_X + STRIP_WIDTH {
            strip.push(luma.get_pixel(x as u32, y as u32).0[0]);
        }
    }
    Some(strip)
}

/// True when the JPEG is marked or its corner strip cannot be read.
pub fn jpeg_is_marked(bytes: &[u8]) -> bool {
    match extract_strip(bytes) {
        Some(strip) => strip_is_marked(&strip, STRIP_WIDTH, STRIP_HEIGHT),
        None => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lc45_unreadable_strip_counts_as_marked() {
        assert!(strip_is_marked(&[0; 10], 5, 2));
        assert!(jpeg_is_marked(b"not a jpeg"));
    }

    fn jpeg_bytes(width: u32, height: u32, pixels: &[u8]) -> Vec<u8> {
        let mut bytes = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 75)
            .encode(pixels, width, height, image::ExtendedColorType::L8)
            .unwrap();
        bytes
    }

    /// Fails when a level, a row or the place of a letter in the stored mask
    /// changes; the picture tests below are drawn from the mask itself.
    #[test]
    fn lc45_the_stored_mask_is_the_measured_one() {
        let checksum = template_strip()
            .iter()
            .fold(0xcbf2_9ce4_8422_2325_u64, |hash, level| {
                (hash ^ u64::from(*level)).wrapping_mul(0x0100_0000_01b3)
            });
        assert_eq!(template_strip().len(), STRIP_WIDTH * STRIP_HEIGHT);
        assert_eq!(
            checksum, 0xc10f_1ded_0a6e_1cd1,
            "FNV-1a of the decoded mask"
        );
    }

    #[test]
    fn lc45_a_cover_of_another_width_counts_as_marked() {
        for (width, marked) in [
            (200, true),
            (600, true),
            (799, true),
            (800, false),
            (801, true),
            (1200, true),
        ] {
            let clean = vec![120; width as usize * 538];
            assert_eq!(
                jpeg_is_marked(&jpeg_bytes(width, 538, &clean)),
                marked,
                "the mark was measured on covers 800 px wide, not on {width}"
            );
        }
    }

    type SampleGround = fn(usize, usize) -> u8;

    fn ground_light(_: usize, _: usize) -> u8 {
        220
    }

    fn ground_dark(_: usize, _: usize) -> u8 {
        25
    }

    fn ground_striped(x: usize, y: usize) -> u8 {
        if (x / 7 + y / 5).is_multiple_of(2) {
            200
        } else {
            90
        }
    }

    fn ground_text(x: usize, y: usize) -> u8 {
        let line = y / 9;
        let column = x / 4;
        let mut state =
            (line as u32).wrapping_mul(0x9e37_79b9) ^ (column as u32).wrapping_mul(0x85eb_ca6b);
        state ^= state >> 15;
        state = state.wrapping_mul(0x2c1b_3c6d);
        let inside_column = x % 4 < 2;
        let inside_height = y % 9 < 6;
        if inside_column && inside_height && (state >> 24) % 10 < 7 {
            60
        } else {
            190
        }
    }

    fn build_ground(ground: SampleGround) -> Vec<u8> {
        let mut pixels = vec![0_u8; COVER_WIDTH * 50];
        for y in 0..50 {
            for x in 0..COVER_WIDTH {
                pixels[y * COVER_WIDTH + x] = ground(x, y);
            }
        }
        pixels
    }

    fn blend_mark_alpha(pixels: &mut [u8], alpha: f32) {
        let template = template_strip();
        for y in 0..STRIP_HEIGHT {
            for x in 0..STRIP_WIDTH {
                let mark = f32::from(template[y * STRIP_WIDTH + x]) / 255.0;
                let index = (7 + y) * COVER_WIDTH + 11 + x;
                let base = f32::from(pixels[index]);
                pixels[index] =
                    (base * (1.0 - alpha * mark) + 255.0 * alpha * mark).clamp(0.0, 255.0) as u8;
            }
        }
    }

    #[test]
    fn lc45_mask_blend_alpha_survives_jpeg_roundtrip_on_busy_grounds() {
        let grounds: [(&str, SampleGround); 4] = [
            ("light", ground_light),
            ("dark", ground_dark),
            ("striped", ground_striped),
            ("text", ground_text),
        ];
        for (name, ground) in grounds {
            let clean = build_ground(ground);
            assert!(
                !jpeg_is_marked(&jpeg_bytes(800, 50, &clean)),
                "{name} without a mark must stay clean"
            );
            let mut marked = clean;
            blend_mark_alpha(&mut marked, 0.35);
            assert!(
                jpeg_is_marked(&jpeg_bytes(800, 50, &marked)),
                "{name} with the blended mark must be marked"
            );
        }
    }

    fn stroke_dot(cov: &mut [f32], x: f32, y: f32, radius: f32) {
        let x0 = (x - radius - 1.0).floor().max(0.0) as usize;
        let x1 = ((x + radius + 1.0).ceil() as usize).min(STRIP_WIDTH - 1);
        let y0 = (y - radius - 1.0).floor().max(0.0) as usize;
        let y1 = ((y + radius + 1.0).ceil() as usize).min(STRIP_HEIGHT - 1);
        for py in y0..=y1 {
            for px in x0..=x1 {
                let dx = px as f32 - x;
                let dy = py as f32 - y;
                if dx * dx + dy * dy <= radius * radius + 0.3 {
                    cov[py * STRIP_WIDTH + px] = 1.0;
                }
            }
        }
    }

    fn stroke_line(cov: &mut [f32], from: (f32, f32), to: (f32, f32), radius: f32) {
        let steps = (f32::max((to.0 - from.0).abs(), (to.1 - from.1).abs()) * 2.0) as usize + 2;
        for step in 0..=steps {
            let t = step as f32 / steps as f32;
            stroke_dot(
                cov,
                from.0 + (to.0 - from.0) * t,
                from.1 + (to.1 - from.1) * t,
                radius,
            );
        }
    }

    fn stroke_arc(
        cov: &mut [f32],
        center: (f32, f32),
        radii: (f32, f32),
        angles: (f32, f32),
        radius: f32,
    ) {
        let steps = ((angles.1 - angles.0).abs() * f32::max(radii.0, radii.1) * 2.0) as usize + 8;
        for step in 0..=steps {
            let angle = angles.0 + (angles.1 - angles.0) * step as f32 / steps as f32;
            stroke_dot(
                cov,
                center.0 + radii.0 * angle.cos(),
                center.1 + radii.1 * angle.sin(),
                radius,
            );
        }
    }

    fn draw_stroke_letters() -> Vec<f32> {
        let mut cov = vec![0.0_f32; STRIP_WIDTH * STRIP_HEIGHT];
        let pi = std::f32::consts::PI;
        stroke_dot(&mut cov, 5.0, 4.0, 2.0);
        stroke_line(&mut cov, (5.0, 8.0), (5.0, 28.0), 1.6);
        stroke_arc(&mut cov, (5.0, 28.0), (5.0, 4.0), (pi / 2.0, pi), 1.8);
        stroke_arc(
            &mut cov,
            (19.0, 17.0),
            (7.0, 9.0),
            (-pi * 0.9, pi * 0.5),
            1.6,
        );
        stroke_line(&mut cov, (25.0, 8.0), (25.0, 26.0), 1.6);
        stroke_line(&mut cov, (12.0, 23.0), (25.0, 23.0), 1.4);
        stroke_line(&mut cov, (13.0, 25.0), (25.0, 25.0), 1.4);
        stroke_line(&mut cov, (31.0, 8.0), (38.0, 26.0), 1.6);
        stroke_line(&mut cov, (45.0, 8.0), (38.0, 26.0), 1.6);
        stroke_arc(
            &mut cov,
            (57.0, 17.0),
            (7.0, 9.0),
            (-pi * 0.5, pi * 1.4),
            1.6,
        );
        stroke_line(&mut cov, (64.0, 2.0), (64.0, 26.0), 1.6);
        stroke_line(&mut cov, (72.0, 2.0), (72.0, 26.0), 1.6);
        stroke_arc(
            &mut cov,
            (78.0, 17.0),
            (7.0, 9.0),
            (-pi * 0.5, pi * 0.5),
            1.6,
        );
        stroke_dot(&mut cov, 93.0, 24.0, 2.0);
        stroke_arc(
            &mut cov,
            (108.0, 17.0),
            (7.0, 9.0),
            (pi * 0.25, pi * 1.75),
            1.6,
        );
        stroke_arc(&mut cov, (126.0, 17.0), (8.0, 9.0), (0.0, 2.0 * pi), 1.6);
        stroke_line(&mut cov, (140.0, 8.0), (140.0, 26.0), 1.6);
        stroke_arc(&mut cov, (146.0, 12.0), (6.0, 4.0), (pi, 2.0 * pi), 1.5);
        stroke_line(&mut cov, (152.0, 10.0), (152.0, 26.0), 1.6);
        stroke_arc(&mut cov, (158.0, 12.0), (6.0, 4.0), (pi, 2.0 * pi), 1.5);
        stroke_line(&mut cov, (163.0, 10.0), (163.0, 26.0), 1.6);
        cov
    }

    #[test]
    fn lc45_stroke_list_letters_detect_without_stored_mask() {
        let strokes = draw_stroke_letters();
        let grounds: [(&str, SampleGround); 2] = [("light", ground_light), ("dark", ground_dark)];
        for (name, ground) in grounds {
            let mut clean = build_ground(ground);
            assert!(
                !jpeg_is_marked(&jpeg_bytes(800, 50, &clean)),
                "{name} ground without letters must stay clean"
            );
            for y in 0..STRIP_HEIGHT {
                for x in 0..STRIP_WIDTH {
                    let coverage = strokes[y * STRIP_WIDTH + x];
                    if coverage > 0.0 {
                        let index = (7 + y) * COVER_WIDTH + 11 + x;
                        let base = f32::from(clean[index]);
                        clean[index] = (base * (1.0 - 0.45 * coverage) + 255.0 * 0.45 * coverage)
                            .clamp(0.0, 255.0) as u8;
                    }
                }
            }
            assert!(
                jpeg_is_marked(&jpeg_bytes(800, 50, &clean)),
                "{name} ground with stroke-list letters must be marked"
            );
        }
    }

    /// A binary PGM: `P5 <width> <height> 255`, then one byte for each pixel.
    fn read_pgm(path: &std::path::Path) -> (usize, usize, Vec<u8>) {
        let bytes = std::fs::read(path).unwrap();
        let mut fields = bytes.splitn(5, u8::is_ascii_whitespace);
        let mut field = || fields.next().unwrap().to_vec();
        assert_eq!(field(), b"P5");
        let (width, height, range) = (field(), field(), field());
        let number = |field: Vec<u8>| String::from_utf8(field).unwrap().parse().unwrap();
        assert_eq!(range, b"255");
        (number(width), number(height), field())
    }

    #[test]
    #[ignore = "manual: reads the local JavDB cover corner samples via MYPIKPAK_MARK_SAMPLES"]
    fn lc45_real_mark_samples_are_classified() {
        let dir = std::path::PathBuf::from(
            std::env::var("MYPIKPAK_MARK_SAMPLES")
                .expect("MYPIKPAK_MARK_SAMPLES must name a directory"),
        );
        let mut marked_total = 0;
        let mut marked_hit = 0;
        let mut clean_total = 0;
        let mut clean_hit = 0;
        let mut entries: Vec<_> = std::fs::read_dir(&dir)
            .expect("sample directory")
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "pgm"))
            .collect();
        entries.sort();
        for path in entries {
            let name = path.file_stem().unwrap().to_string_lossy().into_owned();
            let is_marked_name = name.contains("marked");
            let (width, height, luma) = read_pgm(&path);
            assert_eq!((width, height), (200, 50), "{name}: sample geometry");
            let mut strip = Vec::with_capacity(STRIP_WIDTH * STRIP_HEIGHT);
            for y in 7..7 + STRIP_HEIGHT {
                for x in 11..11 + STRIP_WIDTH {
                    strip.push(luma[y * width + x]);
                }
            }
            let value = correlation(&strip, STRIP_WIDTH, STRIP_HEIGHT).unwrap();
            let marked = strip_is_marked(&strip, STRIP_WIDTH, STRIP_HEIGHT);
            println!("{name}: {value:.4}");
            if is_marked_name {
                marked_total += 1;
                if marked {
                    marked_hit += 1;
                }
            } else {
                clean_total += 1;
                if !marked {
                    clean_hit += 1;
                }
            }
        }
        println!("marked {marked_hit} of {marked_total}, clean {clean_hit} of {clean_total}");
        assert_eq!((marked_hit, marked_total), (5, 5), "marked samples");
        assert_eq!((clean_hit, clean_total), (32, 32), "clean samples");
    }
}
