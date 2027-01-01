//! Deterministic, local-only measurements for a prose sample.
//!
//! This deliberately describes counts rather than making claims about an
//! author's voice.  The caller keeps the original excerpts; this module only
//! receives text and never reads files or contacts a provider.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// A count and its explicit word denominator.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Frequency {
    pub count: usize,
    pub per_100_words: f64,
    pub denominator_words: usize,
}

/// A supported quotation-mark convention, measured as an estimate.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DialogueEstimate {
    /// Words between matched quotation marks, not a claim that every such
    /// span is spoken dialogue.
    pub words: usize,
    pub percent_of_words: f64,
    pub denominator_words: usize,
    pub convention: String,
}

/// Local measurements for one selected sample.
///
/// Words are Unicode alphanumeric runs, allowing an internal apostrophe or
/// hyphen. Markdown syntax, links, code, front matter, and fenced code are
/// excluded before measurement. This is intentionally conservative: samples
/// written in scripts without word spacing receive a visible limitation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Metrics {
    pub words: usize,
    pub characters: usize,
    pub sentences: Option<usize>,
    pub paragraphs: Option<usize>,
    pub mean_sentence_words: Option<f64>,
    /// Population standard deviation of words per sentence.
    pub sentence_words_variation: Option<f64>,
    pub mean_paragraph_words: Option<f64>,
    /// Population standard deviation of words per paragraph.
    pub paragraph_words_variation: Option<f64>,
    /// Named punctuation counts. Every entry states its denominator.
    pub punctuation: Option<BTreeMap<String, Frequency>>,
    /// Present only when a supported paired quote convention occurs.
    pub dialogue: Option<DialogueEstimate>,
    /// Conditions that make an otherwise deterministic number less useful.
    pub limitations: Vec<String>,
}

impl Metrics {
    /// A compact, display-ready local-only result. Percentages use the shown
    /// word denominator; sentence and paragraph variation is a population SD.
    /// It deliberately stays below 4 KiB so a host can display it directly.
    pub fn summary(&self) -> String {
        let mut lines = vec![format!("{} words.", self.words)];
        if let (Some(sentences), Some(mean_sentence_words), Some(sentence_words_variation)) = (
            self.sentences,
            self.mean_sentence_words,
            self.sentence_words_variation,
        ) {
            lines.push(format!(
                "{sentences} {}. Mean {mean_sentence_words:.1} words. Variation {sentence_words_variation:.1}.",if sentences==1{"sentence"}else{"sentences"}
            ));
        }
        if let (Some(paragraphs), Some(mean_paragraph_words), Some(paragraph_words_variation)) = (
            self.paragraphs,
            self.mean_paragraph_words,
            self.paragraph_words_variation,
        ) {
            lines.push(format!(
                "{paragraphs} {}. Mean {mean_paragraph_words:.1} words. Variation {paragraph_words_variation:.1}.", if paragraphs==1{"paragraph"}else{"paragraphs"}
            ));
        }
        if let Some(punctuation) = &self.punctuation {
            let details = punctuation
                .iter()
                .filter(|(_, frequency)| frequency.count > 0)
                .map(|(name, frequency)| {
                    format!(
                        "{} {} per {} words",
                        frequency.count, name, frequency.denominator_words
                    )
                })
                .collect::<Vec<_>>();
            if !details.is_empty() {
                lines.push(format!("Punctuation: {}.", details.join(", ")));
            }
        }
        if let Some(dialogue) = &self.dialogue {
            lines.push(format!(
                "Dialogue estimate: {} words ({:.1}% of {} words, {}).",
                dialogue.words,
                dialogue.percent_of_words,
                dialogue.denominator_words,
                dialogue.convention,
            ));
        }
        lines.extend(
            self.limitations
                .iter()
                .map(|limit| format!("Limit: {limit}")),
        );
        let mut summary = lines.join("\n");
        summary.truncate(summary.floor_char_boundary(4095));
        summary
    }
}

