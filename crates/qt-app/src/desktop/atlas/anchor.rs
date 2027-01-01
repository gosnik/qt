//! Bookmark relocation operates only on an already opened document. The atlas
//! contains revisions and offsets, never a copy of a passage or its context.
use qt_core::artifacts::ContentRevision;
use serde::{Deserialize, Serialize};

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct Anchor {
    document: ContentRevision,
    evidence: ContentRevision,
    bytes: usize,
    preceding: usize,
    // Cheap candidate filter. Only a verified content revision can match.
    fingerprint: Option<u64>,
}

const BASE: u64 = 257;

fn roll(hash: u64, byte: u8) -> u64 {
    hash.wrapping_mul(BASE).wrapping_add(u64::from(byte))
}

fn byte_at(text: &str, index: usize) -> Option<usize> {
    text.char_indices()
        .map(|(i, _)| i)
        .chain([text.len()])
        .nth(index)
}

impl Anchor {
    pub(super) fn capture(text: &str, [a, b]: [usize; 2]) -> Option<Self> {
        let start = byte_at(text, a.min(b))?;
        let end = byte_at(text, a.max(b))?;
        // Include nearby context for short selections and carets. Prefer
        // following text so that inserting a paragraph before a mark is safe.
        let right = text.ceil_char_boundary(end.max(start.saturating_add(32)).min(text.len()));
        let left = text.floor_char_boundary(start.min(right.saturating_sub(32)));
        let evidence = &text[left..right];
        Some(Self {
            document: ContentRevision::from_contents(text),
            evidence: ContentRevision::from_contents(evidence),
            bytes: evidence.len(),
            preceding: start - left,
            // A repeated passage can become unique when the bookmarked copy
            // is deleted. Never redirect to that surviving copy. Tiny buffers
            // also have too little context for a useful relocation filter.
            fingerprint: (evidence.len() >= 16 && text.find(evidence) == text.rfind(evidence))
                .then(|| evidence.bytes().fold(0, roll)),
        })
    }

    pub(super) fn resolve(&self, text: &str, range: [usize; 2]) -> Option<[usize; 2]> {
        if ContentRevision::from_contents(text) == self.document {
            return (range[0].max(range[1]) <= text.chars().count()).then_some(range);
        }
        if self.bytes < 16 || self.preceding > self.bytes || self.bytes > text.len() {
            return None;
        }
        let fingerprint = self.fingerprint?;
        let bytes = text.as_bytes();
        let power = BASE.wrapping_pow(u32::try_from(self.bytes).ok()?);
        let mut hash = bytes[..self.bytes].iter().copied().fold(0, roll);
        let mut found = None;
        // Bound verification work even for a malformed atlas and repetitive text.
        let mut remaining = 4usize;
        for left in 0..=bytes.len() - self.bytes {
            let right = left + self.bytes;
            if left > 0 {
                hash = roll(hash, bytes[right - 1])
                    .wrapping_sub(u64::from(bytes[left - 1]).wrapping_mul(power));
            }
            if hash != fingerprint {
                continue;
            }
            let Some(candidate) = text.get(left..right) else {
                continue;
            };
            remaining = remaining.checked_sub(1)?;
            if ContentRevision::from_contents(candidate) != self.evidence {
                continue;
            }
            if found.is_some() {
                return None;
            }
            let start = left + self.preceding;
            let width = range[0].abs_diff(range[1]);
            if text.get(start..right)?.chars().count() < width {
                return None;
            }
            let offset = text[..start].chars().count();
            found = Some(if range[0] > range[1] {
                [offset + width, offset]
            } else {
                [offset, offset + width]
            });
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_unique_unchanged_evidence_relocates() {
        let text = "夜🌊 The harbour opened beneath a pale winter sky.";
        for range in [[14, 3], [3, 3], [43, 3], [47, 47]] {
            let anchor = Anchor::capture(text, range).unwrap();
            assert_eq!(anchor.resolve(text, range), Some(range));
            assert_eq!(
                anchor.resolve(&format!("🌗\n{text}"), range),
                Some(range.map(|n| n + 2))
            );
            assert_eq!(anchor.resolve(&text.repeat(2), range), None);
            assert_eq!(
                anchor.resolve(&text.replace("beneath", "beyond"), range),
                None
            );
            assert!(!serde_json::to_string(&anchor).unwrap().contains("harbour"));
        }
        let repeated = text.repeat(2);
        let original = Anchor::capture(&repeated, [0, 40]).unwrap();
        assert_eq!(original.resolve(&repeated, [0, 40]), Some([0, 40]));
        assert_eq!(original.resolve(text, [0, 40]), None);
        assert!(Anchor::capture(text, [usize::MAX, 0]).is_none());
    }
}
