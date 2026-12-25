//! APH-R5: the address and image gate for actor photos.

use image::{ImageEncoder, imageops::FilterType};
use mypikpak_core::library::ports::Site;
use mypikpak_domain::{
    error::DomainError,
    limits::{
        ACTOR_PHOTO_MAX_BYTES, ACTOR_PHOTO_MAX_SIDE, ACTOR_PHOTO_MIN_SIDE, ACTOR_PHOTO_RESIZE_SIDE,
    },
};

fn valid_avatar_id(id: &str) -> bool {
    (3..=8).contains(&id.len()) && id.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

// reuse-ignore: address allow-list of actor photos (APH-R5); is_dmm_cdn only picks a throttle lane
/// APH-R5: accept exactly the JavDB avatar form and the DMM actjpgs form;
/// every other address is refused without a request.
pub fn photo_request(url: &str) -> Option<Site> {
    let parsed = reqwest::Url::parse(url).ok()?;
    if parsed.scheme() != "https"
        || parsed.port().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
    {
        return None;
    }
    match parsed.host_str()? {
        "c0.jdbstatic.com" => {
            let mut segments = parsed.path().split('/');
            if segments.next() != Some("") || segments.next() != Some("avatars") {
                return None;
            }
            let (Some(folder), Some(file)) = (segments.next(), segments.next()) else {
                return None;
            };
            if segments.next().is_some() {
                return None;
            }
            let id = file.strip_suffix(".jpg")?;
            if !valid_avatar_id(id) {
                return None;
            }
            let expected = id.get(..2)?.to_ascii_lowercase();
            if folder != expected.as_str() {
                return None;
            }
            Some(Site::JavDb)
        }
        "awsimgsrc.dmm.co.jp" => {
            let mut segments = parsed.path().split('/');
            if segments.next() != Some("")
                || segments.next() != Some("pics_dig")
                || segments.next() != Some("mono")
                || segments.next() != Some("actjpgs")
            {
                return None;
            }
            let (Some(file), None) = (segments.next(), segments.next()) else {
                return None;
            };
            let name = file.strip_suffix(".jpg")?;
            if !(1..=120).contains(&name.len())
                || !name
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
            {
                return None;
            }
            Some(Site::Dmm)
        }
        _ => None,
    }
}

/// APH-R5: decode with bounded memory, enforce 60..=1000 px per side, keep
/// pictures up to 48 KB as-is, re-encode larger ones at <= 300 px and
/// quality 85, and refuse anything still over 48 KB.
pub fn validate_image(bytes: &[u8]) -> Result<Vec<u8>, DomainError> {
    let image = crate::image_decode::decode_jpeg(
        bytes,
        ACTOR_PHOTO_MAX_SIDE,
        mypikpak_domain::limits::ACTOR_PHOTO_DECODE_MAX_ALLOC_BYTES,
    )
    .ok_or(DomainError::SourceUnreadable)?;
    let (width, height) = (image.width(), image.height());
    if !(ACTOR_PHOTO_MIN_SIDE..=ACTOR_PHOTO_MAX_SIDE).contains(&width)
        || !(ACTOR_PHOTO_MIN_SIDE..=ACTOR_PHOTO_MAX_SIDE).contains(&height)
    {
        return Err(DomainError::SourceUnreadable);
    }
    if bytes.len() <= ACTOR_PHOTO_MAX_BYTES {
        return Ok(bytes.to_vec());
    }
    let resized = if width.max(height) > ACTOR_PHOTO_RESIZE_SIDE {
        image.resize(
            ACTOR_PHOTO_RESIZE_SIDE,
            ACTOR_PHOTO_RESIZE_SIDE,
            FilterType::Lanczos3,
        )
    } else {
        image
    };
    let mut encoded = Vec::new();
    let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut encoded, 85);
    encoder
        .write_image(
            resized.to_rgb8().as_raw(),
            resized.width(),
            resized.height(),
            image::ExtendedColorType::Rgb8,
        )
        .map_err(|_| DomainError::SourceUnreadable)?;
    if encoded.is_empty() || encoded.len() > ACTOR_PHOTO_MAX_BYTES {
        return Err(DomainError::SourceUnreadable);
    }
    Ok(encoded)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::ImageEncoder;

    fn jpeg(width: u32, height: u32, seed: u8) -> Vec<u8> {
        let mut pixels = vec![0_u8; (width * height * 3) as usize];
        for (index, byte) in pixels.iter_mut().enumerate() {
            *byte = ((index as u32 * 31 + u32::from(seed) * 17) % 251) as u8;
        }
        let mut bytes = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 95)
            .write_image(&pixels, width, height, image::ExtendedColorType::Rgb8)
            .unwrap();
        bytes
    }

    fn smooth_jpeg(width: u32, height: u32) -> Vec<u8> {
        let mut pixels = vec![0_u8; (width * height * 3) as usize];
        for y in 0..height {
            for x in 0..width {
                let value =
                    ((x * 255 / width.max(1)) as u8).saturating_add((y * 64 / height.max(1)) as u8);
                let index = ((y * width + x) * 3) as usize;
                pixels[index] = value;
                pixels[index + 1] = value / 2;
                pixels[index + 2] = 255 - value;
            }
        }
        let mut bytes = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 90)
            .write_image(&pixels, width, height, image::ExtendedColorType::Rgb8)
            .unwrap();
        bytes
    }

    #[test]
    fn aph_r5_photo_request_accepts_only_the_two_forms() {
        assert_eq!(
            photo_request("https://c0.jdbstatic.com/avatars/a5/A5yq.jpg"),
            Some(Site::JavDb)
        );
        assert_eq!(
            photo_request("https://awsimgsrc.dmm.co.jp/pics_dig/mono/actjpgs/aoi_tukasa.jpg"),
            Some(Site::Dmm)
        );
        let refused = [
            "https://evil.example/avatars/a5/A5yq.jpg",
            "http://c0.jdbstatic.com/avatars/a5/A5yq.jpg",
            "https://c0.jdbstatic.com/covers/zy/ZY5eq.jpg",
            "https://c0.jdbstatic.com/avatars/a5/A5yq.jpg?x=1",
            "https://c0.jdbstatic.com/avatars/A5/A5yq.jpg",
            "https://c0.jdbstatic.com/avatars/a5/A5.jpg",
            "https://c0.jdbstatic.com/avatars/a5/A5yq12345.jpg",
            "https://c0.jdbstatic.com/avatars/a5/A5-q.jpg",
            "https://awsimgsrc.dmm.co.jp/pics_dig/mono/actjpgs/../x.jpg",
            "https://awsimgsrc.dmm.co.jp/pics_dig/mono/actjpgs/a.jpg?x=1",
        ];
        for url in refused {
            assert_eq!(photo_request(url), None, "{url}");
        }
    }

    fn large_jpeg(width: u32, height: u32) -> Vec<u8> {
        let mut pixels = vec![0_u8; (width * height * 3) as usize];
        for y in 0..height {
            for x in 0..width {
                let value =
                    ((x * 255 / width.max(1) + y * 64 / height.max(1) + (x * y) % 17) % 256) as u8;
                let index = ((y * width + x) * 3) as usize;
                pixels[index] = value;
                pixels[index + 1] = value;
                pixels[index + 2] = value;
            }
        }
        let mut bytes = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 95)
            .write_image(&pixels, width, height, image::ExtendedColorType::Rgb8)
            .unwrap();
        bytes
    }

    #[test]
    fn aph_r5_validate_image_bounds_and_reencode() {
        let small = jpeg(125, 125, 1);
        assert!(small.len() <= ACTOR_PHOTO_MAX_BYTES);
        assert_eq!(validate_image(&small).unwrap(), small);
        assert!(validate_image(&smooth_jpeg(300, 300)).is_ok());
        assert_eq!(
            validate_image(&jpeg(1200, 1200, 3)).unwrap_err(),
            DomainError::SourceUnreadable
        );
        assert_eq!(
            validate_image(b"not a jpeg").unwrap_err(),
            DomainError::SourceUnreadable
        );
        // A 400 px picture over 48 KB is re-encoded at <= 300 px.
        let large = large_jpeg(400, 400);
        assert!(large.len() > ACTOR_PHOTO_MAX_BYTES);
        let processed = validate_image(&large).unwrap();
        assert!(processed.len() <= ACTOR_PHOTO_MAX_BYTES);
        let decoded = image::load_from_memory(&processed).unwrap();
        assert!(decoded.width() <= 300 && decoded.height() <= 300);
    }
}
