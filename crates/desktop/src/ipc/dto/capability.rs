use mypikpak_domain::capability::{
    CapabilityFamily, CatalogOperation, EvidenceLevel, Module, OperationId, Status, Surface,
};
use serde::Serialize;
use specta::Type;

#[derive(Debug, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CapabilitySnapshotDto {
    pub operations: Vec<CapabilityDescriptorDto>,
}

#[derive(Debug, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CapabilityDescriptorDto {
    pub operation_id: OperationId,
    pub capability_family: CapabilityFamily,
    pub surface: Surface,
    pub evidence_level: EvidenceLevel,
    pub status: Status,
    pub implemented_in_module: Module,
    pub enabled: bool,
}

impl From<(CatalogOperation, bool)> for CapabilityDescriptorDto {
    fn from((op, enabled): (CatalogOperation, bool)) -> Self {
        Self {
            operation_id: op.operation_id,
            capability_family: op.capability_family,
            surface: op.surface,
            evidence_level: op.evidence_level,
            status: op.status,
            implemented_in_module: op.implemented_in_module,
            enabled,
        }
    }
}
