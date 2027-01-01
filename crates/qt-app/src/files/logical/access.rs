//! Keep egui's source offsets while exposing a separate AccessKit run for
//! each change in direction. AccessKit measures RTL cells from the right.
use egui::{Context, Event, FullOutput, Id, RawInput, accesskit::*};
use std::{collections::HashMap, ops::Range};

#[derive(Default)]
pub(super) struct Directions {
    pub(super) editors: HashMap<NodeId, (Vec<Range<usize>>, Option<usize>)>,
    incoming: HashMap<NodeId, (NodeId, NodeId, Range<usize>)>,
}

struct Part {
    id: NodeId,
    range: Range<usize>,
    node: Node,
}

impl egui::Plugin for Directions {
    fn debug_name(&self) -> &'static str {
        "Editor text direction"
    }

    fn input_hook(&mut self, _: &Context, input: &mut RawInput) {
        for event in &mut input.events {
            let Event::AccessKitActionRequest(request) = event else {
                continue;
            };
            if request.target_tree != TreeId::ROOT {
                continue;
            }
            if let Some(ActionData::SetTextSelection(selection)) = &mut request.data {
                for pos in [&mut selection.anchor, &mut selection.focus] {
                    if let Some((owner, original, range)) = self.incoming.get(&pos.node)
                        && request.target_node == *owner
                        && pos.character_index <= range.len()
                    {
                        pos.node = *original;
                        pos.character_index += range.start;
                    }
                }
            }
        }
    }

    fn output_hook(&mut self, _: &Context, output: &mut FullOutput) {
        let editors = std::mem::take(&mut self.editors);
        let Some(tree) = &mut output.platform_output.accesskit_update else {
            return;
        };
        if tree.tree_id != TreeId::ROOT {
            return;
        }
        // A frame without a published tree keeps the last accessible nodes.
        // egui normally replaces its whole root tree on each enabled frame.
        if tree.tree.is_some() {
            self.incoming.clear();
        } else {
            let changed: std::collections::HashSet<_> =
                tree.nodes.iter().map(|(id, _)| *id).collect();
            self.incoming
                .retain(|_, (owner, _, _)| !changed.contains(owner));
        }
        if editors.is_empty() {
            return;
        }
        let indices: HashMap<_, _> = tree
            .nodes
            .iter()
            .enumerate()
            .map(|(i, (id, _))| (*id, i))
            .collect();
        let mut replacements = HashMap::new();
        for (owner, (words, caret)) in editors {
            let Some(&index) = indices.get(&owner) else {
                continue;
            };
            let parent = &tree.nodes[index].1;
            let mut children = Vec::new();
            let mut selection = parent.text_selection().copied();
            let mut offset = 0;
            let mut linked = None;
            for &id in parent.children() {
                let Some(&idx) = indices.get(&id) else {
                    children.push(id);
                    continue;
                };
                let node = &tree.nodes[idx].1;
                let start = offset;
                offset += node.character_lengths().len();
                // Use actual child lengths, including newlines and egui's
                // chunk boundaries. A native selection always takes priority.
                if selection.is_none()
                    && node.role() == Role::TextRun
                    && let Some(at) = caret
                    && (start..=offset).contains(&at)
                    // After a hard break, egui puts the caret on the next
                    // row, even when the final row is empty.
                    && !(at == offset && node.value().is_some_and(|s| s.ends_with('\n')))
                {
                    let pos = TextPosition {
                        node: id,
                        character_index: at - start,
                    };
                    selection = Some(TextSelection {
                        anchor: pos,
                        focus: pos,
                    });
                }
                let lo = words.partition_point(|r| r.end <= start);
                let hi = words.partition_point(|r| r.start < offset);
                if hi <= lo || node.role() != Role::TextRun {
                    children.push(id);
                    continue;
                }
                // Build a cross-chunk cell index only for a verified word
                // crossing egui's 255-character run boundary.
                let chunks = if words[lo].start < start || words[hi - 1].end > offset {
                    linked
                        .get_or_insert_with(|| {
                            let mut chunks = Vec::new();
                            let mut base = 0;
                            for child in parent.children() {
                                if let Some(&idx) = indices.get(child) {
                                    let node = &tree.nodes[idx].1;
                                    if node.previous_on_line().is_some()
                                        || node.next_on_line().is_some()
                                    {
                                        chunks.push((base, node));
                                    }
                                    base += node.character_lengths().len();
                                }
                            }
                            chunks
                        })
                        .as_slice()
                } else {
                    &[]
                };
                let Some(parts) = split(id, node, start, &words[lo..hi], chunks) else {
                    children.push(id);
                    continue;
                };
                if let Some(s) = &mut selection {
                    for pos in [&mut s.anchor, &mut s.focus] {
                        if pos.node == id
                            && let Some(part) = parts
                                .iter()
                                .filter(|p| {
                                    (p.range.start..=p.range.end).contains(&pos.character_index)
                                })
                                .max_by_key(|p| {
                                    p.node.text_direction() == Some(TextDirection::RightToLeft)
                                })
                        {
                            pos.node = part.id;
                            pos.character_index -= part.range.start;
                        }
                    }
                }
                for p in &parts {
                    children.push(p.id);
                    self.incoming.insert(p.id, (owner, id, p.range.clone()));
                }
                replacements.insert(id, parts);
            }
            let parent = &mut tree.nodes[index].1;
            parent.set_children(children);
            if let Some(s) = selection {
                parent.set_text_selection(s);
            }
        }
        if replacements.is_empty() {
            return;
        }
        // Remap links on both split and unchanged neighbours. No chunk may
        // point at one of the original nodes that is being replaced.
        let ends: HashMap<_, _> = replacements
            .iter()
            .filter_map(|(&id, parts)| Some((id, (parts.first()?.id, parts.last()?.id))))
            .collect();
        for (id, node) in std::mem::take(&mut tree.nodes) {
            if let Some(parts) = replacements.remove(&id) {
                tree.nodes.extend(parts.into_iter().map(|p| (p.id, p.node)));
            } else {
                tree.nodes.push((id, node));
            }
        }
        for (_, node) in &mut tree.nodes {
            if let Some((first, _)) = node.next_on_line().and_then(|id| ends.get(&id)) {
                node.set_next_on_line(*first);
            }
            if let Some((_, last)) = node.previous_on_line().and_then(|id| ends.get(&id)) {
                node.set_previous_on_line(*last);
            }
        }
    }
}

