//! Portable, project-local fiction authoring.
mod book;
mod index;
pub use index::ManuscriptIndex;
mod publish;
mod story;

pub use book::*;
pub use publish::compile;
pub use story::{StoryEntry, report, starter_notes};

mod workshop;
pub use workshop::*;
