use serde::{Deserialize, Serialize};
use specta::Type;

#[derive(Clone, Debug, Deserialize, Eq, Hash, PartialEq, Serialize, Type)]
#[serde(transparent)]
pub struct OperationId(pub String);

macro_rules! catalog_enum {
    ($name:ident { $($variant:ident => $wire:literal),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, Type)]
        pub enum $name {
            $(#[serde(rename = $wire)] $variant),+
        }
    };
}

catalog_enum!(CapabilityFamily {
    Auth => "PK-AUTH", Account => "PK-ACCOUNT", Drive => "PK-DRIVE",
    Trash => "PK-TRASH", Search => "PK-SEARCH", Download => "PK-DOWN",
    Upload => "PK-UP", Share => "PK-SHARE", Cloud => "PK-CLOUD",
    Archive => "PK-ARCHIVE", Tar => "PK-TAR", Media => "PK-MEDIA", Desktop => "PK-DESKTOP",
});
catalog_enum!(Surface {
    Http => "HTTP", Cli => "CLI", Webdav => "WEBDAV", Local => "LOCAL", Undecided => "UNDECIDED",
});
catalog_enum!(EvidenceLevel {
    PublicDoc => "PUBLIC_DOC", SourceCandidate => "SOURCE_CANDIDATE",
    FixtureTested => "FIXTURE_TESTED", LiveObserved => "LIVE_OBSERVED",
    LiveReproduced => "LIVE_REPRODUCED",
});
catalog_enum!(Status {
    NotRun => "NOT_RUN", Confirmed => "CONFIRMED", NotAvailable => "NOT_AVAILABLE",
    Blocked => "BLOCKED", ShapeMismatch => "SHAPE_MISMATCH",
});
catalog_enum!(Module {
    M1 => "M1", M2 => "M2", M3 => "M3", M4 => "M4", M5 => "M5", M6 => "M6",
    M5c => "M5c", M7 => "M7", M8 => "M8", CldPv => "CLD-PV",
});

#[derive(Clone, Debug, Deserialize, Serialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CatalogOperation {
    pub operation_id: OperationId,
    pub capability_family: CapabilityFamily,
    pub surface: Surface,
    pub evidence_level: EvidenceLevel,
    pub status: Status,
    pub implemented_in_module: Module,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CapabilityCatalog {
    pub schema_version: u32,
    pub operations: Vec<CatalogOperation>,
}
