use super::{Format, Mark, Page, Range, byte};

fn allowed(target: &str) -> bool {
    if target.is_empty()
        || target.starts_with('/')
        // Markdown decodes character references before resolving URLs.
        || target.split('&').skip(1).any(|s| s.split_once(';').is_some_and(|(name,_)|
            name.starts_with('#') || name.chars().all(|c| c.is_ascii_alphanumeric())))
        || target.contains(['\\', '<', '>', '"', '\'', '[', ']', '`', '|'])
        || target.trim() != target
        || target.chars().any(|c| c.is_control() || (c != ' ' && c.is_whitespace()))
    {
        return false;
    }
    if !target.contains(':') {
        return target != "#" && !target.contains("&#");
    }
    if target.contains(' ') {
        return false;
    }
    let Some((scheme, rest)) = target.split_once("://") else {
        return false;
    };
    (scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https"))
        && !rest.starts_with('/')
        && !rest
            .split(['/', '?', '#'])
            .next()
            .unwrap_or_default()
            .contains('@')
        && url::Url::parse(target).is_ok_and(|u| u.host().is_some())
}

// A destination in angle brackets may contain spaces and literal parentheses.
// Leave the user's existing brackets outside the replacement range.
fn destination(target: &str, already_bracketed: bool) -> String {
    if !already_bracketed && target.contains([' ', '(', ')']) {
        format!("<{target}>")
    } else {
        target.to_owned()
    }
}

// Only splice the destination token. Brackets, optional angle delimiters,
// whitespace and the author's title remain byte-for-byte intact.
fn token(raw: &str, mark: &Mark) -> Option<Range<usize>> {
    if mark.inner.start != mark.outer.start + 1 {
        return None;
    }
    let mut start = byte(raw, mark.inner.end);
    let suffix = raw
        .get(start..byte(raw, mark.outer.end))?
        .strip_prefix("](")?
        .strip_suffix(')')?;
    start += 2;
    let target = if let Some(rest) = suffix.strip_prefix('<') {
        start += 1;
        rest.split_once('>')?.0
    } else {
        suffix
            .split_whitespace()
            .next()
            .filter(|s| suffix.starts_with(s))?
    };
    allowed(target).then_some(start..start + target.len())
}

impl Page {
    fn selected_link(&self, lo: usize, hi: usize) -> Option<&Mark> {
        let mut matches = self
            .marks
            .iter()
            .filter(|m| m.format == Format::Link && lo >= m.visible.start && hi <= m.visible.end);
        let link = matches.next()?;
        matches.next().is_none().then_some(link)
    }

    pub fn inline_link<'a>(&self, raw: &'a str, [a, b]: [usize; 2]) -> Option<&'a str> {
        let link = self.selected_link(a.min(b), a.max(b))?;
        raw.get(token(raw, link)?)
    }

    pub fn set_link(&self, raw: &str, [a, b]: [usize; 2], target: Option<&str>) -> Option<String> {
        let (lo, hi) = (a.min(b), a.max(b));
        if hi >= self.positions.len() || target.is_some_and(|t| !allowed(t)) {
            return None;
        }
        let current = Self::parse(raw).ok()?;
        if current.text != self.text
            || current.positions != self.positions
            || current.marks != self.marks
        {
            return None;
        }
        let mut next = raw.to_owned();
        let link = self.selected_link(lo, hi);
        let affected = if let Some(m) = link {
            let dest = token(raw, m)?;
            if let Some(t) = target {
                if raw.get(dest.clone())? != t {
                    let bracketed = raw[..dest.start].ends_with('<');
                    next.replace_range(dest, &destination(t, bracketed));
                }
            } else {
                next.replace_range(
                    byte(raw, m.outer.start)..byte(raw, m.outer.end),
                    &raw[byte(raw, m.inner.start)..byte(raw, m.inner.end)],
                );
            }
            m.visible.clone()
        } else {
            let t = target?;
            if lo == hi {
                return None;
            }
            let mut span = self.source(lo)..self.source_end(hi - 1);
            for m in &self.marks {
                if m.visible.start >= hi
                    || m.visible.end <= lo
                    || matches!(m.format, Format::Heading(_))
                {
                    continue;
                }
                if m.format == Format::Link {
                    return None;
                }
                if lo <= m.visible.start && hi >= m.visible.end {
                    span.start = span.start.min(m.outer.start);
                    span.end = span.end.max(m.outer.end);
                } else if lo < m.visible.start || hi > m.visible.end {
                    return None;
                }
            }
            let bytes = byte(raw, span.start)..byte(raw, span.end);
            let label = raw.get(bytes.clone())?;
            if !self.reviewable([span.start, span.end])
                || label.trim().is_empty()
                || label.contains(['[', ']', '\r', '\n', '`', '\\'])
                || raw[..bytes.start].ends_with('!')
            {
                return None;
            }
            next.replace_range(bytes, &format!("[{label}]({})", destination(t, false)));
            lo..hi
        };
        let result = Self::parse(&next).ok()?;
        let unchanged = |m: &&Mark| !(m.format == Format::Link && m.visible == affected);
        let signature = |m: &Mark| (m.format, m.visible.clone());
        if result.text != self.text
            || !self.marks.iter().filter(unchanged).map(signature).eq(result
                .marks
                .iter()
                .filter(unchanged)
                .map(signature))
        {
            return None;
        }
        let mut changed = result.marks.iter().filter(|m| !unchanged(m));
        if let Some(t) = target
            && next.get(token(&next, changed.next()?)?)? != t
        {
            return None;
        }
        changed.next().is_none().then_some(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reversible_unicode_and_titles() {
        let raw = "海 **Café** and [map](<a.md> \"Old chart\").\r\n";
        let page = Page::parse(raw).unwrap();
        let next = page.set_link(raw, [6, 2], Some("notes.md")).unwrap();
        assert_eq!(
            next,
            "海 [**Café**](notes.md) and [map](<a.md> \"Old chart\").\r\n"
        );
        let p = Page::parse(&next).unwrap();
        assert_eq!(p.inline_link(&next, [3, 3]), Some("notes.md"));
        assert_eq!(p.set_link(&next, [3, 3], None).unwrap(), raw);
        let url = "HTTPS://example.org/sea#bay";
        assert_eq!(
            p.set_link(&next, [12, 13], Some(url)).unwrap(),
            next.replace("a.md", url)
        );
    }
    #[test]
    fn named_drafts_and_parenthesized_urls_retain_titles_and_visible_text() {
        let raw = "海 **Café** and [map](old_(draft).md \"Old chart\").\r\n";
        let page = Page::parse(raw).unwrap();
        let local = "Chapters/Café (first draft).md";
        let url = "https://example.org/Sea_(novel)";
        let added = page.set_link(raw, [6, 2], Some(local)).unwrap();
        assert_eq!(
            added,
            raw.replace("**Café**", &format!("[**Café**](<{local}>)"))
        );
        let p = Page::parse(&added).unwrap();
        assert_eq!(p.inline_link(&added, [2, 6]), Some(local));
        let edited = p.set_link(&added, [3; 2], Some(url)).unwrap();
        assert_eq!(edited, added.replace(local, url));
        let q = Page::parse(&edited).unwrap();
        assert_eq!(q.inline_link(&edited, [3; 2]), Some(url));
        assert_eq!(q.set_link(&edited, [3; 2], None).unwrap(), raw);
        let old = page.inline_link(raw, [12; 2]).unwrap();
        assert_eq!(old, "old_(draft).md");
        assert_eq!(page.set_link(raw, [12; 2], Some(old)).unwrap(), raw);
        assert_eq!(
            page.set_link(raw, [12; 2], Some(local)).unwrap(),
            raw.replace(old, &format!("<{local}>"))
        );
    }

    #[test]
    fn rejects_ambiguous_and_unsafe_edits() {
        let raw = "sea [a](a.md)[b](b.md) ![boat](boat.png) `code`";
        let p = Page::parse(raw).unwrap();
        for bad in [
            "//host",
            "javascript:go",
            "javascript&colon;go",
            "&sol;&sol;host",
            "https://a@host",
            "https://",
            " x y",
            "x y ",
            "x\ty",
            "x\ny",
            "x> \"title\"",
            "https://example.org/x y",
            "http ://host",
            " <file>",
            " //host",
            "a)\n[other](b",
            "c:\\file",
        ] {
            assert!(p.set_link(raw, [0, 3], Some(bad)).is_none(), "{bad}");
        }
        for s in [[0, 5], [5, 5], [7, 9], [13, 15], [0, 0], [1, 99]] {
            assert!(p.set_link(raw, s, Some("ref.md")).is_none(), "{s:?}");
        }
        assert!(
            p.set_link(&raw.replace("sea", "bay"), [0, 3], Some("x"))
                .is_none()
        );
    }
}
