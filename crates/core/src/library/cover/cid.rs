const PREFIXES: [&str; 15] = [
    "", "1", "118", "h_068", "13", "24", "55", "84", "h_1711", "h_086", "h_1472", "5050", "h_237",
    "h_1416", "49",
];
/// COV-2 b: labels that DMM sells under an id number of their own.
const LABEL_PREFIXES: [(&str, &str); 3] = [("dv", "53"), ("kv", "h_955"), ("ufd", "24")];
fn table_prefix(label: &str) -> Option<&'static str> {
    LABEL_PREFIXES
        .iter()
        .find(|(known, _)| *known == label)
        .map(|(_, prefix)| *prefix)
}
/// COV-2 b: the id number that the table gives the label of this code.
pub fn label_prefix(code: &str) -> Option<&'static str> {
    table_prefix(&parts(code)?.0)
}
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
/// SCR-R3: the digital ids DMM may sell this code under; the id of the table
/// comes first (COV-2 b), else the bare id.
pub fn digital_ids(code: &str) -> Vec<String> {
    let Some((label, n)) = parts(code) else {
        return vec![];
    };
    let table = table_prefix(&label);
    table
        .into_iter()
        .chain(PREFIXES.into_iter().filter(|p| Some(*p) != table))
        .map(|p| digital_id(p, &label, n))
        .collect()
}
pub fn candidates(code: &str, learned: Option<&str>) -> Vec<(String, String)> {
    let Some((label, n)) = parts(code) else {
        return vec![];
    };
    let table = table_prefix(&label);
    let learned = learned.filter(|v| known_prefix(v) && Some(*v) != table);
    let first: Vec<&str> = table.into_iter().chain(learned).collect();
    let mut urls = Vec::new();
    for prefix in first
        .iter()
        .copied()
        .chain(PREFIXES.into_iter().filter(|p| !first.contains(p)))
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
    if first.is_empty() {
        // Keep both common digital paths ahead of the first mono path.
        urls.swap(1, 2);
    }
    urls
}
/// FB-05: Prestige/MGS label prefixes whose cover lives on `image.mgstage.com`
/// under the shared `prestige` directory (same layout as `200gana`/`300mium`).
const MGSTAGE_PRESTIGE_LABELS: [&str; 26] = [
    "abf", "abw", "abp", "chn", "edd", "sga", "tre", "yrh", "docp", "maan", "ntk", "ara", "evo",
    "blo", "job", "aka", "mek", "shs", "jbs", "ezd", "wat", "tdt", "ppt", "yrz", "mdc", "hon",
];
/// Whether `prefix` is a known DMM image prefix (learned values are trusted).
pub fn known_prefix(prefix: &str) -> bool {
    PREFIXES.contains(&prefix) || LABEL_PREFIXES.iter().any(|(_, known)| *known == prefix)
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
#[cfg(test)]
#[test]
fn cov2_a_the_proven_prestige_labels_have_a_cover_address() {
    for label in [
        "evo", "blo", "job", "aka", "mek", "shs", "jbs", "ezd", "wat", "tdt", "ppt", "yrz", "mdc",
        "hon",
    ] {
        assert_eq!(
            mgstage(&format!("{}-017", label.to_ascii_uppercase())),
            Some(format!(
                "https://image.mgstage.com/images/prestige/{label}/017/pb_e_{label}-017.jpg"
            )),
            "mgstage label {label}"
        );
    }
}
#[cfg(test)]
#[test]
fn cov2_b_a_label_of_the_table_asks_its_id_first() {
    for (code, id, short) in [
        ("DV-1234", "53dv01234", "53dv1234"),
        ("KV-179", "h_955kv00179", "h_955kv179"),
    ] {
        let ids = digital_ids(code);
        assert_eq!(ids[0], id);
        assert_eq!(ids.len(), PREFIXES.len() + 1);
        for learned in [None, label_prefix(code)] {
            let urls = candidates(code, learned);
            assert_eq!(urls.len(), 2 * (PREFIXES.len() + 1));
            assert!(urls[0].1.ends_with(&format!("/{id}pl.jpg")));
            assert!(urls[1].1.ends_with(&format!("/{short}pl.jpg")));
        }
        // A learned prefix from the store still comes before the rest.
        let urls = candidates(code, Some("13"));
        assert_eq!(Some(urls[0].0.as_str()), label_prefix(code));
        assert_eq!((urls[2].0.as_str(), urls[3].0.as_str()), ("13", "13"));
    }
    assert!(known_prefix("53") && known_prefix("h_955"));
    // An id number that all labels are asked for moves to the front, once.
    let ids = digital_ids("UFD-012");
    assert_eq!(ids[0], "24ufd00012");
    assert_eq!(ids.len(), PREFIXES.len());
    let urls = candidates("UFD-012", None);
    assert_eq!(urls.len(), 2 * PREFIXES.len());
    assert!(urls[0].1.ends_with("/24ufd00012pl.jpg"));
}
#[cfg(test)]
#[test]
fn cov2_b_a_label_outside_the_table_asks_what_it_asked_before() {
    assert_eq!(label_prefix("SSIS-001"), None);
    let ids = digital_ids("SSIS-001");
    assert_eq!(ids, PREFIXES.map(|p| format!("{p}ssis00001")));
    let order: Vec<String> = candidates("SSIS-001", None)
        .into_iter()
        .take(4)
        .map(|(_, url)| url)
        .collect();
    assert_eq!(
        order,
        [
            "https://pics.dmm.co.jp/digital/video/ssis00001/ssis00001pl.jpg",
            "https://pics.dmm.co.jp/digital/video/1ssis00001/1ssis00001pl.jpg",
            "https://pics.dmm.co.jp/mono/movie/adult/ssis001/ssis001pl.jpg",
            "https://pics.dmm.co.jp/mono/movie/adult/1ssis001/1ssis001pl.jpg",
        ]
    );
}
