use crate::model::{CAPTURES, Error, Manifest, Operation, READ_POST_PATHS, Result, spans};
use std::{collections::BTreeSet, fs, path::Path};

pub fn load(path: &Path) -> Result<Manifest> {
    let manifest: Manifest = serde_json::from_slice(&fs::read(path)?)?;
    validate(&manifest)?;
    Ok(manifest)
}

/// Every placeholder reference in a row, e.g. `{fileId}` in a path, query or body string value.
fn placeholders(op: &Operation) -> Vec<String> {
    let mut text = op.path.clone();
    if let Some(query) = &op.query {
        text.push(' ');
        text.push_str(query);
    }
    if let Some(body) = &op.body {
        text.push(' ');
        text.push_str(&body.to_string());
    }
    spans(&text).into_iter().map(|(_, _, name)| name).collect()
}

fn known_source(source: &str) -> bool {
    matches!(
        source,
        "SOURCE_CANDIDATE" | "OFFICIAL" | "LEGACY" | "LIVE_OBSERVED"
    )
}

fn is_write_allowed(method: &str, path: &str) -> bool {
    matches!(
        (method, path),
        ("POST", "/drive/v1/files")
            | ("PATCH", "/drive/v1/files/{createdSubId}")
            | ("PATCH", "/drive/v1/files/{fileId}")
            | ("POST", "/drive/v1/files:star")
            | ("POST", "/drive/v1/files:unstar")
            | ("POST", "/drive/v1/files:batchCopy")
            | ("POST", "/drive/v1/files:batchMove")
            | ("POST", "/drive/v1/files:batchTrash")
            | ("POST", "/drive/v1/files:batchUntrash")
            | ("POST", "/drive/v1/files:batchDelete")
            | ("POST", "/drive/v1/files/pack")
            | ("POST", "/drive/v1/files/unpack")
            | ("PATCH", "/drive/v1/files/trash:empty")
            | ("POST", "/drive/v1/share")
            | ("PATCH", "/drive/v1/share")
            | ("POST", "/drive/v1/share:batchDelete")
            | ("POST", "/drive/v1/share/status/files")
            | ("POST", "/drive/v1/share/restore")
            | ("POST", "/phrase/v1/content/share")
            | ("POST", "/drive/v1/events")
            | ("POST", "/drive/v1/events:delete")
            | ("POST", "/drive/v1/task")
            | ("POST", "/drive/v1/tasks:clear")
            | ("DELETE", "/drive/v1/tasks")
            | ("POST", "/v1/auth/revoke")
            | ("POST", "/v1/auth/token")
    )
}

pub fn validate(manifest: &Manifest) -> Result<()> {
    let mode = manifest.mode.as_deref().unwrap_or("read-only");
    if !matches!(mode, "read-only" | "write-experiment" | "data-plane") {
        return Err(Error(format!("unknown manifest mode: {mode}")));
    }
    if manifest.schema_version != 2
        || manifest.budgets.max_requests == 0
        || manifest.budgets.max_requests > 40
        || manifest.budgets.request_timeout_seconds == 0
        || manifest.budgets.max_pages_per_list == 0
    {
        return Err(Error(
            "manifest needs schemaVersion 2 and a request budget within the read-only cap".into(),
        ));
    }
    let mut ids = BTreeSet::new();
    // A `{pageToken}` row is only meaningful after an earlier row paginated the very same request.
    let mut paginated: BTreeSet<(String, String, String)> = BTreeSet::new();
    for operation in &manifest.operations {
        let host_ok = match mode {
            "data-plane" => matches!(operation.host.as_str(), "user" | "drive" | "signed-url"),
            "write-experiment" => {
                matches!(operation.host.as_str(), "user" | "drive" | "user-unauth")
            }
            _ => matches!(operation.host.as_str(), "user" | "drive"),
        };
        let path_ok = if operation.host == "signed-url" {
            matches!(operation.path.as_str(), "{downloadUrl}" | "{mediaUrl}")
                && operation.range.is_some()
        } else {
            operation.path.starts_with('/')
        };
        let method_ok = match mode {
            "write-experiment" => {
                operation.method == "GET"
                    || (operation.method == "POST"
                        && READ_POST_PATHS.contains(&operation.path.as_str()))
                    || is_write_allowed(&operation.method, &operation.path)
            }
            _ => {
                operation.read_only
                    && (operation.method == "GET"
                        || (operation.method == "POST"
                            && READ_POST_PATHS.contains(&operation.path.as_str())))
            }
        };
        if !known_source(&operation.source)
            || !host_ok
            || !path_ok
            || !method_ok
            || !ids.insert(&operation.id)
        {
            return Err(Error(format!(
                "{} is not an allowlisted {} operation",
                operation.id, mode
            )));
        }
        for name in placeholders(operation) {
            if !CAPTURES.contains(&name.as_str()) {
                return Err(Error(format!(
                    "{} references unknown capture {name}",
                    operation.id
                )));
            }
            if name == "pageToken"
                && !paginated.contains(&(
                    operation.host.clone(),
                    operation.path.clone(),
                    page_key(operation),
                ))
            {
                return Err(Error(format!(
                    "{} pages a request no earlier row captured a token for",
                    operation.id
                )));
            }
        }
        if operation.captures.iter().any(|c| c == "pageToken") {
            paginated.insert((
                operation.host.clone(),
                operation.path.clone(),
                page_key(operation),
            ));
        }
    }
    Ok(())
}

