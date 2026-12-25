#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]

use mypikpak_core::cloud::torrent::{
    TORRENT_MAX_BYTES, TORRENT_MAX_DEPTH, TorrentParseError, torrent_to_magnet,
};

fn unused_hash(_: &[u8]) -> [u8; 20] {
    panic!("a refused file is never hashed")
}

fn bencode_bytes(bytes: &[u8]) -> Vec<u8> {
    let mut out = format!("{}:", bytes.len()).into_bytes();
    out.extend_from_slice(bytes);
    out
}

fn bencode_str(text: &str) -> Vec<u8> {
    bencode_bytes(text.as_bytes())
}

fn single_file_torrent() -> (Vec<u8>, Vec<u8>) {
    // Keys sorted in bencode order: length, name, piece length, pieces
    let mut info = Vec::new();
    info.push(b'd');
    info.extend_from_slice(&bencode_str("length"));
    info.extend_from_slice(b"i1024e");
    info.extend_from_slice(&bencode_str("name"));
    info.extend_from_slice(&bencode_str("sample.bin"));
    info.extend_from_slice(&bencode_str("piece length"));
    info.extend_from_slice(b"i16384e");
    info.extend_from_slice(&bencode_str("pieces"));
    info.extend_from_slice(&bencode_bytes(&[0xAB; 20]));
    info.push(b'e');

    let mut torrent = Vec::new();
    torrent.push(b'd');
    // Key before `info`
    torrent.extend_from_slice(&bencode_str("announce"));
    torrent.extend_from_slice(&bencode_str("https://tracker.invalid/announce"));
    torrent.extend_from_slice(&bencode_str("info"));
    torrent.extend_from_slice(&info);
    // Key after `info`
    torrent.extend_from_slice(&bencode_str("url-list"));
    torrent.extend_from_slice(&bencode_str("https://mirror.invalid/sample.bin"));
    torrent.push(b'e');
    (torrent, info)
}

fn multi_file_torrent() -> (Vec<u8>, Vec<u8>) {
    let mut info = Vec::new();
    info.push(b'd');
    info.extend_from_slice(&bencode_str("files"));
    info.push(b'l');
    info.push(b'd');
    info.extend_from_slice(&bencode_str("length"));
    info.extend_from_slice(b"i512e");
    info.extend_from_slice(&bencode_str("path"));
    info.push(b'l');
    info.extend_from_slice(&bencode_str("sub"));
    info.extend_from_slice(&bencode_str("a.bin"));
    info.push(b'e');
    info.push(b'e');
    info.push(b'e');
    info.extend_from_slice(&bencode_str("name"));
    info.extend_from_slice(&bencode_str("bundle"));
    info.extend_from_slice(&bencode_str("piece length"));
    info.extend_from_slice(b"i32768e");
    info.extend_from_slice(&bencode_str("pieces"));
    info.extend_from_slice(&bencode_bytes(&[0xCD; 40]));
    info.push(b'e');

    let mut torrent = Vec::new();
    torrent.push(b'd');
    torrent.extend_from_slice(&bencode_str("comment"));
    torrent.extend_from_slice(&bencode_str("fixture"));
    torrent.extend_from_slice(&bencode_str("info"));
    torrent.extend_from_slice(&info);
    torrent.extend_from_slice(&bencode_str("zz-after"));
    torrent.extend_from_slice(b"i42e");
    torrent.push(b'e');
    (torrent, info)
}

fn v2_only_torrent() -> Vec<u8> {
    let mut info = Vec::new();
    info.push(b'd');
    info.extend_from_slice(&bencode_str("file tree"));
    info.extend_from_slice(b"de");
    info.extend_from_slice(&bencode_str("meta version"));
    info.extend_from_slice(b"i2e");
    info.extend_from_slice(&bencode_str("name"));
    info.extend_from_slice(&bencode_str("v2-only"));
    info.extend_from_slice(&bencode_str("piece length"));
    info.extend_from_slice(b"i16384e");
    info.push(b'e');

    let mut torrent = Vec::new();
    torrent.push(b'd');
    torrent.extend_from_slice(&bencode_str("info"));
    torrent.extend_from_slice(&info);
    torrent.push(b'e');
    torrent
}

fn hybrid_v1_v2_torrent() -> (Vec<u8>, Vec<u8>) {
    let mut info = Vec::new();
    info.push(b'd');
    info.extend_from_slice(&bencode_str("file tree"));
    info.extend_from_slice(b"de");
    info.extend_from_slice(&bencode_str("length"));
    info.extend_from_slice(b"i2048e");
    info.extend_from_slice(&bencode_str("meta version"));
    info.extend_from_slice(b"i2e");
    info.extend_from_slice(&bencode_str("name"));
    info.extend_from_slice(&bencode_str("hybrid.bin"));
    info.extend_from_slice(&bencode_str("piece length"));
    info.extend_from_slice(b"i16384e");
    info.extend_from_slice(&bencode_str("pieces"));
    info.extend_from_slice(&bencode_bytes(&[0xEF; 20]));
    info.push(b'e');

    let mut torrent = Vec::new();
    torrent.push(b'd');
    torrent.extend_from_slice(&bencode_str("info"));
    torrent.extend_from_slice(&info);
    torrent.push(b'e');
    (torrent, info)
}

