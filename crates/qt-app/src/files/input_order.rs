//! TextEdit applies all keyboard edits before it resolves a pointer hit.
//! If both arrive together, finish the click (including RTL mapping) in
//! the first pass and give the same editor the following input in pass two.
use egui::{Event, Id, PointerButton, Ui};

type Pending = (u64, Vec<Event>);

fn editor_event(event: &Event) -> bool {
    matches!(
        event,
        Event::Text(_)
            | Event::Paste(_)
            | Event::Copy
            | Event::Cut
            | Event::Key { .. }
            | Event::Ime(_)
    )
}

pub(super) fn before_edit(ui: &Ui, id: Id) {
    let ctx = ui.ctx();
    let key = id.with("after-click");
    if ctx.current_pass_index() != 0 {
        if let Some((frame, events)) = ui.data_mut(|data| data.remove_temp::<Pending>(key))
            && frame == ctx.cumulative_frame_nr()
            && ui.memory(|m| m.has_focus(id))
        {
            ui.input_mut(|input| input.events.extend(events));
        }
        return;
    }

    let press = ui.input(|input| {
        if !input.pointer.primary_pressed() {
            return None;
        }
        let index = input.events.iter().position(|e| {
            matches!(
                e,
                Event::PointerButton {
                    button: PointerButton::Primary,
                    pressed: true,
                    ..
                }
            )
        })?;
        input.events[index + 1..]
            .iter()
            .any(editor_event)
            .then_some(index)
    });
    let Some(press) = press else {
        return;
    };
    let Some(hit) = ctx.read_response(id) else {
        return;
    };
    if !hit.enabled() || !hit.hovered() || hit.interact_pointer_pos().is_none() {
        return;
    }
    ctx.request_discard("resolve document click before editing");
    if !ctx.will_discard() {
        return;
    }

    let pending = ui.input_mut(|input| {
        let mut pending = Vec::new();
        let tail = input.events.split_off(press + 1);
        for event in tail {
            if editor_event(&event) {
                pending.push(event);
            } else {
                input.events.push(event);
            }
        }
        pending
    });
    let frame = ctx.cumulative_frame_nr();
    ui.data_mut(|data| data.insert_temp(key, (frame, pending)));
}