/// The request identity a page token belongs to: path plus every parameter except `page_token`.
pub fn page_key(op: &Operation) -> String {
    let query = op.query.clone().unwrap_or_default();
    let kept: Vec<&str> = query
        .split('&')
        .filter(|pair| !pair.is_empty() && !pair.starts_with("page_token="))
        .collect();
    format!("{}?{}", op.path, kept.join("&"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Budgets;
    use serde_json::json;

    fn op(id: &str, method: &str, path: &str, query: Option<&str>) -> Operation {
        Operation {
            id: id.into(),
            method: method.into(),
            host: "drive".into(),
            path: path.into(),
            query: query.map(str::to_string),
            body: None,
            list: Some("files".into()),
            captures: vec![],
            filter_honoured: None,
            range: None,
            source: "OFFICIAL".into(),
            read_only: true,
        }
    }

    fn manifest(operations: Vec<Operation>) -> Manifest {
        Manifest {
            schema_version: 2,
            source_version: "official-2.16.1".into(),
            mode: None,
            budgets: Budgets {
                max_requests: 40,
                request_timeout_seconds: 20,
                max_pages_per_list: 2,
            },
            operations,
        }
    }

    #[test]
    fn rejects_write_fixture() {
        let value: Manifest =
            serde_json::from_str(include_str!("../tests/fixtures/manifest-reject.json")).unwrap();
        assert!(validate(&value).is_err());
    }

    #[test]
    fn accepts_declared_shapes_and_read_post() {
        let mut share = op("SHR-05", "POST", "/drive/v1/share/status/files", None);
        share.body = Some(json!({"file_ids": ["{fileId}"]}));
        assert!(
            validate(&manifest(vec![
                op(
                    "DRV-01.small",
                    "GET",
                    "/drive/v1/files",
                    Some("limit=2&parent_id=*"),
                ),
                share
            ]))
            .is_ok()
        );
    }

    #[test]
    fn rejects_write_post_unknown_capture_and_orphan_page_token() {
        assert!(
            validate(&manifest(vec![op(
                "DRV-06",
                "POST",
                "/drive/v1/files",
                None,
            )]))
            .is_err()
        );
        assert!(
            validate(&manifest(vec![op(
                "DRV-04",
                "GET",
                "/drive/v1/files/{zipId}",
                Some("usage=FETCH"),
            )]))
            .is_err()
        );
        let mut orphan = op(
            "DRV-01.page2",
            "GET",
            "/drive/v1/files",
            Some("limit=2&parent_id=*&page_token={pageToken}"),
        );
        orphan.captures = vec!["pageToken".into()];
        assert!(validate(&manifest(vec![orphan])).is_err());
        let mut first = op(
            "DRV-01.small",
            "GET",
            "/drive/v1/files",
            Some("limit=2&parent_id=*"),
        );
        first.captures = vec!["pageToken".into()];
        let mut follower = op(
            "DRV-01.page2",
            "GET",
            "/drive/v1/files",
            Some("limit=2&parent_id=*&page_token={pageToken}"),
        );
        follower.captures = vec!["pageToken".into()];
        assert!(validate(&manifest(vec![first.clone(), follower])).is_ok());
        let mismatched = op(
            "DRV-01.page2",
            "GET",
            "/drive/v1/files",
            Some("limit=100&parent_id=*&page_token={pageToken}"),
        );
        assert!(validate(&manifest(vec![first, mismatched])).is_err());
    }

    #[test]
    fn accepts_write_experiment_and_data_plane_modes_and_rejects_empty_trash() {
        let mut write_manifest = manifest(vec![Operation {
            read_only: false,
            ..op("DRV-06", "POST", "/drive/v1/files", None)
        }]);
        write_manifest.mode = Some("write-experiment".into());
        assert!(validate(&write_manifest).is_ok());

        let mut empty_trash = manifest(vec![Operation {
            read_only: false,
            ..op("TRS-05", "POST", "/drive/v1/files:emptyTrash", None)
        }]);
        empty_trash.mode = Some("write-experiment".into());
        assert!(validate(&empty_trash).is_err());

        let mut range_op = op("TRN-01", "GET", "{downloadUrl}", None);
        range_op.host = "signed-url".into();
        range_op.range = Some("bytes=0-1023".into());
        let mut data_manifest = manifest(vec![range_op]);
        data_manifest.mode = Some("data-plane".into());
        assert!(validate(&data_manifest).is_ok());
    }
}
