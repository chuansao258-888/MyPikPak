//! Barcode decode/round-trip and raw screenshot pixel tests.

use crate::barcode;
use crate::events::ScreenshotFrame;

/// Pure reference encoder: renders cell luminances (255/0) for a value.
pub fn encode_lumas(value: u32) -> [u32; barcode::BITS] {
    std::array::from_fn(|bit| if (value >> bit) & 1 == 1 { 255 } else { 0 })
}

/// Builds a synthetic full bgr0 frame (squares over mid-gray, stride pad).
pub fn synthetic_frame(value: u32, square: usize) -> ScreenshotFrame {
    let width = (square * barcode::BITS) as i64;
    let height = square as i64;
    let stride = (width as usize) * 4 + 8;
    let mut pixels = vec![128u8; stride * height as usize];
    for (index, bit) in encode_lumas(value).iter().enumerate() {
        let fill = if *bit > 127 { 255u8 } else { 0u8 };
        for y in 0..height as usize {
            let row = y * stride + index * square * 4;
            for x in 0..square {
                let off = row + x * 4;
                pixels[off] = fill;
                pixels[off + 1] = fill;
                pixels[off + 2] = fill;
                pixels[off + 3] = 0;
            }
        }
    }
    ScreenshotFrame {
        format: "bgr0".into(),
        width,
        height,
        stride: stride as i64,
        pixels,
    }
}
// ---------------------------------------------------------------------------
// Listed tests (one function each)
// ---------------------------------------------------------------------------
#[test]
fn barcode_round_trip_all_bits() {
    for value in 0..(1u32 << barcode::BITS) {
        assert_eq!(
            barcode::decode_lumas(&encode_lumas(value)),
            Some(value),
            "value {value}"
        );
    }
}

#[test]
fn barcode_threshold_rejects_noise() {
    // Every cell inside the uncertainty band: unresolvable, must be None.
    for gray in [
        LUMA_TEST_LOW,
        barcode::LUMA_THRESHOLD,
        barcode::LUMA_THRESHOLD + barcode::UNCERTAINTY_MARGIN - 1,
    ] {
        assert_eq!(
            barcode::decode_lumas(&[gray; barcode::BITS]),
            None,
            "gray {gray}"
        );
    }
    // One decisive cell outside the band is enough to resolve.
    let mut luma = [120u32; barcode::BITS];
    luma[0] = 200;
    assert_eq!(barcode::decode_lumas(&luma), Some(1));
}

const LUMA_TEST_LOW: u32 = 80;

#[test]
fn screenshot_raw_bgr0_decoding() {
    // 224x64 bgr0 with 8 bytes of stride padding; only cell 3 is bright.
    let square = 64usize;
    let width = (square * barcode::BITS) as i64;
    let stride = (width as usize) * 4 + 8;
    let mut pixels = vec![0u8; stride * square];
    for y in 0..square {
        for x in (3 * square)..(4 * square) {
            let off = y * stride + x * 4;
            // Distinct channel values: only the mean matters, order fixed.
            pixels[off] = 10; // B
            pixels[off + 1] = 20; // G
            pixels[off + 2] = 234; // R
        }
    }
    let frame = ScreenshotFrame {
        format: "bgr0".into(),
        width,
        height: square as i64,
        stride: stride as i64,
        pixels,
    };
    // Center of cell 3 uses the padded stride: mean of (10, 20, 234) is 88,
    // below the decision threshold, so no bit is set anywhere.
    assert_eq!(barcode::cell_luma(&frame, 3, square), Some(88));
    // A cell outside the video area returns None (no out-of-bounds read).
    assert!(barcode::cell_luma(&frame, barcode::BITS, square).is_none());
    // Wrong reported format must refuse decoding.
    let rgb = ScreenshotFrame {
        format: "rgb0".into(),
        width: frame.width,
        height: frame.height,
        stride: frame.stride,
        pixels: Vec::new(),
    };
    assert!(barcode::cell_luma(&rgb, 0, square).is_none());
}

#[test]
fn barcode_from_synthetic_frame() {
    for value in [0u32, 1, 2, 8191, 8192, 16383, 0x2A9E] {
        let frame = synthetic_frame(value, barcode::SQUARE_1080);
        assert_eq!(
            barcode::decode_screenshot(&frame, barcode::SQUARE_1080),
            Some(value),
            "synthetic {value}"
        );
    }
    // 4K scale uses 128 px squares.
    let frame = synthetic_frame(1234, barcode::SQUARE_4K);
    assert_eq!(
        barcode::decode_screenshot(&frame, barcode::SQUARE_4K),
        Some(1234)
    );
    assert_eq!(barcode::square_size(1920), barcode::SQUARE_1080);
    assert_eq!(barcode::square_size(3840), barcode::SQUARE_4K);
}
