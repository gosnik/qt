//! Disposable index over the top-left corners of scene cards. Query in world
//! space so zoom and pan never rebuild the manuscript layout.
use super::*;
use std::sync::{Arc, LazyLock, Weak};

pub(super) const CARD: Vec2 = Vec2::new(186., 72.);

#[derive(Default)]
pub(super) struct Cache {
    book: Weak<qt_novel::Book>,
    kind: Option<Kind>,
    data: Option<Index>,
    waiting: Option<async_channel::Receiver<Index>>,
}

pub(super) struct Index {
    pub points: Vec<Vec2>,
    pub by_id: HashMap<String, usize>,
    rows: BTreeMap<i64, BTreeMap<i64, Vec<usize>>>,
}

struct Job {
    book: Arc<qt_novel::Book>,
    kind: Kind,
    positions: BTreeMap<String, Vec2>,
    result: async_channel::Sender<Index>,
}

// Large views share a bounded layout worker. Closing a tab drops its receiver.
// Superseded jobs skip the computation if they have not started yet.
static WORKER: LazyLock<async_channel::Sender<Job>> = LazyLock::new(|| {
    let (tx, rx) = async_channel::bounded::<Job>(4);
    std::thread::spawn(move || {
        while let Ok(job) = rx.recv_blocking() {
            if !job.result.is_closed() {
                let data = Index::build(job.kind, &job.book.scenes, &job.positions);
                let _ = job.result.try_send(data);
            }
        }
    });
    tx
});

impl Cache {
    pub fn get(
        &mut self,
        kind: Kind,
        book: &Arc<qt_novel::Book>,
        positions: &BTreeMap<String, Vec2>,
    ) -> Option<&mut Index> {
        if self.kind != Some(kind) || !self.book.ptr_eq(&Arc::downgrade(book)) {
            *self = Self {
                book: Arc::downgrade(book),
                kind: Some(kind),
                ..Default::default()
            };
        }
        if let Some(rx) = &self.waiting {
            match rx.try_recv() {
                Ok(index) => self.data = Some(index),
                Err(async_channel::TryRecvError::Empty) => return None,
                Err(async_channel::TryRecvError::Closed) => {}
            }
            self.waiting = None;
        }
        if self.data.is_none() {
            if book.scenes.len() > 512 {
                // Only the UI submits jobs. Avoid copying positions on each
                // repaint while all worker slots are occupied.
                if WORKER.is_full() {
                    return None;
                }
                let (result, rx) = async_channel::bounded(1);
                if WORKER
                    .try_send(Job {
                        book: book.clone(),
                        kind,
                        positions: positions.clone(),
                        result,
                    })
                    .is_ok()
                {
                    self.waiting = Some(rx);
                }
                return None;
            }
            self.data = Some(Index::build(kind, &book.scenes, positions));
        }
        self.data.as_mut()
    }
}

fn cell(p: Vec2) -> (i64, i64) {
    ((p.x / 512.).floor() as i64, (p.y / 256.).floor() as i64)
}

impl Index {
    pub(super) fn build(
        kind: Kind,
        scenes: &[qt_novel::Scene],
        positions: &BTreeMap<String, Vec2>,
    ) -> Self {
        let points = Scenes::cards(positions, kind, scenes);
        let mut rows = BTreeMap::<i64, BTreeMap<i64, Vec<usize>>>::new();
        let mut by_id = HashMap::with_capacity(scenes.len());
        for (i, scene) in scenes.iter().enumerate() {
            let (x, y) = cell(points[i]);
            rows.entry(y).or_default().entry(x).or_default().push(i);
            by_id.insert(scene.id.clone(), i);
        }
        Self {
            points,
            rows,
            by_id,
        }
    }

    pub fn move_to(&mut self, i: usize, point: Vec2) {
        let (old_x, old_y) = cell(self.points[i]);
        let (x, y) = cell(point);
        self.points[i] = point;
        if (old_x, old_y) == (x, y) {
            return;
        }
        if let Some(row) = self.rows.get_mut(&old_y) {
            if let Some(bucket) = row.get_mut(&old_x) {
                bucket.retain(|index| *index != i);
                if bucket.is_empty() {
                    row.remove(&old_x);
                }
            }
            if row.is_empty() {
                self.rows.remove(&old_y);
            }
        }
        self.rows
            .entry(y)
            .or_default()
            .entry(x)
            .or_default()
            .push(i);
    }

