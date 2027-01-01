//! Retain reply formatting, never interaction state or screen coordinates.
//! egui still lays out selectable labels at the current dock width and scale.
use super::{project_link, selectable};
use egui::{Color32, FontId, RichText, TextStyle, Ui, text::LayoutJob};
use markdown::mdast::Node;
use std::{
    collections::hash_map::Entry,
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(PartialEq)]
struct Appearance {
    body: FontId,
    mono: FontId,
    text: Color32,
    strong: Color32,
    code: Color32,
}

impl Appearance {
    fn read(ui: &Ui) -> Self {
        Self {
            body: TextStyle::Body.resolve(ui.style()),
            mono: TextStyle::Monospace.resolve(ui.style()),
            text: ui.visuals().text_color(),
            strong: ui.visuals().strong_text_color(),
            code: ui.visuals().code_bg_color,
        }
    }
}

pub(super) struct Reply {
    source: String,
    project: Option<PathBuf>,
    appearance: Appearance,
    blocks: Vec<Block>,
}

enum Block {
    Prose(Arc<LayoutJob>),
    Code(Option<String>, String),
    List(Vec<(String, Vec<Block>)>),
    Separator,
    Literal(String),
    Link {
        label: String,
        path: PathBuf,
        line: usize,
    },
}

impl Reply {
    pub(super) fn show(
        ui: &mut Ui,
        cache: Entry<'_, (usize, usize), Self>,
        source: &str,
        project: Option<&Path>,
        open: &mut Option<(PathBuf, usize)>,
    ) {
        let appearance = Appearance::read(ui);
        let reply = match cache {
            Entry::Occupied(entry)
                if entry.get().source == source
                    && entry.get().project.as_deref() == project
                    && entry.get().appearance == appearance =>
            {
                entry.into_mut()
            }
            other => other
                .insert_entry(Self::prepare(source, project, appearance))
                .into_mut(),
        };
        for block in &reply.blocks {
            block.show(ui, open);
        }
    }

    fn prepare(source: &str, project: Option<&Path>, appearance: Appearance) -> Self {
        let mut blocks = Vec::new();
        if let Ok(root) = markdown::to_mdast(source, &markdown::ParseOptions::gfm()) {
            for node in root.children().into_iter().flatten() {
                blocks.push(Block::prepare(node, source, &appearance));
                if let Some(root) = project {
                    collect_links(node, root, &mut blocks);
                }
            }
        } else {
            blocks.push(Block::Literal(source.to_owned()));
        }
        Self {
            source: source.to_owned(),
            project: project.map(Path::to_owned),
            appearance,
            blocks,
        }
    }
}

fn collect_links(node: &Node, root: &Path, blocks: &mut Vec<Block>) {
    if let Node::Link(link) = node
        && let Some((path, line)) = project_link(root, &link.url)
    {
        blocks.push(Block::Link {
            label: format!("Open {} · line {line}", path.display()),
            path,
            line,
        });
    }
    for child in node.children().into_iter().flatten() {
        collect_links(child, root, blocks);
    }
}

impl Block {
    fn prepare(node: &Node, source: &str, appearance: &Appearance) -> Self {
        match node {
            Node::Code(code) => Self::Code(code.lang.clone(), code.value.clone()),
            Node::List(list) => Self::List(
                list.children
                    .iter()
                    .enumerate()
                    .map(|(i, item)| {
                        let label = if list.ordered {
                            format!("{}.", list.start.unwrap_or(1) as usize + i)
                        } else {
                            "•".into()
                        };
                        let children = item
                            .children()
                            .into_iter()
                            .flatten()
                            .map(|n| Self::prepare(n, source, appearance))
                            .collect();
                        (label, children)
                    })
                    .collect(),
            ),
            Node::Heading(_) | Node::Paragraph(_) => {
                let mut job = LayoutJob::default();
                let mut style = egui::TextFormat::simple(appearance.body.clone(), appearance.text);
                if matches!(node, Node::Heading(_)) {
                    style.font_id.size += 3.;
                    style.color = appearance.strong;
                }
                inline(appearance, node, style, &mut job, source);
                Self::Prose(Arc::new(job))
            }
            Node::ThematicBreak(_) => Self::Separator,
            _ => Self::Literal(literal(node, source).to_owned()),
        }
    }

