//! An explicitly granted, bounded projection of the active host document.
//! Paths, anchors and source contents never cross the package boundary.
use super::*;
use qt_core::documents::NavigationPage;
use std::sync::atomic::AtomicBool;

impl Manager {
    pub fn navigation_page(
        &self,
        project: &Path,
        binding: &UiBinding,
        page: &NavigationPage,
        cancelled: &AtomicBool,
    ) -> Result<(Vec<usize>, UiLease)> {
        ensure!(
            !cancelled.load(std::sync::atomic::Ordering::Acquire),
            "Document navigation cancelled"
        );
        let lease = self.lease_ui(project, binding, ActionKind::Outline)?;
        ensure!(
            binding.navigation_owner().is_some(),
            "Document navigation is not granted"
        );
        ensure!(
            page.rows.len() <= NavigationPage::LIMIT,
            "Navigation page too large"
        );
        for row in &page.rows {
            let n = row.label.chars().count();
            ensure!(
                n <= 256 || (n == 257 && row.label.ends_with('…')),
                "Navigation label too long"
            );
        }
        let state: Selection = read(&binding.selection)?;
        let pins: Vec<_> = state.active.values().cloned().collect();
        let lock = script_lock(
            &binding.selection,
            state.generation,
            &pins,
            &binding.owner.id,
        )?;
        let package = self.open(&binding.owner.digest)?;
        let entry = package
            .manifest()
            .plugin
            .entry
            .as_deref()
            .context("Missing package entry")?;
        let (source, modules) = verified_scripts(&package, entry)?;
        let labels: Vec<_> = page.rows.iter().map(|row| &row.label).collect();
        let value = script::call(
            &source,
            &modules,
            &lock,
            &binding.owner.grants,
            "navigation_page",
            &serde_json::json!({"labels": labels}),
            cancelled,
        )
        .map_err(|_| anyhow::anyhow!("Document navigation script failed"))?;
        ensure!(
            !cancelled.load(std::sync::atomic::Ordering::Acquire),
            "Document navigation cancelled"
        );
        let indices = value
            .as_array()
            .context("Invalid document navigation result")?;
        ensure!(
            indices.len() <= page.rows.len(),
            "Invalid document navigation result"
        );
        let mut seen = BTreeSet::new();
        let mut result = Vec::with_capacity(indices.len());
        for item in indices {
            let index = item
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .context("Invalid document navigation result")?;
            ensure!(
                index < page.rows.len() && seen.insert(index),
                "Invalid document navigation result"
            );
            result.push(index);
        }
        Ok((result, lease))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use qt_core::{
        documents::{Documents, NavigationRow},
        editor_files::EditorFile,
    };
    use std::sync::atomic::AtomicBool;

    fn package(root: &Path, grants: &[&str], include_outline: bool) -> Result<Vec<u8>> {
        fs::create_dir_all(root)?;
        let permissions = grants
            .iter()
            .map(|g| format!("\"{g}\""))
            .collect::<Vec<_>>()
            .join(", ");
        let outline = if include_outline {
            r#", sdk::surface("test.navigation.outline", "Outline", "outline")"#
        } else {
            ""
        };
        let actions = if include_outline {
            r#"sdk::action("test.navigation.show", "Outline", "outline")"#
        } else {
            ""
        };
        let views = if include_outline {
            r#", "test.navigation.outline""#
        } else {
            ""
        };
        let commands = if include_outline {
            r#""test.navigation.show""#
        } else {
            ""
        };
        fs::write(
            root.join("plugin.toml"),
            format!(
                r#"manifest_version = 1
[plugin]
id = "test.navigation"
name = "Navigation fixture"
version = "1.0.0"
sdk = ">=1.0.0, <2.0.0"
entry = "init.rhai"
[permissions]
request = [{permissions}]
[exports]
views = ["test.navigation.manuscript"{views}]
commands = [{commands}]
"#
            ),
        )?;
        fs::write(
            root.join("init.rhai"),
            format!(
                r#"fn activate() {{ #{{
            surfaces: [sdk::surface("test.navigation.manuscript", "Manuscript", "manuscript"){outline}],
            actions: [{actions}]
        }} }}
        fn navigation_page(input) {{
            if input.len() != 1 || !input.contains("labels") {{ throw "unexpected private input"; }}
            if input.labels[0] == "duplicate" {{ return [0, 0]; }}
            if input.labels[0] == "outside" {{ return [9]; }}
            if input.labels[0] == "fraction" {{ return [0.5]; }}
            if input.labels[0] == "error" {{ throw "secret-error-detail"; }}
            [1, 0]
        }}"#
            ),
        )?;
        pack::pack(root)
    }

    #[test]
    fn navigation_requires_grant_and_outline_and_validates_results() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let home = AgentHome::new(tmp.path().join("home"));
        let manager = Manager::new(&home);
        let other = Manager::new(&home);
        let project = tmp.path().join("project");
        fs::create_dir(&project)?;
        let bytes = package(
            &tmp.path().join("package"),
            &["manuscript.ui", "document.navigation"],
            true,
        )?;
        let hash = manager.install_pinned(&bytes, &digest(&bytes))?;
        manager.enable(&hash, true)?;
        let workbench = manager.activate(
            &project,
            &hash,
            BTreeSet::from(["manuscript.ui".into(), "document.navigation".into()]),
        )?;
        let binding = workbench.ui_binding().context("Missing UI binding")?;
        assert_eq!(binding.navigation_owner(), Some("test.navigation"));
        let mut docs = Documents::new(&project);
        let doc = docs.open(EditorFile {
            path: "secret.md".into(),
            contents: "private prose".into(),
        });
        let mut page =
            NavigationPage::read(doc.version(), &["first", "second"], 0, 2, |s| (s, [0, 1]));
        let (rows, lease) =
            manager.navigation_page(&project, &binding, &page, &AtomicBool::new(false))?;
        assert_eq!(rows, [1, 0]);
        assert!(other.enable(&hash, false).is_err());
        drop(lease);
        for bad in ["duplicate", "outside", "fraction", "error"] {
            page.rows[0].label = bad.into();
            let error = manager
                .navigation_page(&project, &binding, &page, &AtomicBool::new(false))
                .err()
                .context("expected refusal")?;
            assert!(!format!("{error:#}").contains("secret-error-detail"));
        }
        page.rows[0].label = "x".repeat(257);
        assert!(
            manager
                .navigation_page(&project, &binding, &page, &AtomicBool::new(false))
                .is_err()
        );
        page.rows = (0..129)
            .map(|_| NavigationRow::new(doc.version(), "a", [0, 1]))
            .collect();
        assert!(
            manager
                .navigation_page(&project, &binding, &page, &AtomicBool::new(false))
                .is_err()
        );
        // A well-formed page would otherwise still work. Check cancellation
        // and live revocation independently of invalid-input handling.
        page.rows.truncate(2);
        assert!(
            manager
                .navigation_page(&project, &binding, &page, &AtomicBool::new(true))
                .is_err()
        );
        let (valid, lease) =
            manager.navigation_page(&project, &binding, &page, &AtomicBool::new(false))?;
        assert_eq!(valid, [1, 0]);
        drop(lease);
        other.enable(&hash, false)?;
        assert!(
            manager
                .navigation_page(&project, &binding, &page, &AtomicBool::new(false))
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn legacy_outline_does_not_implicitly_grant_navigation() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let manager = Manager::new(&AgentHome::new(tmp.path().join("home")));
        let project = tmp.path().join("project");
        fs::create_dir(&project)?;
        let bytes = package(&tmp.path().join("package"), &["manuscript.ui"], true)?;
        let hash = manager.install_pinned(&bytes, &digest(&bytes))?;
        manager.enable(&hash, true)?;
        let workbench =
            manager.activate(&project, &hash, BTreeSet::from(["manuscript.ui".into()]))?;
        let binding = workbench.ui_binding().context("Missing UI binding")?;
        assert!(binding.navigation_owner().is_none());
        let mut docs = Documents::new(&project);
        let doc = docs.open(EditorFile {
            path: "draft.md".into(),
            contents: "text".into(),
        });
        let page = NavigationPage::read(doc.version(), &["first", "second"], 0, 2, |s| (s, [0, 1]));
        assert!(
            manager
                .navigation_page(&project, &binding, &page, &AtomicBool::new(false))
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn fixture_navigation_handles_a_full_page() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let manager = Manager::new(&AgentHome::new(tmp.path().join("home")));
        let project = tmp.path().join("project");
        fs::create_dir(&project)?;
        let package_root = tmp.path().join("package");
        let grants = ["manuscript.ui", "document.navigation"];
        package(&package_root, &grants, true)?;
        let entry = package_root.join("init.rhai");
        let original = fs::read_to_string(&entry)?;
        let activation = original
            .split("fn navigation_page")
            .next()
            .context("Missing fixture handler")?;
        fs::write(
            entry,
            format!(
                "{activation}\n{}",
                include_str!("../../../../sdk/fixtures/navigation-page.rhai")
            ),
        )?;
        let bytes = pack::pack(&package_root)?;
        let hash = manager.install_pinned(&bytes, &digest(&bytes))?;
        manager.enable(&hash, true)?;
        let wb = manager.activate(
            &project,
            &hash,
            grants.iter().map(|v| (*v).into()).collect(),
        )?;
        let binding = wb.ui_binding().context("Missing UI binding")?;
        let mut docs = Documents::new(&project);
        let doc = docs.open(EditorFile {
            path: "draft.md".into(),
            contents: "text".into(),
        });
        let labels: Vec<_> = (0..128).map(|id| format!("Chapter {id}")).collect();
        let page = NavigationPage::read(doc.version(), &labels, 0, 128, |s| (s, [0, 1]));
        let (result, _lease) =
            manager.navigation_page(&project, &binding, &page, &AtomicBool::new(false))?;
        assert_eq!(result, (0..128).rev().collect::<Vec<_>>());
        Ok(())
    }

    #[test]
    fn navigation_cannot_be_granted_without_manuscript_outline() -> Result<()> {
        for (grants, outline) in [
            (vec!["document.navigation"], true),
            (vec!["manuscript.ui", "document.navigation"], false),
        ] {
            let tmp = tempfile::tempdir()?;
            let manager = Manager::new(&AgentHome::new(tmp.path().join("home")));
            let project = tmp.path().join("project");
            fs::create_dir(&project)?;
            let bytes = package(&tmp.path().join("package"), &grants, outline)?;
            let hash = manager.install_pinned(&bytes, &digest(&bytes))?;
            manager.enable(&hash, true)?;
            assert!(
                manager
                    .activate(
                        &project,
                        &hash,
                        grants.iter().map(|v| (*v).into()).collect()
                    )
                    .is_err()
            );
        }
        Ok(())
    }
}
