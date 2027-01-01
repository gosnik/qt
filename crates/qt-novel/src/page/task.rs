//! Collapse one simple checklist prefix to one reversible character. Retain
//! its exact source spelling until the writer explicitly changes completion.
use super::{Page, byte};

#[derive(Debug)]
pub(super) struct Task {
    pub line: std::ops::Range<usize>,
    pub marker: usize,
    pub done: bool,
}

fn checkbox(body: &str) -> Option<bool> {
    match body.as_bytes() {
        [b'[', state @ (b'x' | b'X' | b' '), b']', b' ', ..] => Some(*state != b' '),
        _ => None,
    }
}

// Bullets collapse into the checkbox. A number stays visible and editable,
// so only the three state characters collapse for an ordered item.
pub(super) fn prefix(line: &str) -> Option<(usize, bool)> {
    let digits = line.bytes().take(10).take_while(u8::is_ascii_digit).count();
    let offset = match (digits, line.as_bytes().get(digits)?) {
        (0, b'-' | b'+' | b'*') => 0,
        (1..=9, b'.' | b')') => digits + 2,
        _ => return None,
    };
    let body = line[digits + 1..].strip_prefix(' ')?;
    Some((offset, checkbox(body)?))
}

impl Page {
    /// Marker and state for a selection wholly on one projected task line.
    pub fn task_at(&self, [a, b]: [usize; 2]) -> Option<(usize, bool)> {
        if a.max(b) >= self.positions.len() {
            return None;
        }
        let index = self
            .tasks
            .partition_point(|task| task.line.start <= a.min(b))
            .checked_sub(1)?;
        let task = &self.tasks[index];
        (a.max(b) <= task.line.end).then_some((task.marker, task.done))
    }

    pub fn toggle_task(&self, raw: &str, selection: [usize; 2]) -> Option<(String, [usize; 2])> {
        let (marker, done) = self.task_at(selection)?;
        let start = byte(raw, self.source(marker));
        let body = if raw[start..].starts_with('[') {
            start
        } else {
            let (0, _) = prefix(&raw[start..])? else {
                return None;
            };
            start + 2
        };
        if checkbox(&raw[body..])? != done {
            return None;
        }
        let mut next = raw.to_owned();
        next.replace_range(body + 1..body + 2, if done { " " } else { "x" });
        let parsed = Self::parse(&next).ok()?;
        let mut expected = self.text.clone();
        expected.replace_range(
            byte(&expected, marker)..byte(&expected, marker + 1),
            if done { "☐" } else { "☑" },
        );
        (parsed.text == expected).then_some((next, selection))
    }
}

#[cfg(test)]
mod tests {
    use super::Page;

    #[test]
    fn task_history_preserves_authored_spelling_links_and_line_endings() {
        let raw = "+ [X] **Sea** [café](map.md \"潮\")\r\n\r\nTail.\r\n";
        let page = Page::parse(raw).unwrap();
        assert_eq!(page.text, "☑ Sea café\n\nTail.\n");
        assert_eq!(page.selection([0, 1]), [0, 5]);
        assert_eq!(page.task_at([10, 2]), Some((0, true)));
        assert_eq!(page.task_at([10, 11]), None);
        assert_eq!(
            page.toggle_task(raw, [2, 10]).unwrap().0,
            raw.replace("[X]", "[ ]")
        );
        let (new, caret) = page.block_return(raw, 10).unwrap();
        assert_eq!(new, raw.replacen("\r\n", "\r\n+ [ ] \r\n", 1));
        assert_eq!(caret, [13; 2]);
        let blank = Page::parse(&new).unwrap();
        assert_eq!(blank.task_at(caret), Some((11, false)));
        assert_eq!(
            blank.block_return(&new, 13).unwrap().0,
            raw.replacen("\r\n", "\r\n\r\n\r\n", 1)
        );
    }

    #[test]
    fn editing_indented_tasks_cannot_write_display_markers_over_source() {
        let original = "  - [X] tea\n  - [ ] lime";
        let mut raw = original.to_owned();
        let page = Page::parse(original).unwrap();
        assert_eq!(page.text, "  ☑ tea\n  ☐ lime");
        assert_eq!(page.word_count(), 2);
        assert_eq!(
            page.block_return(original, 7).unwrap().0,
            "  - [X] tea\n  - [ ] \n  - [ ] lime"
        );
        assert!(!page.replace(&mut raw, "  ☐ coffee\n  ☐ pear", 19));
        assert_eq!(raw, original);
        assert!(page.replace(&mut raw, "  ☑ tea\n  ☐ time", 13));
        assert_eq!(raw, original.replace("lime", "time"));
    }

    #[test]
    fn only_unambiguous_checklists_offer_completion() {
        for raw in [
            "☐ Plain",
            "- [x](target)",
            "- [x] label\n\n[x]: destination",
            "- [ ] first\n  continued",
            "- [x] parent\n  - [ ] child\n    continued",
            "    - [x] code",
            "- [ ]missing space",
        ] {
            let page = Page::parse(raw).unwrap();
            assert!(page.tasks.is_empty(), "{raw:?}");
        }
        let raw = "* [x] 海\\*\n* [ ] **mist**";
        let page = Page::parse(raw).unwrap();
        assert_eq!(page.text, "☑ 海*\n☐ mist");
        assert_eq!(
            page.toggle_task(raw, [9; 2]).unwrap().0,
            raw.replace("[ ]", "[x]")
        );
        assert_eq!(
            page.block_return(raw, 9).unwrap().0,
            "* [x] 海\\*\n* [ ] **mi**\n* [ ] **st**"
        );
    }

