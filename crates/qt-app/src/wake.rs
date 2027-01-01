//! Deliver results to the existing UI channel owners. No forwarding tasks
//! compete for messages or extend the lifetime of a receiver.
use async_channel::{Receiver, TryRecvError};
use bevy::{
    tasks::futures_lite::stream::Stream,
    winit::{EventLoopProxyWrapper, WinitUserEvent},
};
use std::{
    pin::Pin,
    sync::Arc,
    task::{Context, Poll, Wake, Waker},
    time::Duration,
};

// A visible working indicator asks for the interactive timer, never an
// immediate redraw. Other input, worker or camera frames can still arrive
// sooner. Keep this per egui context so a detached chat works the same way.
const PROGRESS: &str = "qt-working-indicator";

pub fn progress(ui: &mut egui::Ui) {
    let (rect, response) = ui.allocate_exact_size(egui::Vec2::splat(12.), egui::Sense::hover());
    response.widget_info(|| egui::WidgetInfo::new(egui::WidgetType::ProgressIndicator));
    if !ui.is_rect_visible(rect) {
        return;
    }
    ui.ctx()
        .data_mut(|data| data.insert_temp(egui::Id::new(PROGRESS), true));
    let phase = ui.input(|i| (i.time.fract() * std::f64::consts::TAU) as f32);
    let ink = ui.visuals().strong_text_color();
    for step in 0..8 {
        let offset = egui::Vec2::angled(phase - step as f32 * std::f32::consts::FRAC_PI_4);
        ui.painter().circle_filled(
            rect.center() + offset * 4.5,
            1.25,
            ink.gamma_multiply(1. - step as f32 * 0.11),
        );
    }
}

pub fn take_progress(ctx: &egui::Context) -> bool {
    ctx.data_mut(|data| {
        data.remove_temp::<bool>(egui::Id::new(PROGRESS))
            .unwrap_or_default()
    })
}

/// Keep at most one custom animation deadline per window. A delayed egui
/// repaint alone makes bevy_egui redraw continuously, even between two
/// frames a second apart. Long waits are revisited by the idle poll.
pub fn custom_frame(ctx: &egui::Context, delay: Duration, engine: &qt_core::Engine) {
    if delay > crate::IDLE_UPDATE_INTERVAL {
        return;
    }
    let id = egui::Id::new("qt-extension-frame");
    let deadline = std::time::Instant::now() + delay;
    let schedule = ctx.data_mut(|data| {
        if let Some((at, task)) =
            data.get_temp::<(std::time::Instant, tokio::task::AbortHandle)>(id)
        {
            if at <= deadline && !task.is_finished() {
                return false;
            }
            task.abort();
        }
        true
    });
    if schedule {
        let target = ctx.clone();
        let task = engine.spawn(async move {
            tokio::time::sleep_until(deadline.into()).await;
            target.request_repaint();
        });
        ctx.data_mut(|data| data.insert_temp(id, (deadline, task.abort_handle())));
    }
}

pub struct Inbox<T> {
    receiver: Pin<Box<Receiver<T>>>,
    polled: bool,
}

impl<T> From<Receiver<T>> for Inbox<T> {
    fn from(rx: Receiver<T>) -> Self {
        Self {
            receiver: Box::pin(rx),
            polled: false,
        }
    }
}

impl<T> Inbox<T> {
    /// Polling to Empty leaves the listener installed until the next message
    /// or channel close, including when the owning project is off screen.
    pub fn poll(&mut self, wake: &Waker) -> Result<T, TryRecvError> {
        self.polled = true;
        match self
            .receiver
            .as_mut()
            .poll_next(&mut Context::from_waker(wake))
        {
            Poll::Ready(Some(value)) => Ok(value),
            Poll::Ready(None) => Err(TryRecvError::Closed),
            Poll::Pending => Err(TryRecvError::Empty),
        }
    }

    pub fn drained(&self) -> bool {
        self.receiver.is_closed() && self.receiver.is_empty()
    }

    pub fn needs_first_poll(&self) -> bool {
        !self.polled
    }
}

struct Notify(tokio::sync::mpsc::Sender<()>);
impl Wake for Notify {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }
    fn wake_by_ref(self: &Arc<Self>) {
        // A full slot already represents all outstanding work.
        let _ = self.0.try_send(());
    }
}

fn notifications() -> (Waker, tokio::sync::mpsc::Receiver<()>) {
    let (tx, rx) = tokio::sync::mpsc::channel(1);
    (Waker::from(Arc::new(Notify(tx))), rx)
}

pub fn worker(handle: &tokio::runtime::Handle, proxy: &EventLoopProxyWrapper) -> Waker {
    let proxy = (**proxy).clone();
    let (waker, mut signals) = notifications();
    handle.spawn(async move {
        // Send the first notification immediately. During the cooldown a
        // single queued signal guarantees a trailing wake for the last batch.
        while signals.recv().await.is_some() {
            if proxy.send_event(WinitUserEvent::WakeUp).is_err() {
                break;
            }
            tokio::time::sleep(Duration::from_secs_f64(1. / 30.)).await;
        }
    });
    waker
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn input_frames_drain_in_order_and_rearm_even_without_a_new_fragment() {
        let (wake, mut signals) = notifications();
        let (tx, rx) = async_channel::unbounded();
        let mut stream = Inbox::from(rx);
        let timer = Waker::noop();
        assert_eq!(stream.poll(&wake), Err(TryRecvError::Empty));
        assert_eq!(stream.poll(timer), Err(TryRecvError::Empty));
        tx.try_send("first").unwrap();
        tx.try_send("second").unwrap();
        assert!(signals.try_recv().is_err());
        assert_eq!(stream.poll(timer), Ok("first"));
        assert_eq!(stream.poll(timer), Ok("second"));
        assert_eq!(stream.poll(timer), Err(TryRecvError::Empty));

        // Ending a typing burst must replace the pending no-op listener
        // even when there is no data to drain on that particular frame.
        assert_eq!(stream.poll(&wake), Err(TryRecvError::Empty));
        drop(tx);
        signals.try_recv().unwrap();
        assert_eq!(stream.poll(&wake), Err(TryRecvError::Closed));
    }

    #[test]
    fn bursts_wake_once_across_projects_then_rearm_and_report_disconnect() {
        let (wake, mut signals) = notifications();
        let (one, rx) = async_channel::unbounded();
        let (two, other) = async_channel::unbounded();
        let mut a = Inbox::from(rx);
        let mut b = Inbox::from(other);
        assert_eq!(a.poll(&wake), Err(TryRecvError::Empty));
        assert_eq!(b.poll(&wake), Err(TryRecvError::Empty));
        for i in 0..1000 {
            one.try_send(i).unwrap();
        }
        two.try_send(42).unwrap();
        signals.try_recv().unwrap();
        assert!(signals.try_recv().is_err());
        for i in 0..1000 {
            assert_eq!(a.poll(&wake), Ok(i));
        }
        assert_eq!(b.poll(&wake), Ok(42));
        assert_eq!(a.poll(&wake), Err(TryRecvError::Empty));
        one.try_send(1000).unwrap();
        signals.try_recv().unwrap();
        assert_eq!(a.poll(&wake), Ok(1000));
        assert_eq!(a.poll(&wake), Err(TryRecvError::Empty));
        drop(one);
        signals.try_recv().unwrap();
        assert_eq!(a.poll(&wake), Err(TryRecvError::Closed));
        drop(b);
        assert!(two.try_send(0).is_err());
    }
}
