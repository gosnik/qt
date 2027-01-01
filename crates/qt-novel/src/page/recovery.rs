//! Selection guidance after an emphasis operation was declined.
use super::{Format, Page, byte};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormatHint {
    Footnote,
    Illustration,
    Definition,
    Paragraph,
    Punctuation,
    IncludeWord,
    Words,
    Other,
}

impl Page {
    /// Visible scalar offsets, in the user's original selection direction.
    /// This is a selection proposal only. Never apply formatting implicitly.
    pub fn emphasis_hint(
        &self,
        raw: &str,
        [a, b]: [usize; 2],
        style: Format,
    ) -> (FormatHint, Option<[usize; 2]>) {
        use FormatHint::*;
        let (lo, hi) = (a.min(b), a.max(b));
        if lo == hi || hi >= self.positions.len() {
            return (Words, None);
        }
        let selected = &self.text[byte(&self.text, lo)..byte(&self.text, hi)];
        if selected.trim().is_empty() {
            return (Words, None);
        }
        if selected.lines().skip(1).any(|line| line.trim().is_empty()) {
            return (Paragraph, None);
        }
        let (mut left, mut right) = (lo, hi);
        let mut hint = None;
        let mut include = |start, end, kind| {
            if start < hi && lo < end && (lo > start || hi < end || lo == start && kind == Footnote)
            {
                left = left.min(start);
                right = right.max(end);
                hint.get_or_insert(kind);
            }
        };
        for note in &self.notes {
            if self.display(note.definition.start) < hi && lo < self.display(note.body[0]) {
                return (Definition, None);
            }
            include(
                self.display(note.reference.start),
                self.display(note.reference.end),
                Footnote,
            );
        }
        for mark in &self.marks {
            if mark.format == Format::Link && mark.inner.start == mark.outer.start + 2 {
                include(mark.visible.start, mark.visible.end, Illustration);
            }
        }
        let first = lo + selected.chars().take_while(|c| c.is_whitespace()).count();
        // The first non-whitespace glyph can be escaped punctuation, never a hard break.
        if self.source(first) < self.positions[first] {
            hint.get_or_insert(Punctuation);
        }
        if let Some(kind) = hint {
            let proposal = |start| {
                let range = if a < b {
                    [start, right]
                } else {
                    [right, start]
                };
                (range != [a, b] && self.format(raw, range, style).is_some()).then_some(range)
            };
            if let Some(range) = proposal(left) {
                return (kind, Some(range));
            }
            // Markdown cannot start emphasis between a word and the
            // punctuation immediately following it. Offer the preceding
            // word explicitly, without inserting spaces or changing prose.
            if matches!(kind, Footnote | Punctuation) {
                let count = self.text[..byte(&self.text, left)]
                    .chars()
                    .rev()
                    .take_while(|c| c.is_alphanumeric())
                    .count();
                if count > 0
                    && let Some(range) = proposal(left - count)
                {
                    return (IncludeWord, Some(range));
                }
            }
            return (kind, None);
        }
        if selected.contains('\n') {
            return (Paragraph, None);
        }
        (Other, None)
    }
}

#[cfg(test)]
mod tests {
    use super::{Format, FormatHint::*, Page};
    #[test]
    fn repairs_preserve_selected_prose_direction_and_both_partial_edges() {
        let raw = "海[^x] and ![fog](art.png).\r\n\r\n[^x]: Café.";
        let page = Page::parse(raw).unwrap();
        let hint = |range| page.emphasis_hint(raw, range, Format::Bold);
        assert_eq!(page.text, "海[x] and fog.\n\n[x]: Café.");
        assert_eq!(hint([0, 3]), (Footnote, Some([0, 4])));
        assert_eq!(hint([13, 10]), (Illustration, Some([13, 9])));
        assert_eq!(hint([10, 2]), (IncludeWord, Some([12, 0])));
        assert_eq!(hint([16, 19]), (Definition, None));
        assert_eq!(hint([2, 17]), (Paragraph, None));
        assert_eq!(hint([2, 2]), (Words, None));
        assert_eq!(hint([4, 5]), (Words, None));
        assert_eq!(hint([1, 12]), (IncludeWord, Some([0, 12])));
        assert_eq!(
            Page::parse(r"\*fog\*")
                .unwrap()
                .emphasis_hint(r"\*fog\*", [4, 5], Format::Italic),
            (IncludeWord, Some([1, 5]))
        );
    }
}
