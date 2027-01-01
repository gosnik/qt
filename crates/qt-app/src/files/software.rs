use super::*;
use qt_core::documents::{DocumentVersion, NavigationRow};

#[derive(Default)]
pub(super) struct Symbols {
    version: Option<DocumentVersion>,
    pending: Option<qt_core::documents::DocumentAnchor>,
    rows: Vec<NavigationRow>,
}

fn supported(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|e| e.to_str()),
        Some("rs" | "ts" | "tsx" | "js" | "jsx" | "py" | "go" | "c" | "h" | "cpp" | "hpp")
    )
}

fn symbols(text: &str, version: DocumentVersion) -> Vec<NavigationRow> {
    let mut out = Vec::new();
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        let mut trimmed = line.trim_start();
        for prefix in ["pub ", "export ", "async "] {
            trimmed = trimmed.strip_prefix(prefix).unwrap_or(trimmed);
        }
        let kind = [
            ("fn", trimmed.strip_prefix("fn ")),
            ("struct", trimmed.strip_prefix("struct ")),
            ("enum", trimmed.strip_prefix("enum ")),
            ("trait", trimmed.strip_prefix("trait ")),
            ("impl", trimmed.strip_prefix("impl ")),
            ("class", trimmed.strip_prefix("class ")),
            ("function", trimmed.strip_prefix("function ")),
            ("function", trimmed.strip_prefix("async function ")),
            ("func", trimmed.strip_prefix("func ")),
            ("def", trimmed.strip_prefix("def ")),
        ]
        .into_iter()
        .find_map(|(kind, rest)| rest.map(|rest| (kind, rest)));
        if let Some((kind, rest)) = kind {
            let name = rest
                .split(|c: char| !(c.is_alphanumeric() || c == '_'))
                .next()
                .unwrap_or_default();
            if !name.is_empty() {
                let start = offset + line[..line.len() - trimmed.len()].chars().count();
                out.push(NavigationRow::new(
                    version,
                    &format!("{kind}  {name}"),
                    [start, start + trimmed.trim_end().chars().count()],
                ));
            }
        }
        offset += line.chars().count();
    }
    out
}

pub(super) fn ui(files: &mut Files, ui: &mut egui::Ui) {
    let Some(doc) = files.active() else {
        ui.weak("Open a source file to browse symbols.");
        return;
    };
    if !supported(doc.path()) {
        ui.weak("Software symbols are available for source files.");
        return;
    }
    let version = doc.version();
    if files.symbols.version != Some(version) {
        let entries = symbols(doc.text(), version);
        files.symbols = Symbols {
            version: Some(version),
            pending: None,
            rows: entries,
        };
    }
    let entries = &files.symbols.rows;
    if entries.is_empty() {
        ui.weak("No symbols found in this source.");
        return;
    }
    ui.small(format!(
        "{} symbols · revision {:?}",
        entries.len(),
        version.revision
    ));
    let mut anchor = None;
    // Match the button's padded row height. Otherwise the final rows are
    // clipped when show_rows estimates the scrolled content height.
    let height =
        ui.spacing().interact_size.y.max(
            ui.text_style_height(&egui::TextStyle::Button) + 2. * ui.spacing().button_padding.y,
        );
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .id_salt(("software-symbols", version.session))
        .show_rows(ui, height, entries.len(), |ui, range| {
            for row in &entries[range] {
                if ui
                    .add_sized(
                        [ui.available_width(), height],
                        egui::Button::selectable(false, &row.label).truncate(),
                    )
                    .clicked()
                {
                    anchor = Some(row.anchor);
                }
            }
        });
    if let Some(anchor) = anchor {
        files.symbols.pending = Some(anchor);
    }
}

impl Files {
    // Resolve after the dock has finished dispatching the click. Otherwise
    // TextEdit can treat the same click as an outside click and blur again.
    pub(crate) fn finish_symbol_frame(&mut self, ctx: &egui::Context) {
        if let Some(anchor) = self.symbols.pending.take()
            && self.reveal_anchor(anchor)
        {
            ctx.request_repaint();
        }
    }
}
