//! Workspace bindings share the same actions as the dock controls.
use super::*;

impl Desktop {
    pub(super) fn workspace_keys(&mut self, ctx: &egui::Context, action: &mut Option<Action>) {
        let w = &mut self.work[self.current];
        let chat = &mut w.threads[w.selected].chat;
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Comma)) {
            chat.slash("/settings");
            w.layouts.show(Pane::Settings);
        } else if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::R)) {
            w.layouts.show(Pane::Threads);
        } else if ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::G)) {
            chat.start_external_editor();
            w.activities.companion = 1;
            w.layouts.show(Pane::Assistant);
        } else if ctx.input_mut(|i| i.consume_key(Modifiers::ALT, Key::Enter)) {
            chat.queue_follow_up();
            return;
        } else {
            return;
        }
        *action = Some(Action::Open(w.root.clone()));
        ctx.request_repaint();
    }

    pub(super) fn remaining_keys(&mut self, ctx: &egui::Context) {
        let w = &mut self.work[self.current];
        let chat = &mut w.threads[w.selected].chat;
        if ctx.input_mut(|i| i.consume_key(Modifiers::ALT, Key::ArrowUp)) {
            let queue = chat.conversation().queue();
            if !queue.steering.is_empty() || !queue.follow_up.is_empty() {
                chat.restore_queue();
                w.activities.companion = 1;
                w.layouts.show(Pane::Assistant);
                ctx.request_repaint();
            }
        }
        if chat.busy() && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            chat.conversation().abort();
            chat.conversation().abort_bash();
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::B)) {
            let tree = w.layouts.tree();
            if let Some(path) = tree.find_tab(&Pane::Explorer) {
                let node = &mut tree[path.surface][path.node];
                node.set_collapsed(!node.is_collapsed());
            } else {
                w.layouts.show(Pane::Explorer);
            }
            w.schedule_layout();
            ctx.request_repaint();
        }
    }
}
