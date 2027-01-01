//! A project owns one read per visible domain. A frame's first subscriber
//! advances the source. All other panes see exactly the same publication.
use super::{Arc, Domain, Files, Graph, Runtime, SourceRevision};
use crate::wake::Inbox;
use async_channel::{Receiver, TryRecvError};
use qt_runtime::workspace_graph;
use std::task::Waker;

type Reply = Receiver<Result<Graph, String>>;

#[derive(Default)]
pub struct Sources {
    wake: Option<Waker>,
    calls: Source,
    story: Source,
}

#[derive(Default)]
pub(super) struct Source {
    visible: bool,
    changes: Option<Inbox<()>>,
    requested: Option<SourceRevision>,
    pending: Option<Inbox<Result<Graph, String>>>,
    pub(super) graph: Option<Arc<Graph>>,
    pub(super) error: Option<String>,
    pub(super) refresh: bool,
}

impl Sources {
    pub(crate) fn listen(&mut self, wake: &Waker) {
        if self.wake.as_ref().is_none_or(|old| !old.will_wake(wake)) {
            self.wake = Some(wake.clone());
            // A new Portfolio region can start a read on the frame that
            // creates it. Replace any placeholder listeners on the next pass.
            if self.story.visible || self.calls.visible {
                wake.wake_by_ref();
            }
        }
    }

    pub(crate) fn begin(&mut self) {
        self.calls.visible = false;
        self.story.visible = false;
    }

    pub(crate) fn finish(&mut self) {
        for source in [&mut self.calls, &mut self.story] {
            if !source.visible {
                // Closing the last receiver also cancels queued runtime work.
                *source = Source::default();
            }
        }
    }

    pub(super) fn observe(
        &mut self,
        runtime: &Runtime,
        files: &Files,
        domain: Domain,
    ) -> &mut Source {
        if domain == Domain::Story && !self.story.visible {
            let events = self
                .story
                .changes
                .get_or_insert_with(|| workspace_graph::watch_story(runtime).into());
            let wake = self.wake.as_ref().unwrap_or(Waker::noop());
            if events.poll(wake).is_ok() {
                self.story.refresh = true;
                // Re-arm on the next frame, even if an older read is pending.
                wake.wake_by_ref();
            }
        }
        self.subscribe(
            domain,
            || match domain {
                Domain::Calls => runtime
                    .index_service()
                    .try_generation()
                    .map(SourceRevision::Index),
                Domain::Story => Some(SourceRevision::Notebook(files.notebook_revision())),
            },
            || workspace_graph::request(runtime, domain),
        )
    }

    /// Each visible Portfolio region owns one lens. The map drops the
    /// subscription when the region leaves the viewport or the lens changes.
    pub(crate) fn portfolio(
        &mut self,
        runtime: &Runtime,
        files: &Files,
        domain: Domain,
    ) -> Result<Option<&Graph>, &str> {
        self.begin();
        let source = self.observe(runtime, files, domain);
        match source.error.as_deref() {
            Some(error) => Err(error),
            None => Ok(source.graph.as_deref()),
        }
    }

    pub(super) fn subscribe(
        &mut self,
        domain: Domain,
        revision: impl FnOnce() -> Option<SourceRevision>,
        request: impl FnOnce() -> Reply,
    ) -> &mut Source {
        let source = match domain {
            Domain::Calls => &mut self.calls,
            Domain::Story => &mut self.story,
        };
        if !source.visible {
            source.visible = true;
            source.advance(
                revision(),
                request,
                self.wake.as_ref().unwrap_or(Waker::noop()),
            );
        }
        source
    }
}

impl Source {
    pub(super) fn current(&self) -> Option<&Graph> {
        if self.pending.is_some() || self.refresh || self.error.is_some() {
            return None;
        }
        self.graph.as_deref()
    }

