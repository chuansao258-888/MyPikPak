use qrcode::QrCode;

#[derive(Debug, PartialEq, Eq)]
pub struct QrRenderError;

pub fn svg(value: &str) -> Result<String, QrRenderError> {
    let code = QrCode::new(value.as_bytes()).map_err(|_| QrRenderError)?;
    Ok(code.render::<qrcode::render::svg::Color<'_>>().build())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_a_real_svg_for_device_urls() {
        let rendered = svg("https://device.example.invalid/qr?code=x").unwrap();
        assert!(rendered.contains("<svg"));
        assert!(rendered.contains("</svg>"));
    }

    #[test]
    fn oversized_payload_fails_instead_of_rendering_empty() {
        // Beyond QR version 40 capacity: the error must stay distinguishable
        // so the DTO layer can fail the attempt instead of shipping an empty
        // QR image (LGN-05 degradation).
        assert_eq!(svg(&"x".repeat(7000)).err(), Some(super::QrRenderError));
    }
}
