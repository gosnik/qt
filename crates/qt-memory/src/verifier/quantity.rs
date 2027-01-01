//! Conservative literal quantity coverage for an already validated verdict.
//! Matching is exact, including spelling, sign, separators and percent marks.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

// Include attached identifier characters so a digit inside an identifier cannot
// establish a standalone quantity. Recognize Unicode decimal digits and the
// common decimal, grouping, sign and percent characters.
pub(super) static NUMBER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"[\p{L}\p{M}_]*[+\-−±＋－]?(?:\p{Nd}+(?:[.,٫٬]\p{Nd}+|[ \u{00a0}\u{202f}'’_]\p{Nd}{3})*|[.,٫]\p{Nd}+)(?:[ \u{00a0}\u{202f}]?[%٪％])?[\p{L}\p{M}\p{Nd}_]*",
    )
    .expect("constant quantity regex")
});

/// Keep common time and data units with their values. Match exactly the
/// same ranges in claims, quotes and documents so clipping "20 MB/s" to
/// "20 MB" or "20" cannot supply a different measurement. The directional
/// matcher still needs NUMBER alone to tokenize the outcome word by word.
static MEASUREMENT: LazyLock<Regex> = LazyLock::new(|| {
    const SPACE: &str = r"[\t\p{Zs}]";
    const TIME: &str = r"(?:[fpnumµμ]?s|secs?|mins?|hrs?|h|(?i:(?:nano|micro|milli)?seconds?|minutes?|hours?|days?|weeks?|months?|years?))";
    const DATA: &str = r"(?:[kKMGTPEZY]i?)?(?:[bB](?:ps)?|(?i:bits?|bytes?))|(?i:(?:kilo|mega|giga|tera|peta|kibi|mebi|gibi|tebi|pebi)(?:bits?|bytes?))";
    Regex::new(&format!(
        r"{}(?:{SPACE}+(?:{TIME}|{DATA})\b)?(?:(?:{SPACE}*/{SPACE}*|{SPACE}+per{SPACE}+){TIME}\b)?",
        NUMBER.as_str()
    ))
    .expect("constant measurement regex")
});

