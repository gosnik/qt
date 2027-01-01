//! Local llama controls. Commands use the same runtime validation as /llama.
use egui::Ui;
use qt_runtime::Runtime;

#[derive(Default, PartialEq, Eq)]
enum Tab {
    #[default]
    Status,
    Models,
    Playground,
    Runtime,
}

pub(super) enum Action {
    Command(String),
    UseModel(String),
}

#[derive(Default)]
pub(super) struct LlamaUi {
    tab: Tab,
    prompt: String,
    discover: String,
    policy: Policy,
    gpu_layers: Option<i32>,
    main_gpu: Option<i32>,
    split: String,
    offload: Option<bool>,
    mmap: Option<bool>,
    mlock: Option<bool>,
    grammar: String,
    grammar_input: String,
    kv: String,
    initialized: bool,
}

#[derive(Default)]
struct Policy {
    temperature: Option<f64>,
    top_k: Option<i32>,
    top_p: Option<f64>,
    min_p: Option<f64>,
    seed: Option<u32>,
    max_output_tokens: Option<i64>,
    repeat_penalty: Option<f64>,
}

impl LlamaUi {
    fn refresh(&mut self, r: &Runtime) {
        let s = r.llama_settings();
        let g = s.generation;
        self.policy = Policy {
            temperature: g.temperature,
            top_k: g.top_k,
            top_p: g.top_p,
            min_p: g.min_p,
            seed: g.seed,
            max_output_tokens: g.max_output_tokens,
            repeat_penalty: g.repeat_penalty,
        };
        let b = s.backend;
        self.gpu_layers = b.gpu_layers;
        self.main_gpu = b.main_gpu;
        self.split = b.split_mode.unwrap_or_default();
        self.offload = b.offload_kqv;
        self.mmap = b.use_mmap;
        self.mlock = b.use_mlock;
        self.grammar = s.grammar.default_grammar.unwrap_or_default();
        self.initialized = true;
    }

    pub(super) fn ui(&mut self, ui: &mut Ui, r: &Runtime) -> Option<Action> {
        if !self.initialized {
            self.refresh(r);
        }
        ui.horizontal_wrapped(|ui| {
            for (tab, label) in [
                (Tab::Status, "Status"),
                (Tab::Models, "Models"),
                (Tab::Playground, "Playground"),
                (Tab::Runtime, "KV · GPU · Grammar"),
            ] {
                ui.selectable_value(&mut self.tab, tab, label);
            }
        });
        ui.separator();
        match self.tab {
            Tab::Status => {
                ui.label(if qt_runtime::qt_llama::native_available() {
                    "llama.cpp is available"
                } else {
                    "llama.cpp is not built into this binary"
                });
                commands(
                    ui,
                    &[
                        ("Refresh status", "status"),
                        ("Reload", "reload"),
                        ("Unload", "unload"),
                        ("GPU", "gpu"),
                        ("Grammar", "grammar show"),
                        ("Policy", "policy"),
                    ],
                )
            }
            Tab::Models => {
                let selected = r.llama_selected_model();
                for m in r.llama_settings().models {
                    let mut action = None;
                    ui.push_id(&m.id, |ui| {
                        ui.label(format!(
                            "{}{}",
                            if selected.as_ref() == Some(&m.id) {
                                "● "
                            } else {
                                ""
                            },
                            if m.name.is_empty() { &m.id } else { &m.name }
                        ));
                        ui.weak(format!("llama/{} · {}", m.id, m.path));
                        ui.horizontal_wrapped(|ui| {
                            if ui.button("Select").clicked() {
                                action = Some(Action::Command(format!("select {}", m.id)));
                            }
                            if ui.button("Load").clicked() {
                                action = Some(Action::Command(format!("load {}", m.id)));
                            }
                            if ui.button("Use in chat").clicked() {
                                action = Some(Action::UseModel(m.id.clone()));
                            }
                        });
                    });
                    if action.is_some() {
                        return action;
                    }
                }
                ui.label("Discover GGUF files");
                ui.text_edit_singleline(&mut self.discover)
                    .on_hover_text("Optional directories");
                if ui.button("Discover").clicked() {
                    return Some(Action::Command(format!(
                        "discover {}",
                        self.discover.trim()
                    )));
                }
                None
            }
            Tab::Playground => {
                ui.label(format!(
                    "Selected model: {}",
                    r.llama_selected_model().as_deref().unwrap_or("(none)")
                ));
                ui.add(
                    egui::TextEdit::multiline(&mut self.prompt)
                        .desired_rows(5)
                        .hint_text("Text for the selected model"),
                );
                let text = self.prompt.trim();
                let mut action = None;
                ui.horizontal_wrapped(|ui| {
                    for (label, cmd) in [
                        ("Prompt", "prompt"),
                        ("Run chat", "run chat"),
                        ("Run instruct", "run instruct"),
                        ("Run rank", "run rank"),
                        ("Embed", "embeddings"),
                    ] {
                        if ui
                            .add_enabled(!text.is_empty(), egui::Button::new(label))
                            .clicked()
                        {
                            action = Some(Action::Command(format!("{cmd} {text}")));
                        }
                    }
                });
                action
            }
            Tab::Runtime => self.runtime(ui, r),
        }
    }

