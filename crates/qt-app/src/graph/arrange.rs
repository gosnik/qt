//! Stable, topology-aware placement for the graph canvas.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use egui::{Rect, Vec2, vec2};
use qt_runtime::workspace_graph::Graph;

/// Horizontal room for directional wires between two cards.
const COLUMN_GAP: f32 = 74.0;
const ROW_GAP: f32 = 35.0;

/// Arrange graph nodes in world coordinates.  Persisted positions are centers
/// and are deliberately never moved; only nodes without one are placed.
pub(super) fn diagram_layout(
    graph: &Graph,
    sizes: &[Vec2],
    saved: &BTreeMap<String, Vec2>,
) -> Vec<Vec2> {
    assert_eq!(
        graph.nodes.len(),
        sizes.len(),
        "every graph card needs a size"
    );
    let mut result = vec![Vec2::ZERO; graph.nodes.len()];
    let mut missing = Vec::new();
    for (index, node) in graph.nodes.iter().enumerate() {
        if let Some(&center) = saved.get(&node.id) {
            result[index] = center;
        } else {
            missing.push(index);
        }
    }
    if missing.is_empty() {
        return result;
    }

    let components = components(graph, &missing);
    let layouts: Vec<_> = components
        .iter()
        .map(|component| component_layout(graph, sizes, component))
        .collect();
    let placements = pack_components(&layouts);

    let mut occupied: Vec<_> = graph
        .nodes
        .iter()
        .enumerate()
        .filter_map(|(i, node)| {
            saved
                .get(&node.id)
                .map(|&center| card_rect(center, sizes[i]))
        })
        .collect();
    for ((nodes, local, bounds), placement) in layouts.iter().zip(placements) {
        let desired = placement - bounds.center().to_vec2();
        // The packing pass already separates components. Only saved cards
        // can obstruct a fresh placement. Touching gap boundaries are valid.
        let offset = if saved.is_empty() {
            desired
        } else {
            free_offset(nodes, local, sizes, desired, &occupied)
        };
        for (&index, &point) in nodes.iter().zip(local) {
            let center = point + offset;
            result[index] = center;
            occupied.push(card_rect(center, sizes[index]));
        }
    }

    // A fresh diagram should fit naturally around the camera origin.  Saved
    // cards are authored coordinates, so centering must not perturb them.
    if saved.is_empty() {
        let bounds = result
            .iter()
            .zip(sizes)
            .fold(Rect::NOTHING, |bounds, (&p, &size)| {
                bounds.union(card_rect(p, size))
            });
        let center = bounds.center().to_vec2();
        for point in &mut result {
            *point -= center;
        }
    }
    result
}

/// Weakly connected components keep unrelated functions from becoming one
/// exceptionally tall level-zero column.
fn components(graph: &Graph, missing: &[usize]) -> Vec<Vec<usize>> {
    let wanted: BTreeSet<_> = missing.iter().copied().collect();
    let mut neighbors = vec![Vec::new(); graph.nodes.len()];
    for edge in &graph.edges {
        if wanted.contains(&edge.from) && wanted.contains(&edge.to) {
            neighbors[edge.from].push(edge.to);
            neighbors[edge.to].push(edge.from);
        }
    }
    let mut seen = BTreeSet::new();
    let mut result = Vec::new();
    for &start in missing {
        if !seen.insert(start) {
            continue;
        }
        let mut pending = VecDeque::from([start]);
        let mut component = Vec::new();
        while let Some(node) = pending.pop_front() {
            component.push(node);
            for &next in &neighbors[node] {
                if seen.insert(next) {
                    pending.push_back(next);
                }
            }
        }
        component.sort_unstable();
        result.push(component);
    }
    result
}

