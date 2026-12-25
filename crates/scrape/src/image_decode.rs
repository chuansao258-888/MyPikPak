use image::{ImageFormat, ImageReader};

/// Scrape JPEG decode with bounded dimensions and allocation.
pub(crate) fn decode_jpeg(
    bytes: &[u8],
    max_side: u32,
    max_alloc_bytes: u64,
) -> Option<image::DynamicImage> {
    let mut reader = ImageReader::with_format(std::io::Cursor::new(bytes), ImageFormat::Jpeg);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(max_side);
    limits.max_image_height = Some(max_side);
    limits.max_alloc = Some(max_alloc_bytes);
    reader.limits(limits);
    reader.decode().ok()
}