/// Called only after the verdict's URLs and literal quotations were checked.
/// Scan each original document, so a quotation clipped inside a larger token
/// cannot turn that fragment into a quantity. Each occurrence must fit
/// entirely inside one quote from that same document.
pub(super) fn supported(claim: &str, documents: &Value, verdict: &Value) -> bool {
    let mut needed = HashMap::new();
    for token in MEASUREMENT.find_iter(claim) {
        *needed.entry(token.as_str()).or_insert(0usize) += 1;
    }
    if needed.is_empty() {
        return true;
    }
    let Some(citations) = verdict.get("citations").and_then(Value::as_array) else {
        return false;
    };
    let Some(documents) = documents.as_array() else {
        return false;
    };
    let singletons: HashSet<_> = needed
        .iter()
        .filter_map(|(&value, &n)| (n == 1).then_some(value))
        .collect();
    let mut seen = HashSet::new();

    for citation in citations {
        let (Some(url), Some(quote)) = (
            citation.get("url").and_then(Value::as_str),
            citation.get("quote").and_then(Value::as_str),
        ) else {
            return false;
        };
        if quote.is_empty() {
            return false;
        }
        let Some(content) = documents
            .iter()
            .find(|doc| doc.get("url").and_then(Value::as_str) == Some(url))
            .and_then(|doc| doc.get("content"))
            .and_then(Value::as_str)
        else {
            return false;
        };
        // No offsets travel with the quote. When the same literal occurs in
        // multiple places, only credit one mention, and only if the token
        // boundaries are valid in every possible location. Do not combine
        // such a mention with other quotes that could cover the same token.
        let Some(start) = content.find(quote) else {
            return false;
        };
        let unique = content.rfind(quote) == Some(start);
        let tokens: HashSet<_> = MEASUREMENT
            .find_iter(content)
            .map(|token| (token.start(), token.end()))
            .collect();
        for token in MEASUREMENT.find_iter(quote) {
            let Some(count) = needed.get_mut(token.as_str()) else {
                continue;
            };
            let complete =
                |offset: usize| tokens.contains(&(offset + token.start(), offset + token.end()));
            if unique {
                if complete(start) && seen.insert((url, start + token.start())) {
                    *count = count.saturating_sub(1);
                }
            } else if singletons.contains(token.as_str())
                && content
                    .char_indices()
                    .filter(|(i, _)| content[*i..].starts_with(quote))
                    .all(|(i, _)| complete(i))
            {
                *count = 0;
            }
        }
    }
    needed.values().all(|&count| count == 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn check(claim: &str, source: &str, quotes: &[&str]) -> bool {
        let docs = json!([{"url": "https://a", "content": source}]);
        let citations = quotes
            .iter()
            .map(|quote| json!({"url": "https://a", "quote": quote}))
            .collect::<Vec<_>>();
        supported(claim, &docs, &json!({"citations": citations}))
    }

    #[test]
    fn separated_measurements_cannot_be_clipped_or_reassigned() {
        for source in [
            "20 MB/s",
            "20 MB per second",
            "20 MiB",
            "20 milliseconds",
            "20 μs",
            "20 megabytes",
            "20 bits",
        ] {
            assert!(check(source, source, &[source]), "{source}");
            assert!(!check("20", source, &["20"]), "{source}");
        }
        assert!(!check("20 Bytes", "20 Bits", &["20 Bits"]));
        assert!(!check("20\u{2009}ms", "20\u{2009}s", &["20\u{2009}s"]));
        assert!(!check("20 MB", "20 MB/s", &["20 MB"]));
        assert!(!check("20 MB", "20 Mb", &["20 Mb"]));
        assert!(!check("20 ms", "20 ms/s and 20 ms", &["20 ms"]));
        assert!(!check(
            "20 ms and 20 s",
            "20 ms and 20 ms",
            &["20 ms and 20 ms"]
        ));
        let both = "20 ms and 20 s";
        assert!(check(both, both, &[both]));
        assert!(!check("20 MB", "20 GB and 10 MB", &["20 GB and 10 MB"]));
        assert!(!check("20 ms", "20 ms", &["20", "ms"]));
    }

    #[test]
    fn quantities_must_be_complete_in_a_single_source_quote() {
        let source = "The rate was −١٩٫٧٪, with +12.50% and 1,234.56 units. The label is v12.";
        assert!(check("−١٩٫٧٪ and +12.50% and 1,234.56", source, &[source]));
        assert!(!check("١٩٫٧٪", source, &[source]));
        assert!(!check("12.50%", source, &[source]));
        assert!(!check("12", source, &[source]));
        assert!(!check(
            "19.7%",
            "The rate was 119.7% in this example.",
            &["19.7% in this example."]
        ));
        assert!(!check(
            "19.7%",
            "The rate was 19.7% in this example.",
            &["19.7", "% in this example."]
        ));
        assert!(!check(
            "1,234",
            "The count was 1,234.5 in this example.",
            &["1,234.5 in this example."]
        ));
        assert!(check(
            "1 234",
            "The count was 1 234 in this example.",
            &["1 234 in this example."]
        ));
        assert!(check("No quantities here", "", &[]));
    }

    #[test]
    fn quotations_cannot_be_joined_or_borrowed_from_another_document() {
        let docs = json!([
            {"url": "https://a", "content": "The measured rate was 19.7% today."},
            {"url": "https://b", "content": "The measured rate was 7% today."}
        ]);
        let verdict = json!({"citations": [
            {"url": "https://a", "quote": "The measured rate was 19"},
            {"url": "https://b", "quote": "The measured rate was 7% today."}
        ]});
        assert!(!supported("19.7%", &docs, &verdict));
        assert!(!supported("19", &docs, &verdict));
        assert!(supported("7%", &docs, &verdict));
        let both = json!([
            {"url":"https://a", "content":"Group A had 7 failures."},
            {"url":"https://b", "content":"Group B had 7 failures."}
        ]);
        let references = json!({"citations":[
            {"url":"https://a","quote":"Group A had 7 failures."},
            {"url":"https://b","quote":"Group B had 7 failures."}
        ]});
        assert!(supported("7 and 7", &both, &references));
    }

    #[test]
    fn repeated_claim_quantity_needs_repeated_source_occurrences() {
        assert!(!check(
            "Group A had 7 failures and Group B had 7 failures.",
            "Group A had 7 failures.",
            &["Group A had 7 failures."]
        ));
        assert!(check(
            "Group A had 7 failures and Group B had 7 failures.",
            "Group A had 7 failures. Group B had 7 failures.",
            &["Group A had 7 failures. Group B had 7 failures."]
        ));
    }

    #[test]
    fn duplicate_or_overlapping_quotes_cannot_inflate_one_token() {
        let repeated = "Group A had 7 failures. Group B had 7 failures.";
        assert!(!check("7 and 7", repeated, &["had 7 failures."]));
        assert!(!check(
            "7 and 7",
            repeated,
            &["had 7 failures.", "Group B had 7 failures."]
        ));
        assert!(check(
            "7 and 7",
            repeated,
            &["Group A had 7 failures.", "Group B had 7 failures."]
        ));
        assert!(check("7", repeated, &["had 7 failures."]));
        assert!(!check("7", "17 failures. 7 failures.", &["7 failures."]));
        let docs = json!([{"url": "https://a", "content": "The rate was 7%."}]);
        let verdict = json!({"citations": [
            {"url": "https://a", "quote": "The rate was 7%"},
            {"url": "https://a", "quote": "rate was 7%"}
        ]});
        assert!(!supported(
            "The rate was 7% and the count was 7%",
            &docs,
            &verdict
        ));
    }
}
