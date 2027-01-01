use super::*;
const DRAFT: &str = include_str!("../../../tests/fixtures/outline-breakwater.md");

fn checked(previous: Option<Index>, text: &str, edits: &[Edit]) -> (Index, Update) {
    let (index, result) = Index::parse(previous, text.into(), edits).unwrap();
    assert_eq!(result.headings, headings(text).unwrap(), "{text:.80}");
    (index, result)
}

#[test]
fn incremental_breakwater_and_literal_changes() {
    let (index, first) = checked(None, DRAFT, &[]);
    assert!(!first.fallback && !first.reused);
    let start = DRAFT.find("signal").unwrap();
    let rename = Edit {
        removed: start..start + 6,
        inserted: "beacon".into(),
    };
    let updated = DRAFT.replace("signal", "beacon");
    let (index, next) = checked(Some(index), &updated, &[rename]);
    assert!(next.reused && !next.fallback);
    assert!(
        next.changed
            .iter()
            .any(|r| r.start <= start && r.end >= start + 6)
    );
    let prefix = "Été 🌊\r\n\r\n";
    let suffix = "\n## The beacon\n\n```md\n## Example\n";
    let at = updated.len() + prefix.len();
    let (index, next) = checked(
        Some(index),
        &format!("{prefix}{updated}{suffix}"),
        &[
            Edit {
                removed: 0..0,
                inserted: prefix.into(),
            },
            Edit {
                removed: at..at,
                inserted: suffix.into(),
            },
        ],
    );
    assert!(next.reused && !next.fallback);
    assert_eq!(next.headings.len(), 3);
    let full = format!("{prefix}{updated}{suffix}");
    let fence = full.find("```md").unwrap();
    let (_, next) = checked(
        Some(index),
        &full.replacen("```md", "", 1),
        &[Edit {
            removed: fence..fence + 5,
            inserted: String::new(),
        }],
    );
    assert!(
        next.changed
            .iter()
            .any(|r| r.start <= fence && r.end >= fence)
    );
    assert!(next.changed.iter().any(|r| r.end > fence));
    assert_eq!(next.headings.len(), 4);
}

#[test]
fn missing_edits_invalid_utf8_and_replacements_rebuild() {
    let (mut index, _) = checked(None, DRAFT, &[]);
    for (text, edits) in [
        ("# 🌊\n", vec![]),
        (
            "# 🌊!\n",
            vec![Edit {
                removed: 3..3,
                inserted: "!".into(),
            }],
        ),
        (
            "# New\n",
            vec![Edit {
                removed: 0.."# 🌊!\n".len(),
                inserted: "# New\n".into(),
            }],
        ),
        (
            "# Fresh\n",
            vec![Edit {
                removed: 2..3,
                inserted: "F".into(),
            }],
        ),
    ] {
        let (next, report) = checked(Some(index), text, &edits);
        assert!(!report.reused);
        assert_eq!(report.changed, vec![0..text.len()]);
        index = next;
    }
}

#[test]
fn incomplete_and_ambiguous_blocks() {
    for text in [
        "#",
        "### ",
        "# Without newline",
        "   ## Indent ###  \n",
        "  Title\n  ====\n",
        "A title\r\n---\r\n\r\n## Café\r\n",
        "## Broken *text\n\n## Next\n",
        "---\ntitle: Example\n---\n# First\n",
        "> # Quote\n\n- ## List\n\n## Yes\n",
        "# [signal][link]\n\n[link]: place\n",
        "\n~~~\n# Not a title\n",
        "<div>\n# No\n</div>\n\n# End\n",
        "a\nb\n---\n",
        "# Text\n    # Code\n",
        "####### Too deep\n",
        "a\r## Two\r",
        "# α\n\n## β\n\n# γ\n",
        "    # Indented\n",
        "\u{feff}# First\n",
    ] {
        checked(None, text, &[]);
    }
}

fn long_draft() -> String {
    use std::fmt::Write;
    let mut draft = String::from("# The harbour\n");
    for i in 0..10900 {
        if matches!(i, 7 | 4899 | 10895) {
            let word = if i == 7 { "torch" } else { "beacon" };
            writeln!(
                draft,
                "On the café pier 🌙 a {word} marked point {}.",
                i + 1
            )
            .unwrap();
        } else {
            writeln!(draft,"Ridge {i:05} · A solitary light moved across the water. Beyond it, the shoreline faded into the mist.").unwrap();
        }
    }
    assert_eq!(draft.len(), 1_111_658);
    draft
}

#[test]
#[ignore = "optimized outline comparison, run serially with --nocapture"]
fn compare_parsers() {
    let long = long_draft();
    let scenes = DRAFT.repeat(640);
    for (label, base, needle) in [
        ("Breakwater", DRAFT, "signal"),
        ("long-heading", long.as_str(), "harbour"),
        ("long-middle", long.as_str(), "beacon"),
        ("long-end", long.as_str(), "10896"),
        ("chapters", scenes.as_str(), "signal"),
    ] {
        let at = base.find(needle).unwrap();
        let (mut index, _) = checked(None, base, &[]);
        let mut times = [vec![], vec![], vec![]];
        let mut text = base.to_owned();
        for n in 0..22 {
            let edit = Edit {
                removed: at..at + 1,
                inserted: if n % 2 == 0 {
                    "x".into()
                } else {
                    base[at..at + 1].into()
                },
            };
            text.replace_range(edit.removed.clone(), &edit.inserted);
            let start = Instant::now();
            let expected = headings(&text).unwrap();
            let baseline = start.elapsed();
            let cold = text.clone();
            let start = Instant::now();
            let (cold_index, fresh) = Index::parse(None, cold, &[]).unwrap();
            let full = start.elapsed();
            drop(cold_index);
            let snap = text.clone();
            let start = Instant::now();
            let (next, update) = Index::parse(Some(index.clone()), snap, &[edit]).unwrap();
            let warm = start.elapsed();
            index = next;
            assert!(update.reused && !update.fallback && !fresh.fallback);
            assert_eq!(fresh.headings, expected);
            assert_eq!(update.headings, expected);
            if n >= 2 {
                for (batch, t) in times.iter_mut().zip([baseline, full, warm]) {
                    batch.push(t.as_nanos());
                }
            }
        }
        for (algorithm, mut samples) in ["commonmark", "tree-full", "tree-edit"]
            .into_iter()
            .zip(times)
        {
            samples.sort_unstable();
            println!(
                "{label} {algorithm} bytes={} n={} median_ns={} p95_ns={}",
                base.len(),
                samples.len(),
                samples[10],
                samples[18]
            );
        }
    }
}