/// Measures prose deterministically on this machine, without model analysis.
pub fn measure(text: &str) -> Metrics {
    let prose = markdown_to_prose(text);
    let paragraph_words = prose
        .split("\n\n")
        .map(words)
        .filter(|paragraph| !paragraph.is_empty())
        .map(|paragraph| paragraph.len())
        .collect::<Vec<_>>();
    let all_words = words(&prose);
    let sentence_words = sentence_word_counts(&prose);
    let words = all_words.len();
    let mut limitations = Vec::new();
    if words == 0 {
        limitations.push("No prose words remained after Markdown was excluded.".into());
    }
    if words < 30 {
        limitations
            .push("Short sample: tendencies and variation are unstable below 30 words.".into());
    }
    let unsupported_script = prose.chars().any(is_unspaced_script);
    if unsupported_script {
        limitations.push(
            "Word counts use Unicode alphanumeric runs and may undercount scripts without word spacing."
                .into(),
        );
    }
    if !unsupported_script && sentence_words.is_empty() && words > 0 {
        limitations.push("Sentence boundaries require terminal punctuation or prose text.".into());
    }

    Metrics {
        words,
        characters: prose.chars().count(),
        sentences: (!unsupported_script).then_some(sentence_words.len()),
        paragraphs: (!unsupported_script).then_some(paragraph_words.len()),
        mean_sentence_words: (!unsupported_script).then(|| mean(&sentence_words)),
        sentence_words_variation: (!unsupported_script)
            .then(|| population_standard_deviation(&sentence_words)),
        mean_paragraph_words: (!unsupported_script).then(|| mean(&paragraph_words)),
        paragraph_words_variation: (!unsupported_script)
            .then(|| population_standard_deviation(&paragraph_words)),
        punctuation: (!unsupported_script).then(|| punctuation(&prose, words)),
        dialogue: (!unsupported_script)
            .then(|| dialogue(&prose, words))
            .flatten(),
        limitations,
    }
}

fn markdown_to_prose(text: &str) -> String {
    let mut output = String::new();
    let mut fenced = false;
    let mut front_matter = text.starts_with("---\n") || text.starts_with("---\r\n");
    let mut opening_front_matter_delimiter = front_matter;
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.starts_with("```") || line.starts_with("~~~") {
            fenced = !fenced;
            continue;
        }
        if front_matter {
            if !opening_front_matter_delimiter && (line == "---" || line == "...") {
                front_matter = false;
            }
            opening_front_matter_delimiter = false;
            continue;
        }
        if fenced || line.is_empty() || is_markdown_only(line) || line.starts_with('#') {
            if line.is_empty() {
                output.push_str("\n\n");
            }
            continue;
        }
        let line = line.trim_start_matches(['>', '-', '*', '+']).trim_start();
        output.push_str(&strip_inline_markdown(line));
        output.push('\n');
    }
    output
}

fn is_markdown_only(line: &str) -> bool {
    !line.is_empty()
        && line
            .chars()
            .all(|character| matches!(character, '-' | '_' | '*' | ' ' | '\t'))
}

fn strip_inline_markdown(line: &str) -> String {
    let mut output = String::new();
    let mut chars = line.chars().peekable();
    let mut inline_code = false;
    while let Some(character) = chars.next() {
        match character {
            '`' => inline_code = !inline_code,
            _ if inline_code => {}
            '!' if chars.peek() == Some(&'[') => {
                // Omit images, including their alt text: it is not prose.
                skip_link(&mut chars);
            }
            '[' => {
                // Keep a link's visible label, never its URL.
                let mut label = String::new();
                for next in chars.by_ref() {
                    if next == ']' {
                        break;
                    }
                    label.push(next);
                }
                output.push_str(&label);
                if chars.peek() == Some(&'(') {
                    skip_parenthesized(&mut chars);
                }
            }
            '*' | '_' | '~' => {}
            '\\' => {
                if let Some(escaped) = chars.next() {
                    output.push(escaped);
                }
            }
            _ => output.push(character),
        }
    }
    output
}

fn skip_link(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) {
    if chars.next() != Some('[') {
        return;
    }
    for character in chars.by_ref() {
        if character == ']' {
            break;
        }
    }
    if chars.peek() == Some(&'(') {
        skip_parenthesized(chars);
    }
}

fn skip_parenthesized(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) {
    if chars.next() != Some('(') {
        return;
    }
    let mut depth = 1;
    for character in chars.by_ref() {
        match character {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            _ => {}
        }
    }
}

fn words(text: &str) -> Vec<&str> {
    let mut result = Vec::new();
    let mut start = None;
    let mut previous_was_word = false;
    for (index, character) in text.char_indices() {
        let word_character = character.is_alphanumeric();
        let connector = matches!(character, '\'' | '’' | '-') && previous_was_word;
        if word_character || connector {
            start.get_or_insert(index);
        } else if let Some(word_start) = start.take() {
            let candidate = &text[word_start..index];
            if candidate.chars().any(char::is_alphanumeric) {
                result.push(candidate.trim_matches(|c| matches!(c, '\'' | '’' | '-')));
            }
        }
        previous_was_word = word_character;
    }
    if let Some(word_start) = start {
        let candidate = &text[word_start..];
        if candidate.chars().any(char::is_alphanumeric) {
            result.push(candidate.trim_matches(|c| matches!(c, '\'' | '’' | '-')));
        }
    }
    result
}

fn sentence_word_counts(text: &str) -> Vec<usize> {
    let mut counts = Vec::new();
    let mut start = 0;
    let mut terminal = false;
    for (index, character) in text.char_indices() {
        if matches!(character, '.' | '!' | '?' | '…' | '。' | '！' | '？') {
            if !terminal {
                let count = words(&text[start..index]).len();
                if count > 0 {
                    counts.push(count);
                }
            }
            terminal = true;
            start = index + character.len_utf8();
        } else if !character.is_whitespace() {
            terminal = false;
        }
    }
    let count = words(&text[start..]).len();
    if count > 0 {
        counts.push(count);
    }
    counts
}