fn cell(chunks: &[(usize, &Node)], index: usize) -> Option<(f64, f32)> {
    let at = chunks
        .partition_point(|(start, _)| *start <= index)
        .checked_sub(1)?;
    let (base, node) = chunks[at];
    let local = index - base;
    Some((
        node.bounds()?.x0 + f64::from(*node.character_positions()?.get(local)?),
        *node.character_widths()?.get(local)?,
    ))
}

fn split(
    id: NodeId,
    node: &Node,
    start: usize,
    words: &[Range<usize>],
    chunks: &[(usize, &Node)],
) -> Option<Vec<Part>> {
    let lengths = node.character_lengths();
    let positions = node.character_positions()?;
    let widths = node.character_widths()?;
    let bounds = node.bounds()?;
    let value = node.value()?;
    if lengths.len() != positions.len() || lengths.len() != widths.len() {
        return None;
    }
    let mut parts: Vec<Part> = vec![];
    let mut byte = 0;
    let mut add = |range: Range<usize>, word: Option<&Range<usize>>| -> Option<()> {
        if range.is_empty() {
            return Some(());
        }
        let mut pos = positions[range.clone()].to_vec();
        let mut advances = widths[range.clone()].to_vec();
        if let Some(word) = word
            && (word.start < start || word.end > start + lengths.len())
        {
            // Source cells in this fragment correspond to the reflected
            // interval of the entire word, possibly in a neighbouring node.
            let visual = word.start + (word.end - (start + range.end));
            for (i, (x, w)) in pos.iter_mut().zip(&mut advances).enumerate() {
                let (absolute, width) = cell(chunks, visual + i)?;
                *x = (absolute - bounds.x0) as f32;
                *w = width;
            }
        }
        let left = *pos.first()?;
        let right = pos.last()? + advances.last()?;
        let mut n = node.clone();
        let lens = &lengths[range.clone()];
        let end = byte + lens.iter().map(|&n| usize::from(n)).sum::<usize>();
        n.set_value(value.get(byte..end)?.to_owned());
        byte = end;
        n.set_bounds(Rect {
            x0: bounds.x0 + f64::from(left),
            x1: bounds.x0 + f64::from(right),
            ..bounds
        });
        n.set_character_lengths(lens.to_vec());
        n.set_word_starts(
            node.word_starts()
                .iter()
                .map(|&x| usize::from(x))
                .filter(|x| range.contains(x))
                .map(|x| (x - range.start) as u8)
                .collect::<Vec<_>>(),
        );
        if word.is_some() {
            n.set_text_direction(TextDirection::RightToLeft);
            for (x, w) in pos.iter_mut().zip(&advances) {
                *x = right - (*x + *w);
            }
            pos.reverse();
            advances.reverse();
        } else {
            for x in &mut pos {
                *x -= left;
            }
        }
        n.set_character_positions(pos);
        n.set_character_widths(advances);
        let part_id = Id::new(("direction", id, range.start)).accesskit_id();
        if let Some(prev) = parts.last_mut() {
            prev.node.set_next_on_line(part_id);
            n.set_previous_on_line(prev.id);
        }
        parts.push(Part {
            id: part_id,
            range,
            node: n,
        });
        Some(())
    };
    let mut from = 0;
    for word in words {
        let lo = word.start.saturating_sub(start);
        let hi = (word.end - start).min(lengths.len());
        add(from..lo, None)?;
        add(lo..hi, Some(word))?;
        from = hi;
    }
    add(from..lengths.len(), None)?;
    (byte == value.len()).then_some(parts)
}
