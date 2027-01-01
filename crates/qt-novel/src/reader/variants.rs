//! Authoring uses two actual arrivals. Only the approved prose and its flag
//! belong in the reader projection. Routes and review copies stay in memory.
use super::*;
use crate::{
    structure::{RouteState, validate_identifier},
    writer_profile::digest,
};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProseVariant {
    pub flag: String,
    pub markdown: String,
}

impl ProseVariant {
    pub fn validate(&self) -> Result<()> {
        validate_identifier(&self.flag, "discovery")?;
        ensure!(
            !self.markdown.trim().is_empty()
                && !self.markdown.contains('\0')
                && self.markdown.len() <= 131072,
            "Use a complete alternate passage up to 128 KiB."
        );
        Ok(())
    }
    fn revision(&self, scene: &str, base: &str, conditions: &str) -> Result<String> {
        Ok(digest(&serde_json::to_string(&(
            "passage-v1",
            scene,
            digest(base),
            conditions,
            self,
        ))?))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApprovedVariant {
    prose: ProseVariant,
    revision: String,
}

impl ApprovedVariant {
    pub fn prose(&self) -> &ProseVariant {
        &self.prose
    }
}

impl StoryStructure {
    pub(crate) fn condition_revision(&self) -> Result<String> {
        if self.variants.is_empty() {
            return Ok(String::new());
        }
        routes::revisions::Revisions::build(self)?.conditions()
    }

    pub(crate) fn approved_variant(
        &self,
        id: &str,
        base: &str,
        conditions: &str,
    ) -> Result<Option<&ProseVariant>> {
        let Some(saved) = self.variants.get(id) else {
            return Ok(None);
        };
        ensure!(
            saved.prose.revision(id, base, conditions)? == saved.revision,
            "Conditional prose in {id} changed. Review both passages again or remove the variant."
        );
        Ok(Some(&saved.prose))
    }
}

/// Opaque review ticket. A caller cannot change either display text or the
/// checkpoint between displaying the pair and committing the approval.
#[derive(Debug, PartialEq, Eq)]
pub struct VariantPreview {
    root: PathBuf,
    graph_revision: String,
    route: ReadingRoute,
    checkpoint: String,
    saved: ReadingRoute,
    current_uses_variant: bool,
    base: String,
    alternate: ProseVariant,
}

impl VariantPreview {
    pub fn passages(&self) -> [(&str, &str); 2] {
        let (a, b) = if self.current_uses_variant {
            (&self.alternate.markdown, &self.base)
        } else {
            (&self.base, &self.alternate.markdown)
        };
        [("Current path", a), (&self.checkpoint, b)]
    }
}

impl Reader {
    pub(super) fn render_visit(&self, scene: &str, state: &RouteState<'_>) -> Result<&str> {
        let base = self.prose.get(scene).context("Missing scene prose")?;
        ensure!(
            !self.stale_variants.contains(scene),
            "Conditional prose in {scene} changed. Review both passages again or remove the variant."
        );
        Ok(self
            .variant(scene)
            .filter(|v| state.flags.contains(v.flag.as_str()))
            .map_or(base, |v| &v.markdown))
    }

    pub fn variant(&self, scene: &str) -> Option<&ProseVariant> {
        Some(self.structure.as_ref()?.variants.get(scene)?.prose())
    }

    pub fn base_markdown(&self, scene: &str) -> Option<&str> {
        self.prose.get(scene).map(String::as_str)
    }

    fn check_variant_snapshot(&self, root: &Path) -> Result<Self> {
        let fresh = Self::read_snapshot(root)?;
        ensure!(
            fresh.book == self.book
                && fresh.structure == self.structure
                && fresh.prose == self.prose,
            "Manuscript changed. Restart preview and review both passages again."
        );
        Ok(fresh)
    }

    pub fn preview_variant(
        &self,
        root: &Path,
        route: &ReadingRoute,
        checkpoint: &str,
        variant: ProseVariant,
    ) -> Result<VariantPreview> {
        Self::with_snapshot_lock(root, || {
            self.check_variant_snapshot(root)?;
            self.pair(root, route, checkpoint, variant)
        })
    }

    fn pair(
        &self,
        root: &Path,
        route: &ReadingRoute,
        checkpoint: &str,
        variant: ProseVariant,
    ) -> Result<VariantPreview> {
        variant.validate()?;
        let graph = self
            .structure
            .as_ref()
            .context("Choose a branching manuscript.")?;
        let saved = ReadingRoute::load_checkpoint(root, checkpoint)?;
        let scene = route.current();
        ensure!(
            saved.current() == scene,
            "Choose a checkpoint that ends at {scene}."
        );
        ensure!(
            route.len_steps() < 4096 && saved.len_steps() < 4096,
            "Use paths up to 4,096 visits."
        );
        routes::convergence::check_work(graph, [route, &saved])?;
        let has_flag = |r: &ReadingRoute| -> Result<bool> {
            Ok(r.replay(self)?.flags.contains(variant.flag.as_str()))
        };
        let current_uses_variant = has_flag(route)?;
        ensure!(
            current_uses_variant != has_flag(&saved)?,
            "Choose two paths where only one has the discovery ‘{}’.",
            variant.flag
        );
        let base = self.prose.get(scene).context("Missing scene prose")?;
        ensure!(
            !base.trim().is_empty() && base.len() <= 131072 && *base != variant.markdown,
            "Use two distinct complete passages up to 128 KiB each."
        );
        Ok(VariantPreview {
            root: root.to_owned(),
            graph_revision: digest(&serde_json::to_string(graph)?),
            route: route.clone(),
            checkpoint: checkpoint.to_owned(),
            saved,
            current_uses_variant,
            base: base.clone(),
            alternate: variant,
        })
    }

    pub fn approve_variant(&self, root: &Path, preview: &VariantPreview) -> Result<Self> {
        ensure!(
            preview.root == root,
            "This preview belongs to a different project."
        );
        crate::with_book_lock(root, |root| {
            let mut fresh = self.check_variant_snapshot(root)?;
            let ticket = fresh.pair(
                root,
                &preview.route,
                &preview.checkpoint,
                preview.alternate.clone(),
            )?;
            ensure!(
                ticket == *preview,
                "The checkpoint changed. Preview both passages again."
            );
            let id = ticket.route.current();
            let conditions = fresh
                .revisions
                .as_ref()
                .context("Missing route revisions")?
                .conditions()?;
            let graph = fresh
                .structure
                .as_mut()
                .context("Missing story structure")?;
            graph.variants.insert(
                id.into(),
                ApprovedVariant {
                    revision: ticket.alternate.revision(id, &ticket.base, &conditions)?,
                    prose: ticket.alternate,
                },
            );
            graph.save(root)?;
            fresh.stale_variants.remove(id);
            Ok(fresh)
        })
    }

    pub fn remove_variant(&self, root: &Path, route: &ReadingRoute) -> Result<Self> {
        crate::with_book_lock(root, |root| {
            let mut fresh = self.check_variant_snapshot(root)?;
            route.validate(&fresh)?;
            let graph = fresh
                .structure
                .as_mut()
                .context("Missing story structure")?;
            ensure!(
                graph.variants.remove(route.current()).is_some(),
                "No variant to remove."
            );
            graph.save(root)?;
            fresh.stale_variants.remove(route.current());
            Ok(fresh)
        })
    }
}
