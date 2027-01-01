//! Compare editor-known inputs only. The saved file never supplies a path.
//! This is a conservative disk report, not authorization to reuse a prompt.
use super::*;
use std::collections::BTreeMap;

const PROFILE: &str = ".qt/novelist/writer-style.json";
const STRUCTURE: &str = "story/structure.json";
const ROUTES: &str = ".qt/reading-routes.json";
const THREADS: &str = crate::reader::threads::FILE;
const LIMIT: usize = 128 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Inputs {
    task: Task,
    document: String,
    files: BTreeMap<String, Option<String>>,
    partial: bool,
    route: bool,
    bible: bool,
    style: bool,
}

fn valid_hash(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn identity(root: &Path, path: &Path) -> Result<String> {
    stamp((root, path))
}

fn revision(root: &Path, path: &Path, budget: &mut usize) -> Result<Option<String>> {
    ensure!(*budget > 0, "Input scan limit reached.");
    let Some(text) = read(root, path)? else {
        return Ok(None);
    };
    *budget = budget.saturating_sub(text.len());
    Ok(Some(digest(&text)))
}

impl Inputs {
    pub(super) fn capture(root: &Path, shown: &Preview) -> Result<Self> {
        let req = &shown.request;
        let mut paths = shown.dependencies.clone();
        paths.insert(req.path.clone());
        // A previous non-match can enter an exact search after editing.
        if !req.options.has_route() && read(root, Path::new("novel.json"))?.is_some() {
            let book = Book::load(root)?;
            if let Some(i) = book.scenes.iter().position(|s| s.path() == req.path) {
                paths.insert(STRUCTURE.into());
                if !req.options.query.trim().is_empty()
                    || shown.library_revision.is_some()
                    || req.options.facts
                {
                    paths.extend(book.scenes[..i].iter().map(|s| s.path()));
                }
            }
        }
        let mut budget = LIMIT;
        let mut files = BTreeMap::new();
        let mut partial = false;
        for path in paths {
            if files.len() >= 3072 || budget == 0 {
                partial = true;
                break;
            }
            match revision(root, &path, &mut budget) {
                Ok(value) => {
                    files.insert(identity(root, &path)?, value);
                }
                Err(_) => partial = true,
            }
        }
        Ok(Self {
            task: req.options.task,
            route: req.options.has_route(),
            bible: req.options.has_route()
                && (req.options.facts
                    || req.options.task == Task::Plan
                    || matches!(req.options.audience, Audience::Character(_))),
            style: req.options.style,
            document: identity(root, &req.path)?,
            files,
            partial,
        })
    }
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub struct PreviewAccess {
    pub routes: bool,
    pub threads: bool,
    pub style: bool,
}
#[derive(Debug)]
pub struct TaskImpact {
    pub document: Option<PathBuf>,
    pub task: Task,
    pub id: String,
    pub changed: Vec<PathBuf>,
    pub unavailable: usize,
}
#[derive(Default, Debug)]
pub struct PreviewReport {
    pub tasks: Vec<TaskImpact>,
    pub legacy: usize,
    pub invalid: usize,
    pub restricted: usize,
    pub limited: bool,
}

pub fn preview_report(
    root: &Path,
    markdown: &[PathBuf],
    access: PreviewAccess,
) -> Result<PreviewReport> {
    // This scan describes files as encountered. Never hold a manuscript
    // lock across the project walk. Reopen separately under the lock.

    let mut report = PreviewReport::default();
    let dir = root.join(DIR);
    crate::book::ensure_no_symlink_components(&dir)?;
    let entries = match fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(report),
        Err(e) => return Err(e.into()),
    };
    let mut known = BTreeMap::new();
    let mut add = |path: &Path| -> Result<()> {
        known.insert(identity(root, path)?, path.to_owned());
        Ok(())
    };
    for path in markdown {
        if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("md") || e.eq_ignore_ascii_case("markdown"))
            && path
                .components()
                .all(|c| matches!(c, std::path::Component::Normal(_)))
        {
            add(path)?;
        }
    }
    for name in [
        "novel.json",
        "style.md",
        "story/notes.json",
        crate::story_ledger::FILE,
        ".qt/novelist/story-memory-library.json",
        STRUCTURE,
    ] {
        add(Path::new(name))?;
    }
    if access.routes {
        add(Path::new(ROUTES))?;
    }
    if access.routes && access.threads {
        add(Path::new(THREADS))?;
    }
    if access.style {
        add(Path::new(PROFILE))?;
    }
    let routes = identity(root, Path::new(ROUTES))?;
    let threads = identity(root, Path::new(THREADS))?;
    let notebook = identity(root, Path::new("story/notes.json"))?;
    let profile = identity(root, Path::new(PROFILE))?;
    let mut budget = LIMIT;
    let mut index_budget = 16 * 1024 * 1024u64;
    let mut cache = BTreeMap::new();
    for (n, entry) in entries.enumerate() {
        if n >= 512 {
            report.limited = true;
            break;
        }
        let Ok(entry) = entry else {
            report.invalid += 1;
            continue;
        };
        let name = entry.file_name();
        let Some(slot) = name
            .to_str()
            .and_then(|s| s.strip_suffix(".json"))
            .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        else {
            continue;
        };
        let Ok(meta) = fs::symlink_metadata(entry.path()) else {
            report.invalid += 1;
            continue;
        };
        if !meta.is_file() || meta.len() > MAX_RECORD as u64 {
            report.invalid += 1;
            continue;
        }
        if meta.len() > index_budget {
            report.limited = true;
            break;
        }
        index_budget -= meta.len();
        let Ok(record) = load(root, &Path::new(DIR).join(&name), slot) else {
            report.invalid += 1;
            continue;
        };
        let Some(inputs) = record.inputs else {
            report.legacy += 1;
            continue;
        };
        if (inputs.route && !access.routes)
            || (inputs.bible && !access.threads)
            || (inputs.style && !access.style)
            || (inputs.files.contains_key(&routes)
                && (!access.routes
                    || (!access.threads
                        && (inputs.files.contains_key(&threads)
                            || inputs.files.contains_key(&notebook)))))
            || (inputs.files.contains_key(&profile) && !access.style)
        {
            report.restricted += 1;
            continue;
        }
        if inputs
            .files
            .iter()
            .any(|(k, v)| !valid_hash(k) || v.as_ref().is_some_and(|h| !valid_hash(h)))
            || !valid_hash(&inputs.document)
            || inputs.files.len() > 3072
            || (!inputs.partial && !inputs.files.contains_key(&inputs.document))
        {
            report.invalid += 1;
            continue;
        }
        let mut impact = TaskImpact {
            document: known
                .get(&inputs.document)
                .filter(|p| {
                    p.extension().is_some_and(|e| {
                        e.eq_ignore_ascii_case("md") || e.eq_ignore_ascii_case("markdown")
                    })
                })
                .cloned(),
            id: slot[..8].to_owned(),
            task: inputs.task,
            changed: vec![],
            unavailable: usize::from(inputs.partial),
        };
        for (key, expected) in inputs.files {
            let Some(path) = known.get(&key) else {
                impact.unavailable += 1;
                continue;
            };
            let current = cache
                .entry(key)
                .or_insert_with(|| revision(root, path, &mut budget).ok());
            match current {
                None => impact.unavailable += 1,
                Some(value) if *value != expected => impact.changed.push(path.clone()),
                _ => {}
            }
        }
        report.tasks.push(impact);
    }
    report.tasks.sort_by_key(|t| {
        (
            t.changed.is_empty(),
            t.unavailable == 0,
            t.document.clone(),
            t.id.clone(),
        )
    });
    Ok(report)
}
