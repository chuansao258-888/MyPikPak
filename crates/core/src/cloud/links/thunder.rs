pub(super) fn decode(text: &str) -> Result<String, ()> {
    let payload = text.get(10..).ok_or(())?;
    // CLD-LINK-R3: some shared thunder links carry a trailing `/` after the Base64 payload.
    let payload = payload.strip_suffix('/').unwrap_or(payload);
    let decoded = decode_base64(payload)?;
    let value = String::from_utf8(decoded).map_err(|_| ())?;
    value
        .strip_prefix("AA")
        .and_then(|value| value.strip_suffix("ZZ"))
        .map(str::to_owned)
        .ok_or(())
}

fn decode_base64(value: &str) -> Result<Vec<u8>, ()> {
    let bytes = value.as_bytes();
    if bytes.is_empty() || !bytes.len().is_multiple_of(4) {
        return Err(());
    }
    let mut output = Vec::with_capacity(bytes.len() / 4 * 3);
    for (chunk_index, chunk) in bytes.chunks(4).enumerate() {
        let last = chunk_index + 1 == bytes.len() / 4;
        let a = sextet(chunk[0]).ok_or(())?;
        let b = sextet(chunk[1]).ok_or(())?;
        let c_pad = chunk[2] == b'=';
        let d_pad = chunk[3] == b'=';
        if c_pad && !d_pad || (c_pad || d_pad) && !last {
            return Err(());
        }
        let c = if c_pad {
            0
        } else {
            sextet(chunk[2]).ok_or(())?
        };
        let d = if d_pad {
            0
        } else {
            sextet(chunk[3]).ok_or(())?
        };
        if c_pad && b & 0x0f != 0 || d_pad && !c_pad && c & 0x03 != 0 {
            return Err(());
        }
        output.push((a << 2) | (b >> 4));
        if !c_pad {
            output.push((b << 4) | (c >> 2));
        }
        if !d_pad {
            output.push((c << 6) | d);
        }
    }
    Ok(output)
}

fn sextet(value: u8) -> Option<u8> {
    match value {
        b'A'..=b'Z' => Some(value - b'A'),
        b'a'..=b'z' => Some(value - b'a' + 26),
        b'0'..=b'9' => Some(value - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}