    #[test]
    fn mixed_children_edit_without_adopting_siblings() {
        let raw = "- Parent\r\n  + [X] **Sea** [café](map.md \"潮\")\r\n  + Note\r\n\r\nTail.\r\n";
        let page = Page::parse(raw).unwrap();
        assert_eq!(page.text, "• Parent\n  ☑ Sea café\n  • Note\n\nTail.\n");
        assert_eq!(
            page.toggle_task(raw, [21, 11]).unwrap().0,
            raw.replace("[X]", "[ ]")
        );
        let (added, at) = page.block_return(raw, 21).unwrap();
        assert_eq!(added, raw.replace("  + Note", "  + [ ] \r\n  + Note"));
        assert_eq!(at, [26; 2]);
        assert!(
            Page::parse(&added)
                .unwrap()
                .block_return(&added, 26)
                .is_none()
        );
        assert_eq!(
            page.block_return(raw, 14).unwrap().0,
            raw.replace("Sea", "S**\r\n  + [ ] **ea")
        );
        assert_eq!(
            page.block_return(raw, 30).unwrap().0,
            raw.replace("Note", "Note\r\n  + ")
        );
    }

    #[test]
    fn parent_return_skips_subtree_and_nested_exit_follows_parent_style() {
        for (parent, sibling) in [
            ("- [X] Parent", "- [ ] "),
            ("- Parent", "- "),
            ("8. Parent", "9. "),
        ] {
            let indent = if parent.starts_with('8') { "   " } else { "  " };
            let raw = format!("{parent}\r\n{indent}* [x] 海\r\n\r\nTail");
            let page = Page::parse(&raw).unwrap();
            let end = page.text.find("\n\n").unwrap();
            let at = page.text[..end].chars().count();
            let (added, caret) = page.block_return(&raw, at).unwrap();
            let (lifted, _) = Page::parse(&added)
                .unwrap()
                .block_return(&added, caret[1])
                .unwrap();
            let expected = raw.replace("\r\n\r\n", &format!("\r\n{sibling}\r\n\r\n"));
            assert_eq!(lifted, expected);
            if parent.contains("[X]") {
                let (next, caret) = page.block_return(&raw, 8).unwrap();
                assert_eq!(next, expected);
                assert_eq!(caret, [at + 3; 2]);
                assert!(page.block_return(&raw, 5).is_none());
            }
        }
    }

    #[test]
    fn numbered_tasks_keep_their_number_outside_the_atomic_box() {
        let raw = "09) [X] **Sea** [café](map.md \"潮\")\r\n\r\nTail.\r\n";
        let page = Page::parse(raw).unwrap();
        assert_eq!(page.text, "09) ☑ Sea café\n\nTail.\n");
        assert_eq!(page.word_count(), 3);
        assert_eq!(page.selection([4, 5]), [4, 7]);
        assert_eq!(page.task_at([14, 0]), Some((4, true)));
        assert_eq!(
            page.toggle_task(raw, [0, 0]).unwrap().0,
            raw.replace("[X]", "[ ]")
        );
        assert!(page.block_return(raw, 5).is_none());
        let (next, caret) = page.block_return(raw, 14).unwrap();
        assert_eq!(next, raw.replacen("\r\n", "\r\n10) [ ] \r\n", 1));
        assert_eq!(caret, [21; 2]);
        let blank = Page::parse(&next).unwrap();
        assert_eq!(
            blank.block_return(&next, 21).unwrap().0,
            raw.replacen("\r\n", "\r\n\r\n\r\n", 1)
        );
        let (split, at) = page.block_return(raw, 7).unwrap();
        assert_eq!(split, raw.replace("Sea", "S**\r\n10) [ ] **ea"));
        assert_eq!(at, [14; 2]);
    }

    #[test]
    fn numbered_task_siblings_preserve_children_and_decline_unsafe_moves() {
        let raw = "9. [x] Main\n   - [ ] first\n   - note\n10. Last";
        let page = Page::parse(raw).unwrap();
        assert_eq!(page.text, "9. ☑ Main\n   ☐ first\n   • note\n10. Last");
        assert_eq!(
            page.block_return(raw, 9).unwrap().0,
            raw.replace("10. Last", "10. [ ] \n10. Last")
        );
        assert!(page.block_return(raw, 8).is_none());
        let raw = "- Parent\n  1. [ ] tea";
        let page = Page::parse(raw).unwrap();
        let (next, caret) = page.block_return(raw, page.text.chars().count()).unwrap();
        assert_eq!(next, "- Parent\n  1. [ ] tea\n  2. [ ] ");
        assert_eq!(
            Page::parse(&next)
                .unwrap()
                .block_return(&next, caret[0])
                .unwrap()
                .0,
            "- Parent\n  1. [ ] tea\n- "
        );
        for (raw, sibling) in [("009. [X] tea", "010. [ ] "), ("9) [ ] water", "10) [ ] ")] {
            let page = Page::parse(raw).unwrap();
            let (next, at) = page.block_return(raw, page.text.chars().count()).unwrap();
            assert_eq!(next, format!("{raw}\n{sibling}"));
            let continued = Page::parse(&next).unwrap();
            assert_eq!(at, [continued.text.chars().count(); 2]);
        }
        let raw = "999999999. [ ] tea";
        let page = Page::parse(raw).unwrap();
        assert!(page.block_return(raw, page.text.chars().count()).is_none());
        for raw in [
            "1. [x] link\n\n[x]: map.md",
            "1. [ ] first\n   continued",
            "    1. [ ] literal",
            "1. [x](url)",
            "1. [ ]no space",
        ] {
            assert!(Page::parse(raw).unwrap().tasks.is_empty(), "{raw}");
        }
    }
}
