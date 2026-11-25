use std::collections::{HashMap, HashSet};

use mypikpak_domain::{
    capability::{CapabilityCatalog, CatalogOperation, Status},
    error::DomainError,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AdapterKind {
    Fake,
    Real,
}

#[derive(Debug)]
pub struct CatalogError;

impl std::fmt::Display for CatalogError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("invalid capability catalog")
    }
}

impl std::error::Error for CatalogError {}

pub struct CapabilityService {
    operations: Vec<CatalogOperation>,
    enabled: HashSet<String>,
}

impl CapabilityService {
    pub fn new(catalog: &str, wired: &[(&str, AdapterKind)]) -> Result<Self, CatalogError> {
        let catalog: CapabilityCatalog = serde_json::from_str(catalog).map_err(|_| CatalogError)?;
        if catalog.schema_version != 1 || catalog.operations.is_empty() {
            return Err(CatalogError);
        }
        let wired: HashMap<_, _> = wired.iter().copied().collect();
        let mut seen = HashSet::new();
        let mut enabled = HashSet::new();
        for operation in &catalog.operations {
            let id = operation.operation_id.0.as_str();
            if id.is_empty() || !seen.insert(id) {
                return Err(CatalogError);
            }
            if wired.get(id).is_some_and(|kind| {
                *kind == AdapterKind::Fake || operation.status == Status::Confirmed
            }) {
                enabled.insert(id.to_owned());
            }
        }
        Ok(Self {
            operations: catalog.operations,
            enabled,
        })
    }

    pub fn snapshot(&self) -> impl Iterator<Item = (&CatalogOperation, bool)> {
        self.operations
            .iter()
            .map(|op| (op, self.enabled.contains(&op.operation_id.0)))
    }

    pub fn require_enabled(&self, operation: &str) -> Result<(), DomainError> {
        self.enabled
            .contains(operation)
            .then_some(())
            .ok_or(DomainError::UnsupportedCapability)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CATALOG: &str = include_str!("../../../specs/providers/pikpak/catalog.json");

    #[test]
    fn gates_each_operation_independently() {
        // Self-contained catalog: the gating LOGIC is tested independently of
        // which operations the shipping catalog has confirmed, so enabling a
        // new operation after live verification never breaks this test.
        let catalog = r#"{
            "schemaVersion": 1,
            "operations": [
                {"operationId":"auth.session.login","capabilityFamily":"PK-AUTH","surface":"HTTP","evidenceLevel":"LIVE_REPRODUCED","status":"CONFIRMED","implementedInModule":"M1"},
                {"operationId":"drive.list.children","capabilityFamily":"PK-DRIVE","surface":"HTTP","evidenceLevel":"LIVE_OBSERVED","status":"NOT_RUN","implementedInModule":"M2"},
                {"operationId":"drive.item.get","capabilityFamily":"PK-DRIVE","surface":"HTTP","evidenceLevel":"SOURCE_CANDIDATE","status":"NOT_RUN","implementedInModule":"M2"},
                {"operationId":"transfer.download.enqueue","capabilityFamily":"PK-DOWN","surface":"HTTP","evidenceLevel":"SOURCE_CANDIDATE","status":"NOT_RUN","implementedInModule":"M3"}
            ]
        }"#;
        let service = CapabilityService::new(
            catalog,
            &[
                ("auth.session.login", AdapterKind::Real),
                ("drive.list.children", AdapterKind::Fake),
                ("drive.item.get", AdapterKind::Real),
                ("unknown", AdapterKind::Fake),
            ],
        )
        .unwrap();
        // Real adapter + CONFIRMED → enabled.
        assert_eq!(service.require_enabled("auth.session.login"), Ok(()));
        // Fake adapter → enabled regardless of NOT_RUN status.
        assert_eq!(service.require_enabled("drive.list.children"), Ok(()));
        // Real adapter but NOT_RUN, and unwired/unknown → disabled, zero calls.
        for disabled in ["drive.item.get", "transfer.download.enqueue", "unknown"] {
            let mut calls = 0;
            assert_eq!(
                service
                    .require_enabled(disabled)
                    .map(|()| calls += 1),
                Err(DomainError::UnsupportedCapability)
            );
            assert_eq!(calls, 0);
        }
    }

    #[test]
    fn rejects_invalid_startup_catalogs() {
        for invalid in [
            CATALOG.replace("\"schemaVersion\": 1", "\"schemaVersion\": 2"),
            CATALOG.replace("NOT_RUN", "INVALID"),
            CATALOG.replace("schemaVersion", "unknownField"),
            CATALOG.replace("drive.item.get", "drive.list.children"),
        ] {
            assert!(CapabilityService::new(&invalid, &[]).is_err());
        }
    }
}
