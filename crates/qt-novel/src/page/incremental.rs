//! A blank line isolates a prose block from its neighbours. Reparse the
//! changed block, keeping the full parser as the authority on its syntax.
use super::{Page, Range, byte};

impl Page {
    /// Apply an edit to the source this page was parsed from. The normal
    /// source splice and structural guards run before any projection reuse.
    pub fn edited(&self, source: &str, edited: &str, caret: usize) -> Option<(String, Self)> {
        let mut next = source.to_owned();
        if !self.replace(&mut next, edited, caret) {
            return None;
        }
        let page = self
            .reproject_line(source, &next)
            .unwrap_or_else(|| Self::parse(&next).unwrap_or_else(|_| Self::plain(&next)));
        Some((next, page))
    }

    fn local_prose(&self) -> bool {
        self.prose_blocks
            && self.unsafe_review.is_empty()
            && self.illustrations.is_empty()
            && self.notes.is_empty()
            && self.tables.is_empty()
    }

    fn reproject_line(&self, old: &str, new: &str) -> Option<Self> {
        // Small drafts and unmarked prose already have cheap full projections.
        if old.len() < 8192 || self.marks.is_empty() || !self.local_prose() {
            return None;
        }
        let same = old
            .bytes()
            .zip(new.bytes())
            .take_while(|(a, b)| a == b)
            .count();
        // A byte prefix may end inside a UTF-8 scalar. Slice strings only
        // at the start of a line, which is a boundary in both revisions.
        let start = old.as_bytes()[..same]
            .iter()
            .rposition(|&b| b == b'\n')
            .map_or(0, |i| i + 1);
        if start > 0 && !old[..start].ends_with("\n\n") && !old[..start].ends_with("\n\r\n") {
            return None;
        }
        let previous = old[start..].split(['\r', '\n']).next()?;
        let replacement = new[start..].split(['\r', '\n']).next()?;
        let tail = &old[start + previous.len()..];
        if previous.is_empty()
            || replacement.is_empty()
            || tail != &new[start + replacement.len()..]
        {
            return None;
        }
        if !tail.is_empty() {
            let rest = tail
                .strip_prefix("\r\n")
                .or_else(|| tail.strip_prefix('\n'))?;
            if !(rest.is_empty() || rest.starts_with('\n') || rest.starts_with("\r\n")) {
                return None;
            }
        }
        // A newly introduced fence, list, HTML block, front matter or
        // reference definition can change later paragraphs. Never splice it.
        let block = Self::parse(replacement).ok()?;
        if !block.local_prose() {
            return None;
        }
        let lo = old[..start].chars().count();
        let hi = lo + previous.chars().count();
        let first = self.display(lo);
        let last = self.display(hi);
        let raw_end = lo + replacement.chars().count();
        let visible_end = first + block.positions.len() - 1;
        let mut result = Self::plain("");
        result.verbatim = false;
        result.prose_blocks = true;
        result.text = self.text.clone();
        result
            .text
            .replace_range(byte(&self.text, first)..byte(&self.text, last), &block.text);
        result.positions.clear();
        result.positions.reserve(self.positions.len());
        result.positions.extend_from_slice(&self.positions[..first]);
        result.positions.extend(
            block.positions[..block.positions.len() - 1]
                .iter()
                .map(|&n| lo + n),
        );
        result
            .positions
            .extend(self.positions[last..].iter().map(|&n| n - hi + raw_end));
        let shift = |r: &Range<usize>, from, to| r.start - from + to..r.end - from + to;
        result.marks.reserve(self.marks.len());
        result
            .marks
            .extend(self.marks.iter().take_while(|m| m.outer.end <= lo).cloned());
        // Source-ordered ranges can nest. Check the complete old block
        // before replacing its marks, including all enclosing delimiters.
        for m in &self.marks {
            if m.outer.start < hi && m.outer.end > lo && (m.outer.start < lo || m.outer.end > hi) {
                return None;
            }
        }
        let moved = |mut m: super::Mark, from, to, vfrom, vto| {
            m.outer = shift(&m.outer, from, to);
            m.inner = shift(&m.inner, from, to);
            m.visible = shift(&m.visible, vfrom, vto);
            m
        };
        result
            .marks
            .extend(block.marks.into_iter().map(|m| moved(m, 0, lo, 0, first)));
        result.marks.extend(
            self.marks
                .iter()
                .filter(|m| m.outer.start >= hi)
                .cloned()
                .map(|m| moved(m, hi, raw_end, last, visible_end)),
        );
        result
            .atomic
            .extend(self.atomic.iter().filter(|r| r.end <= lo).cloned());
        result
            .atomic
            .extend(block.atomic.iter().map(|r| shift(r, 0, lo)));
        result.atomic.extend(
            self.atomic
                .iter()
                .filter(|r| r.start >= hi)
                .map(|r| shift(r, hi, raw_end)),
        );
        Some(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_identical(actual: &Page, source: &str) {
        let full = Page::project(source, &Page::parse_tree(source).unwrap());
        assert_eq!(actual.text, full.text);
        assert_eq!(actual.positions, full.positions);
        assert_eq!(actual.atomic, full.atomic);
        assert_eq!(actual.marks, full.marks);
        assert_eq!(actual.unsafe_review, full.unsafe_review);
        assert_eq!(actual.prose_blocks, full.prose_blocks);
        assert_eq!(actual.first, full.first);
        assert_eq!(actual.ordered_markers, full.ordered_markers);
        assert_eq!(actual.verbatim, full.verbatim);
        assert_eq!(actual.word_count(), full.word_count());
    }

    #[test]
    fn repeated_mid_document_edits_match_all_full_source_offsets() {
        for eol in ["\n", "\r\n"] {
            let filler = "Before **the rain** and [tide](a.md). שלום مرحبا \\*\n\n".repeat(90);
            let mut raw = format!("{filler}# Café\n\nSea **blue _mist_** by [pier](b.md \"潮\").\n\n{filler}Last *light*").replace('\n', eol);
            let mut page = Page::parse(&raw).unwrap();
            for (from, to) in [
                ("Sea", "XSea"),
                ("XSea", "Sea"),
                ("blue", "azure"),
                ("mist", "霧"),
                ("霧", "霞 🌊"),
                ("pier", "wharf"),
                ("Café", "Cafe"),
                ("Last", "Final"),
                ("light", "lantern"),
            ] {
                let start = page.text.find(from).unwrap();
                let caret = page.text[..start].chars().count() + to.chars().count();
                let edited = page.text.replacen(from, to, 1);
                let (next, projected) = page.edited(&raw, &edited, caret).unwrap();
                assert_eq!(next, raw.replacen(from, to, 1));
                assert!(page.reproject_line(&raw, &next).is_some(), "{from}");
                assert_identical(&projected, &next);
                page = projected;
                raw = next;
            }
        }
    }

    #[test]
    fn replacing_whole_blocks_preserves_escapes_and_boundary_markers() {
        let filler = "A **styled** line with \\* and _mist_.\n\n".repeat(250);
        let raw = format!("{filler}**Blue**\\!\n\n{filler}");
        let page = Page::parse(&raw).unwrap();
        for text in [
            "Plain",
            "# New title #",
            "霧 \\* **灯**",
            "[A *nested* label](book.md)",
            "Ending in two spaces  ",
            "Ending in a slash\\",
            "**Blue**\\! after",
        ] {
            let new = raw.replacen("**Blue**\\!", text, 1);
            let view = page.reproject_line(&raw, &new).unwrap();
            assert_identical(&view, &new);
            assert_identical(&view.reproject_line(&new, &raw).unwrap(), &raw);
        }
    }

    #[test]
    fn block_and_reference_changes_always_fall_back() {
        let raw = "Words\n\n".to_owned() + &"A **styled** line with [label].\n\n".repeat(300);
        let page = Page::parse(&raw).unwrap();
        for replacement in [
            "[label]: /elsewhere",
            "\x60\x60\x60",
            "    indented",
            "1. list",
            "---",
            "> quote",
            "<div>",
            "Now\ntwo",
            "[^1]: note",
            "![image](a.png)",
        ] {
            let new = raw.replacen("Words", replacement, 1);
            assert!(page.reproject_line(&raw, &new).is_none(), "{replacement}");
        }
        let resolved = raw.replacen("Words", "[label]: /elsewhere", 1);
        let linked = Page::parse(&resolved).unwrap();
        assert!(linked.reproject_line(&resolved, &raw).is_none());
        for text in ["A\nWords", "Words\nB", "A  \nWords", "A\\\nWords"] {
            let joined = raw.replacen("Words", text, 1);
            let view = Page::parse(&joined).unwrap();
            assert!(
                view.reproject_line(&joined, &joined.replacen("Words", "Some", 1))
                    .is_none()
            );
        }
    }
}
