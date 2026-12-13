//! A workspace-local index. No unpublished text is copied to an external
//! service or to a database. Each scene can be replaced independently.
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use crate::Scene;

#[derive(Default, Clone)]
pub struct ManuscriptIndex(Arc<Mutex<HashMap<PathBuf, Arc<IndexedScene>>>>);

struct IndexedScene {
    original: String,
    folded: Vec<String>,
    postings: HashMap<[u8; 3], Vec<usize>>,
}

impl IndexedScene {
    fn new(original: String) -> Self {
        let folded = original.lines().map(str::to_lowercase).collect::<Vec<_>>();
        let mut postings = HashMap::<[u8; 3], Vec<usize>>::new();
        for (i, line) in folded.iter().enumerate() {
            for &trigram in line.as_bytes().array_windows::<3>() {
                let rows = postings.entry(trigram).or_default();
                if rows.last() != Some(&i) {
                    rows.push(i);
                }
            }
        }
        Self {
            original,
            folded,
            postings,
        }
    }

    fn matches(&self, query: &str) -> Vec<usize> {
        let mut candidates: Option<&[usize]> = None;
        for gram in query.as_bytes().array_windows::<3>() {
            let Some(rows) = self.postings.get(gram) else {
                return vec![];
            };
            if candidates.is_none_or(|prev| rows.len() < prev.len()) {
                candidates = Some(rows);
            }
        }
        match candidates {
            Some(rows) => rows
                .iter()
                .copied()
                .filter(|&i| self.folded[i].contains(query))
                .collect(),
            None => self
                .folded
                .iter()
                .enumerate()
                .filter_map(|(i, s)| s.contains(query).then_some(i))
                .collect(),
        }
    }
}

impl ManuscriptIndex {
    fn scene(&self, root: &Path, scene: &Scene) -> anyhow::Result<Arc<IndexedScene>> {
        let path = root.join(scene.path());
        // Compare bytes rather than timestamps. An external editor or a restore
        // can replace a scene without changing its size or modification time.
        let original = scene.read(root)?;
        if let Some(entry) = self.0.lock().unwrap_or_else(|e| e.into_inner()).get(&path)
            && entry.original == original
        {
            return Ok(entry.clone());
        }
        let entry = Arc::new(IndexedScene::new(original));
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(path, entry.clone());
        Ok(entry)
    }

    pub(crate) fn search(
        &self,
        root: &Path,
        scenes: &[&Scene],
        query: &str,
    ) -> anyhow::Result<Vec<String>> {
        let mut results = Vec::new();
        for scene in scenes {
            let entry = self.scene(root, scene)?;
            let hits = entry.matches(query);
            if hits.is_empty() {
                continue;
            }
            let mut lines = entry.original.lines().enumerate();
            for index in hits {
                if let Some((_, line)) = lines.find(|(i, _)| *i == index) {
                    results.push(format!(
                        "{}:{} · {} — {}",
                        scene.path().display(),
                        index + 1,
                        scene.title,
                        line.trim()
                    ));
                }
            }
        }
        Ok(results)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Book;
    #[test]
    fn edits_and_cutoffs_invalidate_search_hits() -> anyhow::Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let mut book = Book::create(root, "Book")?;
        book.add_scene(root, "Tomorrow")?;
        let first = &book.scenes[0];
        let second = &book.scenes[1];
        std::fs::write(root.join(first.path()), "Frost\nÉlan")?;
        std::fs::write(root.join(second.path()), "Élan tomorrow")?;
        let index = ManuscriptIndex::default();
        assert_eq!(index.search(root, &[first, second], "élan")?.len(), 2);
        assert_eq!(index.search(root, &[first], "élan")?.len(), 1);
        std::fs::write(root.join(first.path()), "Frost\nélie")?;
        assert!(index.search(root, &[first], "élan")?.is_empty());
        assert!(index.search(root, &[first], "é")?[0].contains(":2"));
        Ok(())
    }
}
