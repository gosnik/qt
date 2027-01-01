//! Show the active thread's totals separately from the provider account.
use super::Workspace;
use crate::wake::Inbox;
use std::{
    hash::{BuildHasher, RandomState},
    task::Waker,
    time::{Duration, Instant},
};

#[derive(Default)]
pub(super) struct Credits {
    hash: RandomState,
    account: Option<u64>,
    pending: Option<Inbox<Option<f64>>>,
    due: Option<Instant>,
    remaining: Option<f64>,
}

impl Credits {
    fn update(&mut self, engine: &qt_core::Engine, wake: &Waker, provider: &str) -> Option<String> {
        if engine.is_offline() || !provider.eq_ignore_ascii_case("openrouter") {
            if self.account.is_some() {
                *self = Self::default();
            }
            return None;
        }
        let config = engine.provider(provider);
        let credentials =
            config.and_then(|p| Some((p.base_url, p.api_key.filter(|k| !k.is_empty())?)));
        // Drop the old receiver before consuming any queued response. Keep no
        // plaintext credential in presentation state.
        let account = self.hash.hash_one((engine.cwd(), provider, &credentials));
        if self.account != Some(account) {
            self.account = Some(account);
            self.pending = None;
            self.remaining = None;
            self.due = None;
        }
        let now = Instant::now();
        if self.pending.is_none() && self.due.is_none_or(|due| now >= due) {
            self.due = Some(now + Duration::from_secs(300));
            if let Some((base, key)) = credentials {
                let (tx, rx) = async_channel::bounded(1);
                self.pending = Some(rx.into());
                let http = engine.http().clone();
                engine.spawn(async move {
                    let amount = qt_core::catalog::openrouter::fetch_credits(&http, &key, &base)
                        .await
                        .ok()
                        .map(|c| c.remaining())
                        .filter(|n| n.is_finite());
                    let _ = tx.try_send(amount);
                });
            }
        }
        if let Some(inbox) = &mut self.pending {
            match inbox.poll(wake) {
                Err(async_channel::TryRecvError::Empty) => (),
                result => {
                    self.pending = None;
                    self.remaining = result.ok().flatten();
                }
            }
        }
        Some(match self.remaining {
            Some(value) => format!("Credits ${value:.2}"),
            None if self.pending.is_some() => "Credits …".into(),
            None => "Credits unavailable".into(),
        })
    }

