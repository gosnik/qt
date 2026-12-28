//! A manuscript can be an ordered view of files already owned by the project.
use super::*;
use anyhow::ensure;

pub(super) fn validate_path(path: &Path) -> Result<()> {
    let text = path.to_str().context("Scene paths must be UTF-8")?;
    #[cfg(windows)]
    let text = text.replace('\\', "/");
    ensure!(
        !path.is_absolute()
            && !text.contains([':', '\\'])
            && text.split('/').all(|part| !matches!(part, "" | "." | ".."))
            && !matches!(
                text.split('/')
                    .next()
                    .unwrap_or_default()
                    .to_ascii_lowercase()
                    .as_str(),
                ".qt" | ".git" | ".pi"
            )
            && path.extension().is_some_and(
                |ext| ext.eq_ignore_ascii_case("md") || ext.eq_ignore_ascii_case("markdown")
            ),
        "Expected a project-relative Markdown file: {}",
        path.display()
    );
    Ok(())
}

impl Book {
    /// Initialize the current folder only on an explicit manuscript action.
    /// Leave unrelated files and existing author resources in place.
    pub fn start_project(root: &Path, first: Option<(PathBuf, String, String)>) -> Result<Self> {
        let manifest = root.join(NOVEL_FILE);
        ensure_no_symlink_components(&manifest)?;
        ensure!(
            !manifest.try_exists()?,
            "A novel.json already exists. Reopen this project to load it."
        );
        let mut book = Self {
            project: true,
            title: root
                .file_name()
                .and_then(|name| name.to_str())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or("Manuscript")
                .to_owned(),
            ..Self::default()
        };
        if let Some((file, title, chapter)) = first {
            book.link_scene(root, file, &title, &chapter)?;
        }
        book.validate()?;
        // Only seed files required by the editor. Missing folders are created
        // lazily by their respective tools, including manuscript/ for new scenes.
        let resources = [
            ("style.md", "# Style guide\n\n".to_owned()),
            ("story/notes.json", crate::starter_notes()),
        ];
        for (name, _) in &resources {
            let path = root.join(name);
            ensure_no_symlink_components(&path)?;
            if path.try_exists()? {
                ensure!(path.is_file(), "{} must be a regular file", path.display());
            }
        }
        for (name, contents) in resources {
            let path = root.join(name);
            if !path.try_exists()? {
                write_new(&path, contents.as_bytes())?;
            }
        }
        write_new(&manifest, &serde_json::to_vec_pretty(&book)?)?;
        Ok(book)
    }

    /// Existing projects install the writing commands on demand, preserving
    /// any custom templates with the same names.
    pub fn install_prompts(root: &Path) -> Result<()> {
        for (name, prompt) in crate::MODES {
            validate_id(name)?;
            let path = root.join(".pi/prompts").join(format!("{name}.md"));
            ensure_no_symlink_components(&path)?;
            if !path.try_exists()? {
                write_new(&path, format!("{prompt}\n\n$@\n").as_bytes())?;
            }
        }
        Ok(())
    }

    pub fn link_scene(
        &mut self,
        root: &Path,
        file: PathBuf,
        title: &str,
        chapter: &str,
    ) -> Result<()> {
        let title = title.trim();
        ensure!(!title.is_empty(), "Enter a scene title");
        #[cfg(windows)]
        let file = PathBuf::from(
            file.to_str()
                .context("Scene paths must be UTF-8")?
                .replace('\\', "/"),
        );
        validate_path(&file)?;
        ensure!(
            !self.scenes.iter().any(|scene| scene.path() == file),
            "This file is already a scene"
        );
        let scene = Scene {
            file: Some(file),
            id: next_scene_id(root, &self.scenes)?,
            chapter: chapter.trim().to_owned(),
            title: title.to_owned(),
            status: "Draft".into(),
            ..Scene::default()
        };
        scene.read(root)?;
        self.insert_in_chapter(scene);
        Ok(())
    }

    fn insert_in_chapter(&mut self, scene: Scene) {
        let at = self
            .scenes
            .iter()
            .rposition(|s| s.chapter == scene.chapter)
            .map_or(self.scenes.len(), |i| i + 1);
        self.scenes.insert(at, scene);
    }

    /// Move the entire chapter to the target position without reordering its scenes.
    pub fn move_chapter(&mut self, source: &str, target: &str) -> Result<()> {
        let mut order = Vec::new();
        for scene in &self.scenes {
            if !order.contains(&scene.chapter) {
                order.push(scene.chapter.clone());
            }
        }
        let from = order
            .iter()
            .position(|name| name == source)
            .context("Chapter no longer exists")?;
        let to = order
            .iter()
            .position(|name| name == target)
            .context("Chapter no longer exists")?;
        let moved = order.remove(from);
        order.insert(to, moved);
        let ranks: BTreeMap<_, _> = order
            .into_iter()
            .enumerate()
            .map(|(i, name)| (name, i))
            .collect();
        self.scenes.sort_by_key(|scene| ranks[&scene.chapter]);
        Ok(())
    }

    pub fn assign_chapter(&mut self, id: &str, chapter: &str) -> Result<()> {
        let index = self
            .scenes
            .iter()
            .position(|s| s.id == id)
            .context("Scene no longer exists")?;
        if self.scenes[index].chapter != chapter.trim() {
            let mut scene = self.scenes.remove(index);
            scene.chapter = chapter.trim().to_owned();
            self.insert_in_chapter(scene);
        }
        Ok(())
    }
}

fn write_new(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path.parent().context("Missing project directory")?;
    fs::create_dir_all(parent)?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    temp.persist_noclobber(path).map_err(|err| err.error)?;
    sync_directory(parent)
}