    pub fn visible(&self, rect: egui::Rect) -> Vec<usize> {
        let mut hits = Vec::new();
        if !rect.is_positive() {
            return hits;
        }
        let (left, top) = cell(rect.min.to_vec2() - CARD);
        let (right, bottom) = cell(rect.max.to_vec2());
        for (_, row) in self.rows.range(top..=bottom) {
            for (_, bucket) in row.range(left..=right) {
                hits.extend(
                    bucket
                        .iter()
                        .copied()
                        .filter(|&i| self.bounds(i).intersects(rect)),
                );
            }
        }
        hits.sort_unstable();
        hits
    }
    fn bounds(&self, i: usize) -> egui::Rect {
        egui::Rect::from_min_size(self.points[i].to_pos2(), CARD)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Rect, pos2};
    use std::{hint::black_box, time::Instant};

    fn scenes(n: usize) -> Vec<qt_novel::Scene> {
        (0..n)
            .map(|i| qt_novel::Scene {
                id: format!("scene-{i}"),
                chapter: format!("Chapter {}", i / 100),
                day: ((i % 100) / 2) as i32,
                title: format!("A scene {i}"),
                ..Default::default()
            })
            .collect()
    }
    fn scan(index: &Index, rect: Rect) -> Vec<usize> {
        (0..index.points.len())
            .filter(|&i| index.bounds(i).intersects(rect))
            .collect()
    }
    #[test]
    fn viewport_matches_scan_after_moves_reordering_and_replacement() {
        let mut rows = scenes(400);
        rows[399].day = i32::MAX;
        rows[0].day = i32::MIN;
        let mut positions = BTreeMap::new();
        let mut book = Arc::new(qt_novel::Book {
            scenes: rows,
            ..Default::default()
        });
        let mut cache = Cache::default();
        for kind in [Kind::Timeline, Kind::Canvas] {
            let index = cache.get(kind, &book, &positions).unwrap();
            for (i, p) in [
                (71, vec2(-520., -256.)),
                (198, vec2(-520., -256.)),
                (71, vec2(-510., -230.)),
                (9, vec2(511., 255.)),
                (9, vec2(513., 257.)),
            ] {
                index.move_to(i, p);
                for x in [-697., -512., -341., 0., 512., 698.] {
                    let rect = Rect::from_min_size(pos2(x, -200.), vec2(191., 470.));
                    assert_eq!(index.visible(rect), scan(index, rect));
                }
            }
        }
        positions.insert("scene-0".into(), vec2(-28., 314.));
        Arc::make_mut(&mut book).scenes.reverse();
        let index = cache.get(Kind::Canvas, &book, &positions).unwrap();
        assert_eq!(index.by_id["scene-0"], 399);
        assert_eq!(index.points[399], vec2(-28., 314.));
    }

    #[test]
    #[ignore = "CPU timing harness · run with --ignored --nocapture"]
    fn scene_viewport_benchmark() {
        for n in [1_000, 10_000, 100_000] {
            let scenes = scenes(n);
            for kind in [Kind::Timeline, Kind::Canvas] {
                let positions = BTreeMap::new();
                let start = Instant::now();
                let index = Index::build(kind, &scenes, &positions);
                let cold = start.elapsed();
                let mut indexed = Vec::new();
                let mut scanned = Vec::new();
                let mut total = 0;
                for i in 0..105 {
                    let rect = Rect::from_min_size(
                        pos2((i * 37 % 1000) as f32, (i * 31 % 800) as f32),
                        vec2(1280., 720.),
                    );
                    let start = Instant::now();
                    let expected = black_box(scan(&index, rect));
                    let scan_elapsed = start.elapsed();
                    let start = Instant::now();
                    let visible = black_box(index.visible(rect));
                    let elapsed = start.elapsed();
                    assert_eq!(visible, expected);
                    if i >= 5 {
                        total += visible.len();
                        indexed.push(elapsed);
                        scanned.push(scan_elapsed);
                    }
                }
                indexed.sort_unstable();
                scanned.sort_unstable();
                eprintln!(
                    "{kind:?} {n} cold={cold:?} p95_index={:?} p95_scan={:?} visible={:.1}",
                    indexed[94],
                    scanned[94],
                    total as f64 / 100.
                );
            }
        }
    }
}