/// Returns component node indexes, their local centers, and their local bounds.
fn component_layout(
    graph: &Graph,
    sizes: &[Vec2],
    nodes: &[usize],
) -> (Vec<usize>, Vec<Vec2>, Rect) {
    let members: BTreeSet<_> = nodes.iter().copied().collect();
    let mut incoming = BTreeMap::new();
    let mut outgoing: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for &node in nodes {
        incoming.insert(node, 0usize);
    }
    for edge in &graph.edges {
        if members.contains(&edge.from) && members.contains(&edge.to) && edge.from != edge.to {
            outgoing.entry(edge.from).or_default().push(edge.to);
            *incoming.get_mut(&edge.to).expect("component member") += 1;
        }
    }
    let mut queue: VecDeque<_> = nodes
        .iter()
        .copied()
        .filter(|node| incoming[node] == 0)
        .collect();
    let mut level = BTreeMap::new();
    let mut placed = BTreeSet::new();
    while let Some(node) = queue.pop_front() {
        placed.insert(node);
        let here = *level.entry(node).or_insert(0usize);
        for &next in outgoing.get(&node).into_iter().flatten() {
            level
                .entry(next)
                .and_modify(|n| *n = (*n).max(here + 1))
                .or_insert(here + 1);
            let count = incoming.get_mut(&next).expect("component member");
            *count -= 1;
            if *count == 0 {
                queue.push_back(next);
            }
        }
    }
    if placed.len() != nodes.len() {
        // A cyclic component has no topological entry.  Seed each unplaced
        // region deterministically and breadth-first through outgoing links;
        // back edges then remain readable return wires rather than blocking it.
        for &seed in nodes {
            if placed.contains(&seed) {
                continue;
            }
            let mut pending = VecDeque::from([(seed, 0usize)]);
            while let Some((node, depth)) = pending.pop_front() {
                if !placed.insert(node) {
                    continue;
                }
                level.entry(node).or_insert(depth);
                for &next in outgoing.get(&node).into_iter().flatten() {
                    if !placed.contains(&next) {
                        pending.push_back((next, depth + 1));
                    }
                }
            }
        }
    }
    let max_level = level.values().copied().max().unwrap_or(0);
    let mut columns = vec![Vec::new(); max_level + 1];
    for &node in nodes {
        columns[*level.get(&node).unwrap_or(&0)].push(node);
    }
    let widths: Vec<_> = columns
        .iter()
        .map(|column| column.iter().map(|&node| sizes[node].x).fold(0.0, f32::max))
        .collect();
    let mut x = 0.0;
    let mut points = BTreeMap::new();
    for (column, &width) in columns.iter().zip(&widths) {
        let height: f32 = column.iter().map(|&node| sizes[node].y).sum::<f32>()
            + ROW_GAP * column.len().saturating_sub(1) as f32;
        let mut y = -height * 0.5;
        for &node in column {
            y += sizes[node].y * 0.5;
            points.insert(node, vec2(x + width * 0.5, y));
            y += sizes[node].y * 0.5 + ROW_GAP;
        }
        x += width + COLUMN_GAP;
    }
    let ordered: Vec<_> = nodes.to_vec();
    let local: Vec<_> = ordered.iter().map(|node| points[node]).collect();
    let bounds = ordered
        .iter()
        .zip(&local)
        .fold(Rect::NOTHING, |bounds, (&node, &point)| {
            bounds.union(card_rect(point, sizes[node]))
        });
    (ordered, local, bounds)
}

fn pack_components(layouts: &[(Vec<usize>, Vec<Vec2>, Rect)]) -> Vec<Vec2> {
    let area: f32 = layouts
        .iter()
        .map(|(_, _, bounds)| bounds.width() * bounds.height())
        .sum();
    let target_width = area.sqrt().max(1.0) * 1.5;
    let mut cursor = Vec2::ZERO;
    let mut row_height = 0.0;
    let mut result = Vec::with_capacity(layouts.len());
    for (_, _, bounds) in layouts {
        let size = bounds.size();
        if cursor.x > 0.0 && cursor.x + size.x > target_width {
            cursor.x = 0.0;
            cursor.y += row_height + ROW_GAP;
            row_height = 0.0;
        }
        result.push(cursor + size * 0.5);
        cursor.x += size.x + COLUMN_GAP;
        row_height = row_height.max(size.y);
    }
    result
}

