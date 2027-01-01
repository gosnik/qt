//! Portable, project-local fiction authoring.
mod book;
mod index;
pub use index::ManuscriptIndex;
pub mod outline;
mod package;
pub mod page;
pub use package::*;
mod publish;
mod reader;
pub use reader::*;
pub mod sugarcube;
mod twine;
pub use twine::{
    archive::{ArchiveEntry, TwineArchive},
    arrange::PassageEdit,
    harlowe::HarloweReference,
    import_twine,
    playable::HarloweReview,
    recovery::{
        TwineDraft, TwineRecovery, TwineRouteClaim, TwineRouteEvidence, TwineRouteMemory,
        TwineRoutePin, TwineRouteRecord,
    },
    reimport::{TwineReimport, TwineResolution},
    source::{TwineFormat, TwinePassage, TwineSource},
    theme::SugarCubeTheme,
};
mod story;
mod structure;
pub use structure::{
    Choice, ChoiceRules, CounterRule, Diagnostic as BranchDiagnostic, RouteEffect, StoryStructure,
    Storylet, StructureSnapshot,
};

pub use book::*;
pub use publish::compile;
pub use story::*;

mod workshop;
pub use workshop::*;

pub mod memory_library;
pub mod story_context;
pub mod story_ledger;
pub mod writer_profile;

mod writer_metrics;
pub use writer_metrics::*;