    fn runtime(&mut self, ui: &mut Ui, r: &Runtime) -> Option<Action> {
        ui.strong("KV cache");
        if let Some(a) = commands(ui, &[("Inspect", "kv status"), ("Clear", "kv clear")]) {
            return Some(a);
        }
        ui.text_edit_singleline(&mut self.kv)
            .on_hover_text("drop <seq> [from] [to] · shift <seq> <from> <to> <delta> · keep <seq>");
        if ui
            .add_enabled(
                !self.kv.trim().is_empty(),
                egui::Button::new("Apply KV operation"),
            )
            .clicked()
        {
            return Some(Action::Command(format!("kv {}", self.kv.trim())));
        }
        ui.separator();
        ui.strong("GPU offload");
        number(ui, "GPU layers", &mut self.gpu_layers, -1);
        number(ui, "Main GPU", &mut self.main_gpu, 0);
        egui::ComboBox::from_label("Split mode")
            .selected_text(if self.split.is_empty() {
                "Default"
            } else {
                &self.split
            })
            .show_ui(ui, |ui| {
                for v in ["", "none", "layer", "row"] {
                    ui.selectable_value(
                        &mut self.split,
                        v.into(),
                        if v.is_empty() { "Default" } else { v },
                    );
                }
            });
        bool_setting(ui, "Offload KQV", &mut self.offload);
        bool_setting(ui, "Use mmap", &mut self.mmap);
        bool_setting(ui, "Use mlock", &mut self.mlock);
        if ui.button("Save GPU settings").clicked() {
            let mut args = Vec::new();
            if let Some(v) = self.gpu_layers {
                args.push(format!("gpuLayers={v}"));
            }
            if let Some(v) = self.main_gpu {
                args.push(format!("mainGpu={v}"));
            }
            if !self.split.is_empty() {
                args.push(format!("splitMode={}", self.split));
            }
            for (k, v) in [
                ("offloadKqv", self.offload),
                ("useMmap", self.mmap),
                ("useMlock", self.mlock),
            ] {
                if let Some(v) = v {
                    args.push(format!("{k}={v}"));
                }
            }
            if !args.is_empty() {
                return Some(Action::Command(format!("gpu {}", args.join(" "))));
            }
        }
        ui.separator();
        ui.strong("Generation policy");
        let p = &mut self.policy;
        number(ui, "Temperature", &mut p.temperature, 0.7);
        number(ui, "Top K", &mut p.top_k, 40);
        number(ui, "Top P", &mut p.top_p, 0.9);
        number(ui, "Min P", &mut p.min_p, 0.05);
        number(ui, "Seed", &mut p.seed, 0);
        number(ui, "Max output tokens", &mut p.max_output_tokens, 1024);
        number(ui, "Repeat penalty", &mut p.repeat_penalty, 1.0);
        if ui.button("Save policy").clicked() {
            let mut args = Vec::new();
            macro_rules! add {
                ($key:literal, $field:ident) => {
                    if let Some(v) = p.$field {
                        args.push(format!("{}={v}", $key));
                    }
                };
            }
            add!("temperature", temperature);
            add!("topK", top_k);
            add!("topP", top_p);
            add!("minP", min_p);
            add!("seed", seed);
            add!("maxOutputTokens", max_output_tokens);
            add!("repeatPenalty", repeat_penalty);
            if !args.is_empty() {
                return Some(Action::Command(format!("policy {}", args.join(" "))));
            }
        }
        ui.separator();
        ui.strong("Grammar");
        if let Some(a) = commands(
            ui,
            &[
                ("Show", "grammar show"),
                ("List", "grammar list"),
                ("Disable", "grammar off"),
            ],
        ) {
            return Some(a);
        }
        ui.label("Configured grammar");
        ui.text_edit_singleline(&mut self.grammar);
        if ui
            .add_enabled(
                !self.grammar.trim().is_empty(),
                egui::Button::new("Use grammar"),
            )
            .clicked()
        {
            return Some(Action::Command(format!(
                "grammar default {}",
                self.grammar.trim()
            )));
        }
        ui.label("Inline GBNF or file path");
        ui.text_edit_multiline(&mut self.grammar_input);
        ui.horizontal_wrapped(|ui| {
            let value = self.grammar_input.trim();
            if !value.is_empty() {
                if ui.button("Use inline").clicked() {
                    return Some(Action::Command(format!("grammar inline {value}")));
                }
                if ui.button("Use file").clicked() {
                    return Some(Action::Command(format!("grammar file {value}")));
                }
            }
            None
        })
        .inner
        .or_else(|| {
            if ui.button("Reload settings into form").clicked() {
                self.refresh(r);
            }
            None
        })
    }
}

fn commands(ui: &mut Ui, entries: &[(&str, &str)]) -> Option<Action> {
    ui.horizontal_wrapped(|ui| {
        entries.iter().find_map(|(label, cmd)| {
            ui.button(*label)
                .clicked()
                .then(|| Action::Command((*cmd).into()))
        })
    })
    .inner
}

fn bool_setting(ui: &mut Ui, label: &str, value: &mut Option<bool>) {
    egui::ComboBox::from_label(label)
        .selected_text(match value {
            Some(true) => "On",
            Some(false) => "Off",
            None => "Default",
        })
        .show_ui(ui, |ui| {
            ui.selectable_value(value, None, "Default");
            ui.selectable_value(value, Some(true), "On");
            ui.selectable_value(value, Some(false), "Off");
        });
}

/// Unchecked fields leave existing settings unchanged when saving.
fn number<T: egui::emath::Numeric + Copy>(
    ui: &mut Ui,
    label: &str,
    value: &mut Option<T>,
    default: T,
) {
    ui.horizontal(|ui| {
        let mut enabled = value.is_some();
        if ui.checkbox(&mut enabled, label).changed() {
            *value = enabled.then_some(default);
        }
        if let Some(v) = value {
            ui.add(egui::DragValue::new(v).speed(0.05));
        } else {
            ui.weak("Unchanged");
        }
    });
}