fn punctuation(text: &str, denominator_words: usize) -> BTreeMap<String, Frequency> {
    [
        ("period", '.'),
        ("comma", ','),
        ("semicolon", ';'),
        ("colon", ':'),
        ("dash", '—'),
        ("hyphen", '–'),
        ("ellipsis", '…'),
        ("exclamation", '!'),
        ("question", '?'),
    ]
    .into_iter()
    .map(|(name, punctuation)| {
        let count = text
            .chars()
            .filter(|character| *character == punctuation)
            .count();
        (
            name.to_owned(),
            Frequency {
                count,
                per_100_words: rate(count, denominator_words),
                denominator_words,
            },
        )
    })
    .collect()
}

fn dialogue(text: &str, denominator_words: usize) -> Option<DialogueEstimate> {
    for (open, close, convention) in [
        ('“', '”', "curly double quotes"),
        ('"', '"', "straight double quotes"),
    ] {
        let mut inside = false;
        let mut current = String::new();
        let mut count = 0;
        for character in text.chars() {
            if character == open && (!inside || open == close) {
                if inside {
                    count += words(&current).len();
                    current.clear();
                }
                inside = !inside;
            } else if character == close && inside {
                count += words(&current).len();
                current.clear();
                inside = false;
            } else if inside {
                current.push(character);
            }
        }
        if count > 0 {
            return Some(DialogueEstimate {
                words: count,
                percent_of_words: rate(count, denominator_words),
                denominator_words,
                convention: format!("estimate from matched {convention}"),
            });
        }
    }
    None
}

fn mean(values: &[usize]) -> f64 {
    if values.is_empty() {
        0.0
    } else {
        values.iter().sum::<usize>() as f64 / values.len() as f64
    }
}

fn population_standard_deviation(values: &[usize]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let average = mean(values);
    (values
        .iter()
        .map(|value| (*value as f64 - average).powi(2))
        .sum::<f64>()
        / values.len() as f64)
        .sqrt()
}

fn rate(count: usize, denominator: usize) -> f64 {
    if denominator == 0 {
        0.0
    } else {
        count as f64 * 100.0 / denominator as f64
    }
}

fn is_unspaced_script(character: char) -> bool {
    matches!(character as u32, 0x2e80..=0x9fff | 0xac00..=0xd7af | 0xf900..=0xfaff)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn excludes_markdown_and_measures_unicode_prose() {
        let metrics = measure(
            "---\ntitle: Ignore\n---\n\n# Heading\n\nHello, **café**! [Visible text](https://example.test).\n\n```rust\nlet hidden = 1;\n```\n\n> ‘Bonjour’, she said.",
        );

        assert_eq!(metrics.words, 7);
        assert_eq!(metrics.sentences, Some(3));
        assert_eq!(metrics.paragraphs, Some(2));
        let punctuation = metrics.punctuation.as_ref().expect("supported prose");
        assert_eq!(punctuation["comma"].denominator_words, 7);
        assert_eq!(punctuation["comma"].count, 2);
        assert!(!metrics.summary().is_empty());
    }

    #[test]
    fn reports_variation_denominators_and_supported_dialogue_estimate() {
        let metrics =
            measure("\"One two.\" A much longer second sentence has five words!\n\nTiny.");

        assert_eq!(metrics.words, 11);
        assert_eq!(metrics.sentences, Some(3));
        assert_eq!(metrics.paragraphs, Some(2));
        assert!(metrics.sentence_words_variation.expect("supported prose") > 0.0);
        assert!(metrics.paragraph_words_variation.expect("supported prose") > 0.0);
        let dialogue = metrics.dialogue.expect("matched straight quotes");
        assert_eq!(dialogue.words, 2);
        assert_eq!(dialogue.denominator_words, 11);
        assert!(dialogue.convention.contains("estimate"));
    }

    #[test]
    fn labels_unspaced_scripts_as_a_measurement_limit() {
        let metrics = measure("你好世界。次の文です。");
        assert!(
            metrics
                .limitations
                .iter()
                .any(|limit| limit.contains("without word spacing"))
        );
        assert_eq!(metrics.sentences, None);
        assert_eq!(metrics.punctuation, None);
    }

    #[test]
    fn summary_is_bounded_at_a_unicode_boundary() {
        let mut metrics = measure("A measured sentence.");
        metrics.limitations = vec!["é".repeat(5_000)];

        let summary = metrics.summary();
        assert!(summary.len() < 4_096);
        assert!(std::str::from_utf8(summary.as_bytes()).is_ok());
    }
}
