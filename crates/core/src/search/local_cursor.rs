use mypikpak_domain::{drive::DriveFacet, error::DomainError};

pub(crate) fn encode_local_recent_cursor(
    cutoff_ms: i64,
    offset: usize,
    chain_id: Option<u64>,
) -> String {
    let chain_id = chain_id.unwrap_or(0);
    format!("r1:{cutoff_ms}:local:{offset}:{chain_id}")
}

pub(super) fn decode_local_recent_cursor(
    cursor: &str,
) -> Result<(i64, usize, Option<u64>), DomainError> {
    let mut fields = cursor.split(':');
    match (
        fields.next(),
        fields.next(),
        fields.next(),
        fields.next(),
        fields.next(),
        fields.next(),
    ) {
        (Some("r1"), Some(cutoff), Some("local"), Some(offset), chain, None) => Ok((
            cutoff.parse().map_err(|_| DomainError::InvalidInput)?,
            offset.parse().map_err(|_| DomainError::InvalidInput)?,
            chain
                .and_then(|chain| chain.parse::<u64>().ok())
                .filter(|&chain| chain != 0),
        )),
        _ => Err(DomainError::InvalidInput),
    }
}

/// BRW-B17 SQL facet cursor: next offset plus the generation page 1 observed.
/// `UnsupportedCapability` means "not one of our local cursors" so the caller
/// may fall back to the server, rather than a malformed local cursor.
pub(super) fn encode_local_facet_cursor(
    facet: DriveFacet,
    cutoff_ms: i64,
    offset: usize,
    generation: i64,
) -> String {
    match facet {
        DriveFacet::Recent => format!("r1:{cutoff_ms}:local:{offset}:{generation}"),
        DriveFacet::Starred => format!("s1:{offset}:{generation}"),
    }
}

pub(super) fn decode_local_facet_cursor(
    cursor: &str,
    facet: DriveFacet,
) -> Result<(i64, usize, i64), DomainError> {
    let generation = |value: &str| {
        value
            .parse::<i64>()
            .ok()
            .filter(|generation| *generation > 0)
            .ok_or(DomainError::UnsupportedCapability)
    };
    match facet {
        DriveFacet::Recent => {
            let mut fields = cursor.split(':');
            match (
                fields.next(),
                fields.next(),
                fields.next(),
                fields.next(),
                fields.next(),
                fields.next(),
            ) {
                (
                    Some("r1"),
                    Some(cutoff),
                    Some("local"),
                    Some(offset),
                    Some(generation_value),
                    None,
                ) => Ok((
                    cutoff
                        .parse()
                        .map_err(|_| DomainError::UnsupportedCapability)?,
                    offset
                        .parse()
                        .map_err(|_| DomainError::UnsupportedCapability)?,
                    generation(generation_value)?,
                )),
                _ => Err(DomainError::UnsupportedCapability),
            }
        }
        DriveFacet::Starred => {
            let mut fields = cursor.split(':');
            match (fields.next(), fields.next(), fields.next(), fields.next()) {
                (Some("s1"), Some(offset), Some(generation_value), None) => Ok((
                    0,
                    offset
                        .parse()
                        .map_err(|_| DomainError::UnsupportedCapability)?,
                    generation(generation_value)?,
                )),
                _ => Err(DomainError::UnsupportedCapability),
            }
        }
    }
}