#[test]
fn lc36_table_valid_single_multi_and_hybrid_torrents() {
    let (single, single_info) = single_file_torrent();
    let (multi, multi_info) = multi_file_torrent();
    let (hybrid, hybrid_info) = hybrid_v1_v2_torrent();

    // The hash must cover exactly the raw `info` bytes. The digest itself is
    // checked where the hash lives: lc36_torrent_grant_loads (desktop).
    for (bytes, info) in [
        (&single, &single_info),
        (&multi, &multi_info),
        (&hybrid, &hybrid_info),
    ] {
        let mut hashed = Vec::new();
        let magnet = torrent_to_magnet(bytes, |raw| {
            hashed = raw.to_vec();
            std::array::from_fn(|index| index as u8)
        });
        assert_eq!(&hashed, info);
        assert_eq!(
            magnet.as_deref(),
            Ok("magnet:?xt=urn:btih:000102030405060708090a0b0c0d0e0f10111213")
        );
    }
}

#[test]
fn lc36_table_rejects_invalid_v2_only_deep_and_oversize() {
    let deep_nest = {
        let mut buf = Vec::new();
        buf.extend(std::iter::repeat_n(b'l', TORRENT_MAX_DEPTH + 10));
        buf.extend(std::iter::repeat_n(b'e', TORRENT_MAX_DEPTH + 10));
        buf
    };
    let oversize = vec![b'0'; TORRENT_MAX_BYTES + 1];

    let cases: &[(&str, &[u8], TorrentParseError)] = &[
        ("empty", b"", TorrentParseError::Invalid),
        ("not-dict", b"l4:infoe", TorrentParseError::Invalid),
        ("no-info", b"d3:foo3:bare", TorrentParseError::Invalid),
        ("info-not-dict", b"d4:info3:bare", TorrentParseError::Invalid),
        (
            "info-empty-pieces",
            b"d4:infod4:name1:a6:pieces0:ee",
            TorrentParseError::Invalid,
        ),
        (
            "info-bad-pieces-len",
            b"d4:infod4:name1:a6:pieces19:1234567890123456789ee",
            TorrentParseError::Invalid,
        ),
        (
            "duplicate-info",
            b"d4:infod4:name1:a6:pieces20:12345678901234567890e4:infod4:name1:b6:pieces20:12345678901234567890ee",
            TorrentParseError::Invalid,
        ),
        (
            "trailing-bytes",
            b"d4:infod4:name1:a6:pieces20:12345678901234567890eeX",
            TorrentParseError::Invalid,
        ),
        ("bad-int-neg-zero", b"di-0ee", TorrentParseError::Invalid),
        ("bad-int-leading-zero", b"di01ee", TorrentParseError::Invalid),
        (
            "bad-str-len-overflow",
            b"d999999999999999999999999999:a",
            TorrentParseError::Invalid,
        ),
        ("v2-only", &v2_only_torrent(), TorrentParseError::Invalid),
        ("deep-nesting", &deep_nest, TorrentParseError::Invalid),
        ("oversize", &oversize, TorrentParseError::TooLarge),
    ];

    for (label, input, expected) in cases {
        assert_eq!(
            torrent_to_magnet(input, unused_hash),
            Err(*expected),
            "case {label} failed"
        );
    }
}

#[test]
fn lc36_every_truncation_of_fixtures_fails_without_panic() {
    let (single, _) = single_file_torrent();
    let (multi, _) = multi_file_torrent();
    for fixture in [&single, &multi] {
        for len in 0..fixture.len() {
            assert_eq!(
                torrent_to_magnet(&fixture[..len], unused_hash),
                Err(TorrentParseError::Invalid),
                "truncation at {len} of {} bytes must fail cleanly",
                fixture.len()
            );
        }
    }
}

#[test]
fn lc36_random_bytes_fixed_seed_never_panics() {
    let mut seed: u64 = 0x5EED_C0DE_2026_1225;
    let mut next_u8 = || -> u8 {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 24) as u8
    };
    for case in 0..2048 {
        let len = (next_u8() as usize) * 2 + (case % 37);
        let mut buf = Vec::with_capacity(len + 16);
        if case % 4 == 0 {
            buf.extend_from_slice(b"d4:infod");
        }
        for _ in 0..len {
            buf.push(next_u8());
        }
        let _ = torrent_to_magnet(&buf, |_| [0; 20]);
    }
}