fn free_offset(
    nodes: &[usize],
    local: &[Vec2],
    sizes: &[Vec2],
    desired: Vec2,
    occupied: &[Rect],
) -> Vec2 {
    let clear = |offset: Vec2| {
        nodes.iter().zip(local).all(|(&node, &point)| {
            let card = card_rect(point + offset, sizes[node])
                .expand2(vec2(COLUMN_GAP * 0.5 - 0.1, ROW_GAP * 0.5 - 0.1));
            occupied
                .iter()
                .all(|other| !card.intersects(other.expand2(vec2(COLUMN_GAP * 0.5, ROW_GAP * 0.5))))
        })
    };
    if clear(desired) {
        return desired;
    }
    let step = vec2(COLUMN_GAP, ROW_GAP.max(24.0));
    for ring in 1..=256 {
        for dy in -ring..=ring {
            for dx in [-ring, ring] {
                let candidate = desired + vec2(dx as f32 * step.x, dy as f32 * step.y);
                if clear(candidate) {
                    return candidate;
                }
            }
        }
        for dx in (-ring + 1)..ring {
            for dy in [-ring, ring] {
                let candidate = desired + vec2(dx as f32 * step.x, dy as f32 * step.y);
                if clear(candidate) {
                    return candidate;
                }
            }
        }
    }
    desired
}

fn card_rect(center: Vec2, size: Vec2) -> Rect {
    Rect::from_center_size(center.to_pos2(), size)
}

#[cfg(test)]
mod tests {
    use super::*;
    use qt_runtime::workspace_graph::{Edge, Node};

    fn graph(count: usize, edges: &[(usize, usize)]) -> Graph {
        Graph {
            nodes: (0..count)
                .map(|i| Node {
                    id: format!("n{i}"),
                    label: format!("n{i}"),
                    kind: "function".into(),
                    path: None,
                })
                .collect(),
            edges: edges
                .iter()
                .enumerate()
                .map(|(i, &(from, to))| Edge {
                    id: format!("e{i}"),
                    from,
                    to,
                    label: String::new(),
                })
                .collect(),
            truncated: false,
        }
    }

    #[test]
    fn disconnected_nodes_form_a_grid_not_a_tall_column() {
        let graph = graph(24, &[]);
        let points = diagram_layout(&graph, &[vec2(212., 86.); 24], &BTreeMap::new());
        let xs: BTreeSet<_> = points.iter().map(|p| p.x.round() as i32).collect();
        let ys: BTreeSet<_> = points.iter().map(|p| p.y.round() as i32).collect();
        assert!(xs.len() > 2 && ys.len() > 2);
        assert!(ys.len() < 12);
    }

    #[test]
    fn saved_centers_are_immutable_and_new_cards_clear_them() {
        let graph = graph(3, &[(0, 1), (1, 2)]);
        let saved = BTreeMap::from([(String::from("n1"), vec2(0., 0.))]);
        let sizes = vec![vec2(134., 36.); 3];
        let points = diagram_layout(&graph, &sizes, &saved);
        assert_eq!(points[1], Vec2::ZERO);
        for (i, point) in points.iter().enumerate().filter(|(i, _)| *i != 1) {
            assert!(!card_rect(*point, sizes[i]).intersects(card_rect(Vec2::ZERO, sizes[1])));
        }
    }

    #[test]
    fn cyclic_component_receives_distinct_positions() {
        let graph = graph(3, &[(0, 1), (1, 2), (2, 0)]);
        let points = diagram_layout(&graph, &[vec2(212., 86.); 3], &BTreeMap::new());
        assert_ne!(points[0], points[1]);
        assert_ne!(points[1], points[2]);
        assert_ne!(points[0], points[2]);
    }
}