    pub(super) fn show(&mut self, ui: &mut egui::Ui, w: &mut Workspace, wake: &Waker) {
        let thread = &w.threads[w.selected];
        let c = thread.chat.conversation();
        let model = c.model();
        let credits = self.update(
            w.runtime.engine(),
            wake,
            model.as_ref().map_or("", |m| &m.provider),
        );
        let usage = c.usage();
        let input = usage
            .input_tokens
            .saturating_add(usage.cache_read_tokens)
            .saturating_add(usage.cache_write_tokens);
        let output = usage.output_tokens;
        let cost = match usage.total_cost_usd {
            x if x > 0. && x < 0.0001 => "<$0.0001".into(),
            x if x > 0. && x.is_finite() => format!("${x:.4}"),
            _ => "—".into(),
        };
        let context = match (c.context_tokens(), c.context_window()) {
            (0, _) => "—".into(),
            (n, Some(max)) if max > 0 => {
                format!("{n} / {max} ({:.0}%)", n as f64 * 100. / max as f64)
            }
            (n, _) => n.to_string(),
        };
        let agent = model.map_or_else(
            || "No model".into(),
            |m| format!("{} / {} · {}", m.provider, m.id, c.thinking().as_str()),
        );
        let goal = c.goal();
        // Reserve space for document status. Never wrap the activity strip.
        let available = ui.available_width();
        let fits = |text: &str, reserve: f32| {
            let font = egui::TextStyle::Button.resolve(ui.style());
            ui.painter()
                .layout_no_wrap(text.to_owned(), font, ui.visuals().text_color())
                .size()
                .x
                + reserve
                < available
        };
        let mut label = format!("Thread {cost}");
        if let Some(balance) = &credits {
            label.push_str(&format!("  ·  {balance}"));
        }
        if !fits(&label, 24.) {
            label = format!("Thread {cost}");
        }
        if let Some(g) = &goal {
            let with_goal = format!("{label}  ·  Goal {}", g.status.label());
            if fits(&with_goal, 24.) {
                label = with_goal;
            }
        }
        let totals = format!("{label}  ·  ↑{input} ↓{output}  ·  Context {context}");
        if fits(&totals, 104.) {
            label = totals;
        }
        let mut command = None;
        let response = ui.menu_button(label, |ui| {
            ui.set_max_width(360.);
            ui.strong(&thread.name);
            ui.label(format!("Conversation spend   {cost} USD"));
            ui.label(format!("Input   {input}   ·   Output   {output}"));
            ui.weak(format!(
                "Includes {} cache reads and {} cache writes",
                usage.cache_read_tokens, usage.cache_write_tokens
            ));
            ui.label(format!("Context   {context}"));
            if let Some(balance) = &credits {
                ui.separator();
                ui.label(format!("OpenRouter account   ·   {balance}"));
            }
            ui.separator();
            ui.label(&agent);
            if let Some(g) = &goal {
                ui.strong(format!("Goal {}", g.status.label()));
                ui.weak(qt_core::harness::goals::usage_summary(g));
                if g.is_active() && ui.button("Pause goal").clicked() {
                    command = Some("/goal pause");
                    ui.close();
                }
                if g.status == qt_core::harness::goals::GoalStatus::Paused
                    && ui
                        .button("Resume goal")
                        .on_hover_text("Continue work in this conversation")
                        .clicked()
                {
                    command = Some("/goal resume");
                    ui.close();
                }
            }
            ui.horizontal(|ui| {
                for (name, cmd) in [("Model…", "/model"), ("Thinking…", "/thinking")] {
                    if ui.button(name).clicked() {
                        command = Some(cmd);
                        ui.close();
                    }
                }
            });
        });
        response.response.on_hover_text(format!(
            "{agent}\nThread spend in USD · Input includes cached tokens\n↑{input} ↓{output} · Context {context}\n— means no positive cost or context reported"
        ));
        if let Some(cmd) = command {
            w.threads[w.selected].chat.slash(cmd);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};

    #[test]
    fn delayed_balance_is_discarded_on_account_and_project_switch() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        std::fs::create_dir(&home).unwrap();
        std::fs::write(
            home.join("models.json"),
            serde_json::json!({
                "providers":{"openrouter":{"apiKey":"fixture","baseUrl":base}}
            })
            .to_string(),
        )
        .unwrap();
        let project = |name: &str| {
            let root = dir.path().join(name);
            std::fs::create_dir(&root).unwrap();
            let engine = qt_core::Engine::builder(qt_core::config::AgentHome::new(&home), root)
                .startup_migrations(false)
                .build()
                .unwrap();
            assert_eq!(engine.provider("openrouter").unwrap().base_url, base);
            engine
        };
        let first = project("first");
        let second = project("second");
        let mut credits = Credits::default();
        let mut render =
            |engine: &qt_core::Engine| credits.update(engine, Waker::noop(), "openrouter").unwrap();
        listener.set_nonblocking(true).unwrap();
        let request = |key: &str| {
            let start = Instant::now();
            let stream = loop {
                if let Ok((stream, _)) = listener.accept() {
                    break stream;
                }
                assert!(start.elapsed() < Duration::from_secs(5));
                std::thread::sleep(Duration::from_millis(5));
            };
            stream.set_nonblocking(false).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let headers: Vec<_> = BufReader::new(&stream)
                .lines()
                .map(Result::unwrap)
                .take_while(|s| !s.is_empty())
                .collect();
            assert!(headers[0].starts_with("GET /credits "));
            assert!(
                headers
                    .iter()
                    .any(|s| s.eq_ignore_ascii_case(&format!("authorization: Bearer {key}")))
            );
            stream
        };
        let respond = |mut socket: std::net::TcpStream, amount: u32| {
            let body = format!(r#"{{"data":{{"total_credits":{amount},"total_usage":1}}}}"#);
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            )
            .unwrap();
        };
        first.set_runtime_api_key("openrouter", "first-key");
        assert_eq!(render(&first), "Credits …");
        let old = request("first-key");
        first.set_runtime_api_key("openrouter", "second-key");
        assert_eq!(render(&first), "Credits …");
        let changed = request("second-key");
        second.set_runtime_api_key("openrouter", "second-key");
        assert_eq!(render(&second), "Credits …");
        let current = request("second-key");
        respond(old, 99);
        respond(changed, 77);
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(render(&second), "Credits …");
        respond(current, 42);
        let start = Instant::now();
        while render(&second) != "Credits $41.00" {
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}