    fn show(&self, ui: &mut Ui, open: &mut Option<(PathBuf, usize)>) {
        match self {
            Self::Prose(job) => selectable(ui, Arc::clone(job)),
            Self::Code(lang, code) => {
                egui::Frame::group(ui.style())
                    .fill(ui.visuals().extreme_bg_color)
                    .show(ui, |ui| {
                        if let Some(lang) = lang {
                            ui.weak(lang);
                        }
                        selectable(ui, RichText::new(code).monospace());
                    });
            }
            Self::List(items) => {
                for (label, children) in items {
                    ui.horizontal_top(|ui| {
                        ui.weak(label);
                        ui.vertical(|ui| {
                            for child in children {
                                child.show(ui, open);
                            }
                        });
                    });
                }
            }
            Self::Separator => {
                ui.separator();
            }
            Self::Literal(text) => selectable(ui, text),
            Self::Link { label, path, line } => {
                if ui.link(label).clicked() {
                    *open = Some((path.clone(), *line));
                }
            }
        }
    }
}

fn literal<'a>(node: &Node, source: &'a str) -> &'a str {
    node.position()
        .and_then(|p| source.get(p.start.offset..p.end.offset))
        .unwrap_or_default()
}

fn inline(
    appearance: &Appearance,
    node: &Node,
    mut style: egui::TextFormat,
    job: &mut egui::text::LayoutJob,
    source: &str,
) {
    match node {
        Node::Text(text) => return job.append(&text.value, 0., style),
        Node::Break(_) => return job.append("\n", 0., style),
        Node::InlineCode(code) => {
            style.font_id = appearance.mono.clone();
            style.background = appearance.code;
            return job.append(&code.value, 0., style);
        }
        Node::Strong(_) => style.color = appearance.strong,
        Node::Emphasis(_) => style.italics = true,
        Node::Paragraph(_) | Node::Heading(_) => {}
        _ => return job.append(literal(node, source), 0., style),
    }
    for child in node.children().into_iter().flatten() {
        inline(appearance, child, style.clone(), job, source);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn cached_reply_follows_content_appearance_and_project_access() {
        let ctx = egui::Context::default();
        let mut cache = HashMap::new();
        let root = std::env::temp_dir().join("qt-reply-scope");
        let other = root.join("another");
        let url = reqwest::Url::from_file_path(root.join("draft.md")).unwrap();
        let source = format!("Tide [one]({url})");
        let mut frame = |text: &str, scope: Option<&Path>, color| {
            let mut output = ctx.run_ui(Default::default(), |ui| {
                ui.visuals_mut().override_text_color = Some(color);
                Reply::show(ui, cache.entry((0, 0)), text, scope, &mut None);
            });
            output.textures_delta.clear();
            let blocks = &cache[&(0, 0)].blocks;
            let Block::Prose(job) = &blocks[0] else {
                panic!("expected a paragraph")
            };
            let links = blocks
                .iter()
                .filter_map(|block| match block {
                    Block::Link { path, line, .. } => Some((path.clone(), *line)),
                    _ => None,
                })
                .collect::<Vec<_>>();
            (job.clone(), links)
        };
        let (first, links) = frame(&source, Some(&root), Color32::WHITE);
        assert_eq!(links, [(PathBuf::from("draft.md"), 1)]);
        let (repeat, _) = frame(&source, Some(&root), Color32::WHITE);
        assert!(Arc::ptr_eq(&first, &repeat));
        assert!(frame(&source, None, Color32::WHITE).1.is_empty());
        assert!(frame(&source, Some(&other), Color32::WHITE).1.is_empty());
        let (new, links) = frame("Moon [two](notes.md#L3)", Some(&root), Color32::WHITE);
        assert!(new.text.starts_with("Moon"));
        assert_eq!(links, [(PathBuf::from("notes.md"), 3)]);
        let (dim, _) = frame("Moon [two](notes.md#L3)", Some(&root), Color32::GRAY);
        assert_eq!(dim.sections[0].format.color, Color32::GRAY);
    }
}
