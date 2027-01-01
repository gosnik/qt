//! Local @ mentions use the same confined, ignore-aware file inventory as Quick Open.
use super::CompletionItem;

const DELIMITERS: &[char] = &[' ', '\t', '"', '\'', '='];
fn is_delimiter(c: char) -> bool {
    DELIMITERS.contains(&c)
}

fn token_start(text: &str, index: usize) -> bool {
    index == 0 || text[..index].chars().next_back().is_some_and(is_delimiter)
}

/// Start of an unclosed `"` in `text` (archived `find_unclosed_quote_start`).
fn unclosed_quote_start(text: &str) -> Option<usize> {
    let mut start = None;
    for (i, c) in text.char_indices() {
        if c == '"' {
            start = match start {
                None => Some(i),
                Some(_) => None,
            };
        }
    }
    start
}

/// The `@…` token ending at the end of `before` (archived `extract_at_prefix`).
/// Returns the offset of `@` and whether the path is quoted.
fn at_prefix(before: &str) -> Option<(usize, bool)> {
    if let Some(quote) = unclosed_quote_start(before)
        && quote > 0
        && before[..quote].ends_with('@')
        && token_start(before, quote - 1)
    {
        return Some((quote - 1, true));
    }
    let start = before
        .char_indices()
        .rev()
        .find(|(_, c)| is_delimiter(*c) || *c == '\n')
        .map(|(i, c)| i + c.len_utf8())
        .unwrap_or(0);
    before[start..].starts_with('@').then_some((start, false))
}

fn completion_value(path: &str, quoted: bool) -> String {
    if quoted || path.contains(' ') {
        format!("@\"{path}\"")
    } else {
        format!("@{path}")
    }
}

fn fuzzy_gaps(query: &str, text: &str) -> Option<usize> {
    let mut gaps = 0;
    let mut chars = text.chars();
    let mut started = false;
    for q in query.chars().filter(|c| !c.is_whitespace()) {
        loop {
            let c = chars.next()?;
            if c == q {
                started = true;
                break;
            }
            if started {
                gaps += 1;
            }
        }
    }
    Some(gaps)
}

/// Archived `score_file_entry`: exact name 100, name prefix 80, name
/// substring 50, path substring 30, fuzzy path match up to 25; directories
/// get +10. A score of 0 drops the entry.
fn score_entry(display_path: &str, query: &str, directory: bool) -> i32 {
    if query.is_empty() {
        return if directory { 11 } else { 1 };
    }
    let query = query.to_lowercase();
    let path = display_path.to_lowercase();
    let name = path.rsplit('/').next().unwrap_or(&path);
    let mut score = if name == query {
        100
    } else if name.starts_with(&query) {
        80
    } else if name.contains(&query) {
        50
    } else if path.contains(&query) {
        30
    } else {
        match fuzzy_gaps(&query, &path) {
            Some(gaps) => (25 - gaps.min(24) as i32).max(1),
            None => 0,
        }
    };
    if directory && score > 0 {
        score += 10;
    }
    score
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Mention {
    start: usize,
    end: usize,
    quoted: bool,
    query: String,
}

impl Mention {
    pub(super) fn at(draft: &str, caret: usize) -> Option<Self> {
        let end = draft
            .char_indices()
            .nth(caret)
            .map_or(draft.len(), |(i, _)| i);
        let line = draft[..end].rsplit('\n').next()?;
        let (at, quoted) = at_prefix(line)?;
        let start = end - line.len() + at;
        Some(Self {
            start,
            end,
            quoted,
            query: draft[start + 1 + usize::from(quoted)..end].replace('\\', "/"),
        })
    }

    pub(super) fn suggestions(&self, files: &[std::path::PathBuf]) -> Vec<CompletionItem> {
        let (base, tail) = self
            .query
            .rsplit_once('/')
            .map_or(("", self.query.as_str()), |(p, t)| (p, t));
        let mut scored = std::collections::BTreeSet::new();
        for file in files {
            let Some(raw) = file.to_str() else { continue };
            if raw.contains(['"', '\n', '\r']) {
                continue;
            }
            let display = raw.replace(std::path::MAIN_SEPARATOR, "/");
            let Some(rest) = display.strip_prefix(base.trim_start_matches("./")) else {
                continue;
            };
            let rest = if base.is_empty() || base == "." {
                display.as_str()
            } else if let Some(path) = rest.strip_prefix('/') {
                path
            } else {
                continue;
            };
            for (name, dir) in [
                (rest, false),
                (rest.split('/').next().unwrap_or_default(), true),
            ] {
                if dir && !rest.contains('/') {
                    continue;
                }
                let score = score_entry(name, tail, dir);
                if score > 0 {
                    let mut path = if base.is_empty() {
                        name.to_owned()
                    } else {
                        format!("{base}/{name}")
                    };
                    if dir {
                        path.push('/');
                    }
                    scored.insert((-score, !dir, path));
                }
            }
        }
        scored
            .into_iter()
            .take(50)
            .map(|(_, _, path)| CompletionItem {
                value: completion_value(&path, self.quoted),
                label: path,
                description: None,
            })
            .collect()
    }

    pub(super) fn apply(&self, draft: &mut String, value: &str) -> usize {
        let dir = value.trim_end_matches('"').ends_with('/');
        let quoted = value.ends_with('"');
        let close = usize::from(self.quoted && quoted && draft[self.end..].starts_with('"'));
        let suffix = if dir || draft[self.end + close..].starts_with(char::is_whitespace) {
            ""
        } else {
            " "
        };
        let caret = draft[..self.start].chars().count() + value.chars().count() + suffix.len()
            - usize::from(quoted && dir);
        draft.replace_range(self.start..self.end + close, &format!("{value}{suffix}"));
        caret
    }

    pub(super) fn exact(&self, draft: &str, item: &CompletionItem) -> bool {
        item.value == draft[self.start..self.end]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quoted_path_keeps_unicode_prefix_suffix_and_directory_continuation() {
        let mut text = "Zoë\nSee @\"my\" tonight".to_owned();
        let files = ["my folder/café.md".into(), "other.txt".into()];
        let m = Mention::at(&text, 12).unwrap();
        let next = m.apply(&mut text, &m.suggestions(&files)[0].value);
        assert_eq!(text, "Zoë\nSee @\"my folder/\" tonight");
        let next = Mention::at(&text, next).unwrap();
        next.apply(&mut text, &next.suggestions(&files)[0].value);
        assert_eq!(text, "Zoë\nSee @\"my folder/café.md\" tonight");
        assert!(Mention::at("name@example.org", 16).is_none());
    }
}
