//! Explicit, one-page-at-a-time heading filters. Only the host retains anchors.
use super::*;
use qt_core::{config::AgentHome, documents::NavigationRow};
use qt_runtime::qt_extensions::workbench::Manager;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Default)]
pub(super) struct Filter {
    pub(super) matches: Option<Matches>,
    running: bool,
    pub(super) cancelled: Arc<AtomicBool>,
}

impl Drop for Filter {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
    }
}

pub(super) struct Query {
    binding: Box<UiBinding>,
    page: NavigationPage,
    start: usize,
    cancelled: Arc<AtomicBool>,
}

pub(super) struct Matches {
    start: usize,
    rows: Vec<NavigationRow>,
}

impl Query {
    pub(super) fn run(
        self,
        home: &AgentHome,
        source: &Source,
    ) -> Result<(Response, Arc<UiLease>), String> {
        let (ids, lease) = Manager::new(home)
            .navigation_page(&source.root, &self.binding, &self.page, &self.cancelled)
            .map_err(|_| {
                "Heading filter unavailable. Check the package and its project permissions."
                    .to_string()
            })?;
        let mut entries = self.page.rows.into_iter().map(Some).collect::<Vec<_>>();
        let rows = ids
            .into_iter()
            .map(|id| entries.get_mut(id).and_then(Option::take))
            .collect::<Option<Vec<_>>>()
            .ok_or("Invalid heading filter results.")?;
        Ok((
            Response::Filter(Matches {
                start: self.start,
                rows,
            }),
            Arc::new(lease),
        ))
    }
}

impl Outline {
    pub(super) fn filter_ui(&mut self, ui: &mut egui::Ui, files: &Files, source: &Source) -> bool {
        let Some(binding) = files.binding.as_ref() else {
            return false;
        };
        let Some(owner) = binding.navigation_owner() else {
            return false;
        };
        if self.filter.is_none() {
            if !ui.button("Filter headings").clicked() {
                return false;
            }
            self.filter = Some(Filter::default());
        }
        let Some(filter) = &self.filter else {
            return false;
        };
        let count = self.rows.len();
        let limit = NavigationPage::LIMIT;
        ui.weak(format!("Run {owner} locally on up to {limit} heading titles at a time, including unsaved changes."));
        let mut query = None;
        let mut close = false;
        ui.horizontal_wrapped(|ui| {
            if let Some(matches) = &filter.matches {
                let start = matches.start;
                let end = (start + limit).min(count);
                if start > 0 && ui.button("Previous").clicked() {
                    query = Some(start.saturating_sub(limit));
                }
                if end < count
                    && ui
                        .button(format!("Next {}", (count - end).min(limit)))
                        .clicked()
                {
                    query = Some(end);
                }
            } else if self.pending.is_some() && filter.running {
                ui.weak("Filtering…");
            } else if ui.button("Run filter").clicked() {
                query = Some(0);
            }
            close = ui.button("All headings").clicked();
        });
        if close {
            self.filter = None;
            self.pending = None;
            return true;
        }
        if let Some(start) = query {
            let page = NavigationPage::read(source.version, &self.rows, start, limit, |row| {
                (&row.title, row.selection)
            });
            let next = Filter {
                running: true,
                matches: None,
                cancelled: Arc::default(),
            };
            let request = Request::Filter(Query {
                binding: Box::new(binding.clone()),
                page,
                start,
                cancelled: next.cancelled.clone(),
            });
            self.filter = Some(next);
            self.start(ui, files, source.clone(), request);
            return true;
        }
        let Some(matches) = &filter.matches else {
            return true;
        };
        let end = (matches.start + limit).min(count);
        ui.weak(format!(
            "{} matches · headings {}–{} of {count}",
            matches.rows.len(),
            matches.start + 1,
            end
        ));
        let mut jump = None;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .id_salt(("heading-filter", source.version.session, matches.start))
            .show(ui, |ui| {
                for (i, row) in matches.rows.iter().enumerate() {
                    ui.push_id(i, |ui| {
                        let title = if row.label.is_empty() {
                            "Untitled"
                        } else {
                            &row.label
                        };
                        if ui
                            .add(egui::Button::new(title).truncate())
                            .on_hover_text(title)
                            .clicked()
                        {
                            jump = Some(row.anchor);
                        }
                    });
                }
            });
        if let Some(anchor) = jump {
            self.start(ui, files, source.clone(), Request::Jump(anchor));
        }
        true
    }
}
