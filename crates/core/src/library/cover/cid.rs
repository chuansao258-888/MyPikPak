const PREFIXES: [&str; 15] = [
    "", "1", "118", "h_068", "13", "24", "55", "84", "h_1711", "h_086", "h_1472", "5050", "h_237",
    "h_1416", "49",
];
pub fn parts(code: &str) -> Option<(String, u32)> {
    let (label, num) = code.rsplit_once('-')?;
    if label.is_empty()
        || label.len() > 16
        || !label
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        || !num.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    Some((label.to_ascii_lowercase(), num.parse().ok()?))
}
fn digital_id(prefix: &str, label: &str, n: u32) -> String {
    format!("{prefix}{label}{n:05}")
}
pub fn query_word(code: &str) -> Option<String> {
    let (label, n) = parts(code)?;
    Some(digital_id("", &label, n))
}
/// SCR-R3: the digital ids DMM may sell this code under, the bare id first.
pub fn digital_ids(code: &str) -> Vec<String> {
    let Some((label, n)) = parts(code) else {
        return vec![];
    };
    PREFIXES.map(|p| digital_id(p, &label, n)).into()
}
pub fn candidates(code: &str, learned: Option<&str>) -> Vec<(String, String)> {
    let Some((label, n)) = parts(code) else {
        return vec![];
    };
    let learned = learned.filter(|v| PREFIXES.contains(v));
    let mut urls = Vec::new();
    for prefix in learned
        .into_iter()
        .chain(PREFIXES.into_iter().filter(|p| Some(*p) != learned))
    {
        for (path, cid) in [
            ("digital/video", digital_id(prefix, &label, n)),
            ("mono/movie/adult", format!("{prefix}{label}{n:03}")),
        ] {
            urls.push((
                prefix.to_owned(),
                format!("https://pics.dmm.co.jp/{path}/{cid}/{cid}pl.jpg"),
            ));
        }
    }
    if learned.is_none() {
        // Keep both common digital paths ahead of the first mono path.
        urls.swap(1, 2);
    }
    urls
}
/// FB-05: Prestige/MGS label prefixes whose cover lives on `image.mgstage.com`
/// under the shared `prestige` directory (same layout as `200gana`/`300mium`).
const MGSTAGE_PRESTIGE_LABELS: [&str; 12] = [
    "abf", "abw", "abp", "chn", "edd", "sga", "tre", "yrh", "docp", "maan", "ntk", "ara",
];
/// Whether `prefix` is a known DMM image prefix (learned values are trusted).
pub fn known_prefix(prefix: &str) -> bool {
    PREFIXES.contains(&prefix)
}
pub fn mgstage(code: &str) -> Option<String> {
    let (label, _) = parts(code)?;
    let dir = match label.as_str() {
        "siro" => "shirouto",
        "200gana" | "300mium" => "prestige",
        "259luxu" => "luxurytv",
        _ if MGSTAGE_PRESTIGE_LABELS.contains(&label.as_str()) => "prestige",
        _ => return None,
    };
    let (_, num) = code.rsplit_once('-')?;
    Some(format!(
        "https://image.mgstage.com/images/{dir}/{label}/{num}/pb_e_{label}-{num}.jpg"
    ))
}
#[cfg(test)]
#[test]
fn scr_r3_digital_ids_cover_every_prefix_once() {
    let ids = digital_ids("EKDV-321");
    assert_eq!(ids[0], "ekdv00321");
    assert!(ids.iter().any(|id| id == "49ekdv00321"));
    let unique: std::collections::HashSet<_> = ids.iter().collect();
    assert_eq!(unique.len(), ids.len());
    assert!(digital_ids("EKDV").is_empty());
}
#[cfg(test)]
#[test]
fn lib_b19_cid_candidates_table() {
    let c = candidates("START-100", None);
    assert!(c.len() <= 40);
    assert!(c[0].1.ends_with("/start00100pl.jpg"));
    assert!(c[1].1.ends_with("/1start00100pl.jpg"));
    assert!(c[2].1.ends_with("/start100pl.jpg"));
    assert!(
        mgstage("SIRO-1000")
            .unwrap()
            .ends_with("/shirouto/siro/1000/pb_e_siro-1000.jpg")
    );
    // FB-05: Prestige/MGS labels resolve directly to image.mgstage.com.
    for label in [
        "abf", "abw", "abp", "chn", "edd", "sga", "tre", "yrh", "docp", "maan", "ntk", "ara",
    ] {
        let url = mgstage(&format!("{}-017", label.to_ascii_uppercase())).unwrap();
        assert_eq!(
            url,
            format!("https://image.mgstage.com/images/prestige/{label}/017/pb_e_{label}-017.jpg"),
            "mgstage label {label}"
        );
    }
    assert!(mgstage("XYZ-017").is_none());
}
