//! Only the desktop receiver gets compacted previews. Provider accumulation,
//! extension hooks, durable messages and the Pi event stream stay lossless.
use super::{AgentEvent, Sender, StreamEvent};

const MAX_QUEUED: usize = 64;
const MAX_DELTA: usize = 32 * 1024;

#[derive(Default)]
pub(super) struct Preview {
    pending: Option<StreamEvent>,
    paused: bool,
}

fn delta_parts(event: &mut StreamEvent) -> Option<(usize, &mut String)> {
    match event {
        StreamEvent::TextDelta { index, delta }
        | StreamEvent::ThinkingDelta { index, delta }
        | StreamEvent::ToolArgsDelta { index, delta } => Some((*index, delta)),
        StreamEvent::BlockStart { .. } => None,
    }
}

impl Preview {
    fn flush(&mut self, tx: &Sender<AgentEvent>) {
        if let Some(delta) = self.pending.take() {
            if tx.len() >= MAX_QUEUED {
                // Never append later text across a gap. MessageEnd carries
                // the complete response, even when this preview stops.
                self.paused = true;
            } else {
                let _ = tx.try_send(AgentEvent::Stream(delta));
            }
        }
    }

    pub(super) fn send(&mut self, tx: &Sender<AgentEvent>, event: AgentEvent) {
        if tx.is_closed() {
            self.pending = None;
            return;
        }
        if let AgentEvent::Stream(mut delta) = event {
            if self.paused {
                return;
            }
            if tx.len() >= MAX_QUEUED
                && let Some(previous) = &mut self.pending
                && std::mem::discriminant(previous) == std::mem::discriminant(&delta)
                && let Some((i, text)) = delta_parts(previous)
                && let Some((j, suffix)) = delta_parts(&mut delta)
                && i == j
                && text.len().saturating_add(suffix.len()) <= MAX_DELTA
            {
                text.push_str(suffix);
                return;
            }
            self.flush(tx);
            if self.paused
                || delta_parts(&mut delta).is_some_and(|(_, text)| text.len() > MAX_DELTA)
            {
                self.paused = true;
            } else if tx.len() < MAX_QUEUED {
                let _ = tx.try_send(AgentEvent::Stream(delta));
            } else if matches!(delta, StreamEvent::BlockStart { .. }) {
                self.paused = true;
            } else {
                self.pending = Some(delta);
            }
            return;
        }
        // A control event is a barrier. It can always pass, even if a
        // preview or a progress tail has exhausted the display budget.
        self.flush(tx);
        if matches!(event, AgentEvent::AssistantStart) {
            self.paused = false;
        }
        if matches!(event, AgentEvent::ToolProgress { .. }) && tx.len() >= MAX_QUEUED {
            return;
        }
        let _ = tx.try_send(event);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        activity::RunOutcome,
        agent::Emitter,
        harness::hooks::Hooks,
        message::{AssistantMessage, ContentBlock, Message},
    };
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    fn text(value: &str) -> AgentEvent {
        AgentEvent::Stream(StreamEvent::TextDelta {
            index: 0,
            delta: value.into(),
        })
    }

    #[test]
    fn compatible_backlog_is_concatenated_before_a_control_barrier() {
        let (tx, rx) = async_channel::unbounded();
        let emitter = Emitter::for_run(tx, Hooks::new(), true);
        for _ in 0..MAX_QUEUED {
            emitter.emit(text("x"));
        }
        for value in ["hé", "ll", "o"] {
            emitter.emit(text(value));
        }
        assert_eq!(rx.len(), MAX_QUEUED);
        for _ in 0..MAX_QUEUED {
            assert_eq!(rx.try_recv().unwrap(), text("x"));
        }
        let warning = AgentEvent::Warning("keep order".into());
        emitter.emit(warning.clone());
        assert_eq!(rx.try_recv().unwrap(), text("héllo"));
        assert_eq!(rx.try_recv().unwrap(), warning);
    }

    #[test]
    fn stalled_receiver_keeps_hooks_final_message_and_cancel_receipts_in_order() {
        let hooks = Hooks::new();
        let count = Arc::new(AtomicUsize::default());
        let observed = count.clone();
        hooks.add_agent_event_listener(Arc::new(move |event| {
            if matches!(event, AgentEvent::Stream(_)) {
                observed.fetch_add(1, Ordering::Relaxed);
            }
        }));
        let (tx, rx) = async_channel::unbounded();
        let emitter = Emitter::for_run(tx, hooks, true);
        emitter.emit(AgentEvent::AssistantStart);
        for _ in 0..10_000 {
            emitter.emit(text("a"));
        }
        emitter.emit(AgentEvent::Stream(StreamEvent::ThinkingDelta {
            index: 1,
            delta: "private".into(),
        }));
        assert_eq!(count.load(Ordering::Relaxed), 10_001);
        assert_eq!(rx.len(), MAX_QUEUED);
        while rx.try_recv().is_ok() {}
        emitter.emit(text("must not cross the gap"));
        let final_message = AgentEvent::MessageEnd(Message::Assistant(AssistantMessage {
            content: vec![ContentBlock::text("a".repeat(10_000))],
            ..Default::default()
        }));
        emitter.emit(final_message.clone());
        assert_eq!(rx.try_recv().unwrap(), final_message);
        emitter.emit(AgentEvent::AssistantStart);
        emitter.emit(text("next"));
        assert_eq!(rx.try_recv().unwrap(), AgentEvent::AssistantStart);
        assert_eq!(rx.try_recv().unwrap(), text("next"));
        std::thread::scope(|scope| {
            for id in ["one", "two"] {
                let emitter = emitter.clone();
                scope.spawn(move || {
                    for _ in 0..500 {
                        emitter.emit(AgentEvent::ToolProgress {
                            id: id.into(),
                            output: "tail".into(),
                        });
                    }
                });
            }
        });
        assert_eq!(rx.len(), MAX_QUEUED);
        let receipt = AgentEvent::ActivityFinished(RunOutcome::Cancelled);
        let end = AgentEvent::AgentEnd {
            usage: Default::default(),
            aborted: true,
        };
        emitter.receipt(receipt.clone());
        emitter.emit(end.clone());
        for _ in 0..MAX_QUEUED {
            assert!(matches!(rx.try_recv(), Ok(AgentEvent::ToolProgress { .. })));
        }
        assert_eq!(rx.try_recv().unwrap(), receipt);
        assert_eq!(rx.try_recv().unwrap(), end);
    }
}