    fn advance(
        &mut self,
        revision: Option<SourceRevision>,
        request: impl FnOnce() -> Reply,
        wake: &Waker,
    ) {
        // No stamp means the index publisher is busy. Keep the last known
        // revision and check again at the next visible frame.
        let changed = revision.is_some() && revision != self.requested;
        if let Some(rx) = &mut self.pending {
            let result = match rx.poll(wake) {
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Closed) => Err("Graph worker stopped. Refresh to retry.".into()),
                Ok(result) => result,
            };
            self.pending = None;
            if !changed && !self.refresh {
                match result {
                    Ok(graph) => {
                        self.error = None;
                        if self.graph.as_deref() != Some(&graph) {
                            self.graph = Some(Arc::new(graph));
                        }
                    }
                    Err(error) => self.error = Some(error),
                }
                return;
            }
        }
        if changed || self.refresh || (self.graph.is_none() && self.error.is_none()) {
            self.refresh = false;
            self.requested = revision.or(self.requested);
            self.pending = Some(request().into());
            wake.wake_by_ref();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::View;
    use super::*;
    use qt_runtime::workspace_graph::Node;

    fn graph(ids: &[&str]) -> Graph {
        Graph {
            nodes: ids
                .iter()
                .map(|id| Node {
                    id: id.to_string(),
                    label: id.to_string(),
                    kind: "function".into(),
                    path: None,
                })
                .collect(),
            edges: Vec::new(),
            truncated: false,
        }
    }

    #[test]
    fn cached_placement_tracks_stable_ids_after_reorder_and_resize() {
        use super::super::Layout;
        use egui::vec2;

        let pinned = vec2(119., 90.);
        let mut view = View {
            selected_id: Some("a".into()),
            ..Default::default()
        };
        view.positions.insert("a".into(), pinned);
        let first = Arc::new(graph(&["a", "b"]));
        let small = vec2(240., 180.);
        view.reconcile(&first);
        let layout = Layout::cached(&mut view.layout, &first, small, &view.positions);
        assert_eq!(layout.points[0], pinned);

        let next = Arc::new(graph(&["c", "a", "b"]));
        view.reconcile(&next);
        let layout = Layout::cached(&mut view.layout, &next, small, &view.positions);
        assert_eq!(layout.points.len(), 3);
        assert_eq!(layout.points[view.selected.unwrap()], pinned);
        let old_scale = layout.fit;
        let layout = Layout::cached(&mut view.layout, &next, vec2(1200., 900.), &view.positions);
        assert!(layout.fit > old_scale);
        assert_eq!(layout.points[1], pinned);
        let restored: View = serde_json::from_value(serde_json::to_value(&view).unwrap()).unwrap();
        assert!(restored.layout.is_none());
        assert_eq!(restored.positions["a"], pinned);
    }

    #[test]
    fn idle_reply_wakes_the_view_and_manual_refresh_recovers_a_failed_read() {
        use std::task::Wake;
        struct Signal(std::sync::mpsc::Sender<()>);
        impl Wake for Signal {
            fn wake(self: Arc<Self>) {
                self.0.send(()).unwrap();
            }
        }
        let (tx, signals) = std::sync::mpsc::channel();
        let mut sources = Sources::default();
        sources.listen(&Waker::from(Arc::new(Signal(tx))));
        let stamp = || Some(SourceRevision::Notebook(None));
        let (worker, rx) = async_channel::bounded(1);
        sources.subscribe(Domain::Story, stamp, || rx);
        signals.try_recv().expect("initial listener poll");
        sources.begin();
        sources.subscribe(Domain::Story, stamp, || panic!());
        assert!(signals.try_recv().is_err());
        worker.try_send(Err("malformed notebook".into())).unwrap();
        signals.try_recv().expect("worker wakes idle view");
        sources.begin();
        let source = sources.subscribe(Domain::Story, stamp, || panic!());
        assert!(source.error.is_some());
        // No file change event or new document revision is required.
        source.refresh = true;
        let (repaired, rx) = async_channel::bounded(1);
        sources.begin();
        sources.subscribe(Domain::Story, stamp, || rx);
        repaired.try_send(Ok(graph(&["new"]))).unwrap();
        sources.begin();
        let source = sources.subscribe(Domain::Story, stamp, || panic!());
        assert!(source.error.is_none());
        assert_eq!(source.graph.as_ref().unwrap().nodes[0].id, "new");
    }

    #[test]
    fn shared_publications_skip_obsolete_reads_and_release_hidden_sources() {
        let mut sources = Sources::default();
        let (first, rx) = async_channel::bounded(1);
        let stamp = |n| Some(SourceRevision::Index(n));
        sources.subscribe(Domain::Calls, || stamp(1), || rx);
        first.try_send(Ok(graph(&["old"]))).unwrap();
        // The second pane cannot see a different revision in this frame.
        assert!(
            sources
                .subscribe(Domain::Calls, || panic!(), || panic!())
                .graph
                .is_none()
        );
        sources.finish();
        sources.begin();
        let (next, rx) = async_channel::bounded(1);
        assert!(
            sources
                .subscribe(Domain::Calls, || stamp(3), || rx)
                .graph
                .is_none()
        );
        next.try_send(Ok(graph(&["b", "a"]))).unwrap();
        sources.finish();
        sources.begin();
        let mut left = View {
            selected_id: Some("a".into()),
            ..Default::default()
        };
        let mut right = View {
            selected_id: Some("b".into()),
            ..Default::default()
        };
        for view in [&mut left, &mut right] {
            let source = sources.subscribe(Domain::Calls, || stamp(3), || panic!());
            view.reconcile(source.graph.as_ref().unwrap());
            source.refresh = true;
        }
        assert_eq!((left.selected, right.selected), (Some(1), Some(0)));
        assert!(left.last_snapshot.ptr_eq(&right.last_snapshot));
        sources.finish();
        sources.begin();
        let (refresh, rx) = async_channel::bounded(1);
        sources.subscribe(Domain::Calls, || stamp(3), || rx);
        sources.subscribe(Domain::Calls, || panic!(), || panic!());
        sources.finish();
        sources.begin();
        sources.finish();
        assert!(refresh.is_closed());
        assert!(left.last_snapshot.upgrade().is_none());
        let mut other = Sources::default();
        let (_tx, rx) = async_channel::bounded(1);
        assert!(
            other
                .subscribe(Domain::Calls, || stamp(3), || rx)
                .graph
                .is_none()
        );
    }
}
