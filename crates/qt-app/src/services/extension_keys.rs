//! Parse extension shortcut names using the desktop's key vocabulary.
pub(super) fn parse(spec: &str) -> Option<(egui::Modifiers, egui::Key)> {
    let spec = spec.trim().to_ascii_lowercase();
    let (prefix, key) = match spec.rsplit_once(['+', '-']) {
        Some((prefix, "")) if prefix.ends_with(['+', '-']) => {
            (&prefix[..prefix.len() - 1], &spec[spec.len() - 1..])
        }
        Some((prefix, key)) => (prefix, key),
        None => ("", spec.as_str()),
    };
    let mut modifiers = egui::Modifiers::NONE;
    for part in prefix.split(['+', '-']).filter(|part| !part.is_empty()) {
        match part {
            "ctrl" | "control" => modifiers.ctrl = true,
            "alt" | "option" | "opt" | "meta" => modifiers.alt = true,
            "shift" => modifiers.shift = true,
            "cmd" | "command" | "super" | "win" | "platform" => {
                if cfg!(target_os = "macos") {
                    modifiers.mac_cmd = true;
                    modifiers.command = true;
                } else {
                    // egui does not expose the Super key on all platforms.
                    return None;
                }
            }
            _ => return None,
        }
    }
    let key = match key {
        "return" => "Enter",
        "esc" => "Escape",
        "del" => "Delete",
        "pgup" => "PageUp",
        "pgdn" => "PageDown",
        "spacebar" => "Space",
        "up" => "ArrowUp",
        "down" => "ArrowDown",
        "left" => "ArrowLeft",
        "right" => "ArrowRight",
        other => other,
    };
    let key = egui::Key::ALL
        .iter()
        .copied()
        .find(|k| k.name().eq_ignore_ascii_case(key))
        .or_else(|| egui::Key::from_name(key))?;
    Some((modifiers, key))
}
