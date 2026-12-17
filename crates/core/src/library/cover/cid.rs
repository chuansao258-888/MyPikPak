const PREFIXES: [&str; 14] = [
    "", "1", "118", "h_068", "13", "24", "55", "84", "h_1711", "h_086", "h_1472", "5050", "h_237",
    "h_1416",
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
pub fn query_word(code: &str) -> Option<String> {
    let (label, n) = parts(code)?;
    Some(format!("{label}{n:05}"))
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
            ("digital/video", format!("{prefix}{label}{n:05}")),
            ("mono/movie/adult", format!("{prefix}{label}{n:03}")),
        ] {
            urls.push((
                prefix.to_owned(),
                format!("https://pics.dmm.co.jp/{path}/{cid}/{cid}pl.jpg"),
            ));
        }
    }
    urls
}
pub fn mgstage(code: &str) -> Option<String> {
    let (label, _) = parts(code)?;
    let dir = match label.as_str() {
        "siro" => "shirouto",
        "200gana" => "prestige",
        "300mium" => "prestige",
        "259luxu" => "luxurytv",
        _ => return None,
    };
    let (_, num) = code.rsplit_once('-')?;
    Some(format!(
        "https://image.mgstage.com/images/{dir}/{label}/{num}/pb_e_{label}-{num}.jpg"
    ))
}
#[cfg(test)]
#[test]
fn lib_b19_cid_candidates_table() {
    let c = candidates("START-100", None);
    assert!(c.len() <= 40);
    assert!(c[0].1.ends_with("/start00100pl.jpg"));
    assert!(c[1].1.ends_with("/start100pl.jpg"));
    assert_eq!(c[2].0, "1");
    assert!(
        mgstage("SIRO-1000")
            .unwrap()
            .ends_with("/shirouto/siro/1000/pb_e_siro-1000.jpg")
    );
}
