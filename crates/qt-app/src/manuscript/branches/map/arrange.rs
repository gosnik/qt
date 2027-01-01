use std::collections::{HashMap, VecDeque};

use qt_novel::{Book, StoryStructure};

/// Arrange real scenes by shortest distance from the entry, then manuscript order.
pub(super) fn columns(book: &Book, graph: &StoryStructure) -> Vec<Vec<usize>> {
    let indices: HashMap<_, _> = book
        .scenes
        .iter()
        .enumerate()
        .map(|(i, scene)| (scene.id.as_str(), i))
        .collect();
    let mut distances = vec![None; book.scenes.len()];
    let start = match graph.entry.as_deref() {
        Some(id) => indices.get(id).copied(),
        None => (!book.scenes.is_empty()).then_some(0),
    };
    let mut queue = VecDeque::new();
    if let Some(index) = start {
        distances[index] = Some(0usize);
        queue.push_back(index);
    }
    while let Some(index) = queue.pop_front() {
        let next = distances[index].expect("queued scene has a distance") + 1;
        if let Some(choices) = graph.choices.get(&book.scenes[index].id) {
            for choice in choices {
                if let Some(&target) = indices.get(choice.to.as_str())
                    && distances[target].is_none()
                {
                    distances[target] = Some(next);
                    queue.push_back(target);
                }
            }
        }
    }
    let layers = distances
        .iter()
        .flatten()
        .copied()
        .max()
        .map_or(0, |n| n + 1);
    let mut result = vec![Vec::new(); layers];
    let mut unreachable = Vec::new();
    for (index, distance) in distances.into_iter().enumerate() {
        if let Some(layer) = distance {
            result[layer].push(index);
        } else {
            unreachable.push(index);
        }
    }
    if !unreachable.is_empty() {
        result.push(unreachable);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use qt_novel::{Choice, Scene};

    #[test]
    fn shortest_layers_preserve_order_with_joins_cycles_and_missing_targets() {
        let book = Book {
            scenes: ["a", "b", "c", "d", "orphan"]
                .map(|id| Scene {
                    id: id.into(),
                    ..Scene::default()
                })
                .to_vec(),
            ..Book::default()
        };
        let choice = |to: &str| Choice {
            label: String::new(),
            to: to.into(),
            requires: Default::default(),
            rules: Default::default(),
            extra: Default::default(),
        };
        let mut graph = StoryStructure::default();
        graph.choices.insert(
            "a".into(),
            vec![choice("c"), choice("b"), choice("missing")],
        );
        graph.choices.insert("b".into(), vec![choice("d")]);
        graph
            .choices
            .insert("c".into(), vec![choice("d"), choice("a")]);
        assert_eq!(
            columns(&book, &graph),
            vec![vec![0], vec![1, 2], vec![3], vec![4]]
        );
        graph.entry = Some("d".into());
        assert_eq!(columns(&book, &graph), vec![vec![3], vec![0, 1, 2, 4]]);
        assert!(columns(&Book::default(), &StoryStructure::default()).is_empty());
    }
}
