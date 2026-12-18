#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use mypikpak_provider_pikpak::wire::flex::{i64_opt, u64_opt};
use serde::Deserialize;

#[derive(Debug, Deserialize)]
struct U(#[serde(deserialize_with = "u64_opt")] Option<u64>);
#[derive(Debug, Deserialize)]
struct I(#[serde(deserialize_with = "i64_opt")] Option<i64>);

#[test]
fn accepts_numbers_strings_empty_and_null_and_rejects_invalid_numerics() {
    assert!(serde_json::from_str::<U>(r#"{"0":1}"#).err().is_some());
    assert_eq!(serde_json::from_str::<U>(r#"1"#).unwrap().0, Some(1));
    assert_eq!(serde_json::from_str::<U>(r#""2""#).unwrap().0, Some(2));
    assert_eq!(serde_json::from_str::<U>("null").unwrap().0, None);
    assert_eq!(serde_json::from_str::<U>("\"\"").unwrap().0, None);
    assert!(serde_json::from_str::<U>(r#""bad""#).is_err());
    assert_eq!(serde_json::from_str::<I>(r#"-3"#).unwrap().0, Some(-3));
    assert_eq!(serde_json::from_str::<I>("\"\"").unwrap().0, None);
    assert!(serde_json::from_str::<I>(r#"1.5"#).is_err());
}
