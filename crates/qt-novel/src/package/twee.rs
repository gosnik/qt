//! Static Twee source. Only the validated reader projection reaches this adapter.
use super::*;
use std::fmt::Write as _;

/// Caller holds the book lock. A lossy conversion never creates a destination.
pub fn export_twee(root: &Path, story_id: &str, destination: &Path) -> Result<()> {
    let package = package_from_book(root, story_id)?;
    package.validate()?;
    let source = render(&package)?;
    formats::new_edition(destination, "twee", source.as_bytes())
}

// One repeatable UUIDv8 per publishing ID, independent of revisions or local paths.
fn ifid(id: &str) -> String {
    let mut digest = Sha256::digest(format!("qt:novelist:twee:{id}"));
    digest[6] = 0x80 | (digest[6] & 15);
    digest[8] = 0x80 | (digest[8] & 63);
    let hex = format!("{digest:X}");
    format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

fn check_rules(package: &ReaderPackage) -> Result<()> {
    let mut issues = Vec::new();
    if !package.inventory_items.is_empty() {
        issues.push("reader inventory".into());
    }
    for scene in &package.scenes {
        let id = &scene.id;
        if scene.variant.is_some() {
            issues.push(format!("{id}: conditional prose"));
        }
        if package
            .discoveries
            .get(id)
            .is_some_and(|set| !set.is_empty())
        {
            issues.push(format!("{id}: discoveries"));
        }
        let choices = package.choices.get(id).map_or(&[][..], Vec::as_slice);
        if choices.is_empty() != package.endings.contains(id) {
            issues.push(format!(
                "{id}: mark only passages without choices as endings"
            ));
        }
        for (index, choice) in choices.iter().enumerate() {
            // Destructure exhaustively so adding an effect forces an adapter review.
            let crate::ChoiceRules {
                forbids,
                grant,
                remove,
                requires_relationships,
                relationships,
                counter,
            } = &choice.rules;
            let features = [
                (!choice.requires.is_empty(), "required flag"),
                (!forbids.is_empty(), "forbidden flag"),
                (!grant.is_empty(), "grant"),
                (!remove.is_empty(), "remove"),
                (!requires_relationships.is_empty(), "relationship guard"),
                (!relationships.is_empty(), "relationship change"),
                (counter.is_some(), "counter rule"),
            ]
            .into_iter()
            .filter_map(|(present, name)| present.then_some(name))
            .collect::<Vec<_>>();
            if !features.is_empty() {
                issues.push(format!(
                    "{id} choice {}: {}",
                    index + 1,
                    features.join(", ")
                ));
            }
        }
    }
    if !issues.is_empty() {
        let extra = issues.len().saturating_sub(8);
        issues.truncate(8);
        if extra != 0 {
            issues.push(format!("and {extra} more"));
        }
        bail!(
            "Static Twee cannot represent {}. Choose Offline reader to preserve story behavior.",
            issues.join("; ")
        );
    }
    Ok(())
}

fn plain_label(s: &str) -> bool {
    !s.is_empty()
        && s.trim() == s
        && !s.chars().any(char::is_control)
        && !s.contains(['[', ']', '{', '}', '|', '<', '>', '\\'])
        && !s.starts_with("::")
}

fn render(package: &ReaderPackage) -> Result<String> {
    check_rules(package)?;
    let scripting = regex::Regex::new(r"(?i)\([a-z][\w-]*\s*:|\[\[|<|(?m:^\s*::)|\r[^\n]|\x00")?;
    ensure!(
        plain_label(&package.title) && !scripting.is_match(&package.title),
        "Use a plain, single-line story title for Twee or choose Offline reader."
    );
    let mut names = BTreeMap::new();
    let mut used = BTreeSet::new();
    for scene in &package.scenes {
        let title = &scene.title;
        ensure!(
            plain_label(title)
                && !scripting.is_match(title)
                && !matches!(
                    title.as_str(),
                    "StoryTitle"
                        | "StoryData"
                        | "StoryInit"
                        | "StoryInterface"
                        | "StoryStylesheet"
                        | "StoryScript"
                        | "StoryAuthor"
                        | "StoryBanner"
                        | "StoryCaption"
                        | "StoryDisplayTitle"
                        | "StoryMenu"
                        | "StoryShare"
                        | "StorySubtitle"
                        | "PassageHeader"
                        | "PassageFooter"
                        | "PassageReady"
                        | "PassageDone"
                        | "PassageEnd"
                        | "PassageStart"
                        | "Twine.image"
                        | "Twine.audio"
                )
                && used.insert(title),
            "{}: give each passage a unique plain title without Twee syntax or reserved names.",
            scene.id
        );
        ensure!(
            !scripting.is_match(&scene.markdown),
            "{}: prose contains a passage header, link, macro or markup. Choose Offline reader to preserve the text.",
            scene.id
        );
        names.insert(&scene.id, title);
    }
    let data = serde_json::json!({"ifid":ifid(&package.story_id), "start":names[&package.entry]});
    let mut out = format!(":: StoryTitle\n{}\n\n:: StoryData\n{data}\n", package.title);
    for scene in &package.scenes {
        writeln!(out, "\n:: {}\n{}", scene.title, scene.markdown)?;
        for (index, choice) in package
            .choices
            .get(&scene.id)
            .into_iter()
            .flatten()
            .enumerate()
        {
            ensure!(
                plain_label(&choice.label) && !scripting.is_match(&choice.label),
                "{} choice {}: use a single plain label without link delimiters or macros.",
                scene.id,
                index + 1
            );
            writeln!(out, "[[{}->{}]]", choice.label, names[&choice.to])?;
        }
    }
    Ok(out)
}
