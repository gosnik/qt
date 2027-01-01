//! Ephemeral, conversation-local results. These never enter model context,
//! the session transcript or another thread's notices.
use std::collections::VecDeque;

#[derive(Default)]
pub(super) struct Results {
    serial: u64,
    rows: VecDeque<Row>,
}

struct Row {
    id: u64,
    title: String,
    result: Option<String>,
}

pub(super) enum Update {
    Finished(u64, String),
    Warning(String),
}

impl Results {
    pub fn start(&mut self, title: &str) -> u64 {
        self.serial += 1;
        self.rows.push_back(Row {
            id: self.serial,
            title: title.to_owned(),
            result: None,
        });
        self.serial
    }

    pub fn record(&mut self, title: &str, text: String) {
        if !text.is_empty() {
            let id = self.start(title);
            self.finish(id, text);
        }
    }

    pub fn finish(&mut self, id: u64, text: String) {
        if text.is_empty() {
            self.rows.retain(|r| r.id != id);
            return;
        }
        if let Some(row) = self.rows.iter_mut().find(|r| r.id == id) {
            row.result = Some(text);
        }
        // Never evict an outstanding operation while a later one finishes.
        while self.rows.iter().filter(|r| r.result.is_some()).count() > 20 {
            let Some(i) = self
                .rows
                .iter()
                .position(|r| r.id != id && r.result.is_some())
            else {
                break;
            };
            self.rows.remove(i);
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui) {
        let mut dismiss = None;
        for row in &self.rows {
            ui.push_id(("command", row.id), |ui| {
                ui.horizontal(|ui| {
                    ui.weak(&row.title);
                    if row.result.is_none() {
                        ui.spinner();
                        ui.weak("Working…");
                    } else if ui.small_button("Dismiss").clicked() {
                        dismiss = Some(row.id);
                    }
                });
                if let Some(body) = &row.result {
                    super::run_status::show_notice(ui, body);
                }
            });
        }
        if let Some(id) = dismiss {
            self.rows.retain(|r| r.id != id);
        }
        if self.rows.iter().filter(|r| r.result.is_some()).count() > 1
            && ui.small_button("Clear results").clicked()
        {
            self.rows.retain(|r| r.result.is_none());
        }
    }

    #[cfg(test)]
    pub fn latest(&self) -> Option<&str> {
        self.rows.back()?.result.as_deref()
    }
}

#[test]
fn slow_reply_keeps_its_owner_after_fast_results_are_evicted() {
    let mut results = Results::default();
    let slow = results.start("/slow");
    for i in 0..25 {
        results.record("/quick", format!("result {i}"));
    }
    assert_eq!(results.rows.len(), 21);
    assert_eq!(results.rows.front().unwrap().id, slow);
    results.finish(slow, "final reply".into());
    assert_eq!(results.rows.len(), 20);
    assert!(
        results
            .rows
            .iter()
            .any(|r| r.id == slow && r.result.as_deref() == Some("final reply"))
    );
    assert_eq!(results.latest(), Some("result 24"));
}
