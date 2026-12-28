//! Layer scenes by distance from the entry. A back edge travels above the
//! columns, so cycles and joins never require duplicating a scene card.
use super::*;
use std::collections::{BTreeMap, VecDeque};

const WIDTH: f32 = 344.;
const GAP: f32 = 64.;
const HEADER: f32 = 66.;
const ROW: f32 = 34.;
const FOOT: f32 = 44.;
const PAD: f32 = 32.;

struct CardPosition {
    x: f32,
    y: f32,
    height: f32,
    index: usize,
}

pub(in crate::workspace::editor) struct Board {
    pub(super) graph: Arc<StoryStructure>,
    book: Book,
    cards: BTreeMap<String, CardPosition>,
    issues: BTreeMap<String, Vec<String>>,
    width: f32,
    height: f32,
    selected: String,
}

impl Board {
    fn new(book: Book, graph: StoryStructure) -> Self {
        let issues = graph.diagnostics_by_scene(&book);
        let indices = book
            .scenes
            .iter()
            .enumerate()
            .map(|(i, s)| (s.id.as_str(), i))
            .collect::<HashMap<_, _>>();
        let mut cards = BTreeMap::new();
        let mut width = 0_f32;
        let mut height = PAD;
        let mut roots = graph.entry.iter().chain(book.scenes.iter().map(|s| &s.id));
        // Pack disconnected components below the main path, in manuscript order.
        while let Some(root) =
            roots.find(|id| indices.contains_key(id.as_str()) && !cards.contains_key(id.as_str()))
        {
            let mut next_y = Vec::new();
            let mut queue = VecDeque::from([(root, 0usize)]);
            let top = height;
            while let Some((id, depth)) = queue.pop_front() {
                let Some(&index) = indices.get(id.as_str()) else {
                    continue;
                };
                if cards.contains_key(id) {
                    continue;
                }
                let choices = graph.choices.get(id);
                let rows = choices.map_or(0, Vec::len);
                let h = HEADER
                    + FOOT
                    + ROW * rows as f32
                    + if issues.contains_key(id) { 24. } else { 0. };
                let x = PAD + depth as f32 * (WIDTH + GAP);
                if depth == next_y.len() {
                    next_y.push(top)
                }
                let y = next_y[depth];
                cards.insert(
                    id.clone(),
                    CardPosition {
                        x,
                        y,
                        height: h,
                        index,
                    },
                );
                next_y[depth] += h + 24.;
                width = width.max(x + WIDTH + PAD);
                height = height.max(next_y[depth]);
                for choice in choices.into_iter().flatten() {
                    queue.push_back((&choice.to, depth + 1));
                }
            }
        }
        let selected = graph.entry.clone().unwrap_or_default();
        Self {
            book,
            graph: Arc::new(graph),
            cards,
            issues,
            width,
            height,
            selected,
        }
    }

    fn focus(&mut self, id: &str, scroll: &ScrollHandle) {
        if let Some(pos) = self.cards.get(id) {
            self.selected = id.to_owned();
            scroll.set_offset(point(px(PAD - pos.x), px(PAD - pos.y)));
        }
    }

    fn edges(&self, cx: &App) -> impl IntoElement {
        let mut paths = Vec::new();
        for (source, choices) in &self.graph.choices {
            let Some(a) = self.cards.get(source) else {
                continue;
            };
            for (i, choice) in choices.iter().enumerate() {
                let Some(b) = self.cards.get(&choice.to) else {
                    continue;
                };
                let active = self.selected == *source || self.selected == choice.to;
                let x = a.x + WIDTH;
                let y = a.y + HEADER + ROW * (i as f32 + 0.5);
                let end = b.y + 40.;
                let mut points = vec![(x, y), (x + 12., y)];
                if b.x <= x {
                    let rail = 10. + (i % 4) as f32 * 4.;
                    points.extend([
                        (x + 18., y),
                        (x + 18., rail),
                        (b.x - 18., rail),
                        (b.x - 18., end),
                    ]);
                }
                points.extend([(b.x - 12., end), (b.x, end)]);
                paths.push((points, active));
            }
        }
        let muted = cx.theme().muted_foreground;
        let primary = cx.theme().primary;
        canvas(
            move |_, _, _| paths,
            move |bounds, paths, window, _| {
                let at = |x, y| bounds.origin + point(px(x), px(y));
                for (points, active) in paths {
                    let mut path = PathBuilder::stroke(px(if active { 2. } else { 1.4 }));
                    let (x, y) = points[0];
                    path.move_to(at(x, y));
                    for &(x, y) in &points[1..] {
                        path.line_to(at(x, y))
                    }
                    let (x, y) = points[points.len() - 1];
                    path.move_to(at(x - 7., y - 5.));
                    path.line_to(at(x, y));
                    path.line_to(at(x - 7., y + 5.));
                    if let Ok(path) = path.build() {
                        window.paint_path(path, if active { primary } else { muted })
                    }
                }
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }
}

impl Workspace {
    pub(in crate::workspace::editor::novel) fn open_graph(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.require_saved(w, cx) {
            return;
        }
        self.editor.novel.busy = true;
        self.editor_job(
            |root| {
                let book = Book::load(&root)?;
                let graph = StoryStructure::load(&root)?.unwrap_or_default();
                Ok(Board::new(book, graph))
            },
            |this, result, w, cx| {
                this.editor.novel.busy = false;
                match result {
                    Ok(mut board) => {
                        if let Some(BookReport::Graph(old)) = &this.editor.novel.report {
                            board.selected = old.selected.clone();
                        } else {
                            this.editor.novel.graph_scroll = ScrollHandle::new();
                        }
                        this.editor.novel.book = Some(board.book.clone());
                        this.editor.novel.report = Some(BookReport::Graph(Box::new(board)));
                    }
                    Err(err) => editor_error("Cannot open story graph", &err, w, cx),
                }
                cx.notify()
            },
            w,
            cx,
        );
    }

    fn focus_graph_scene(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(BookReport::Graph(board)) = &mut self.editor.novel.report {
            board.focus(id, &self.editor.novel.graph_scroll);
            cx.notify();
        }
    }

    pub(in crate::workspace::editor::novel) fn graph_toolbar(
        &self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        h_flex()
            .gap_1()
            .flex_wrap()
            .child(
                Button::new("cards-view")
                    .small()
                    .label("Corkboard")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.editor.novel.report = Some(BookReport::Cards);
                        cx.notify()
                    })),
            )
            .child(
                Button::new("jump-scene")
                    .small()
                    .label("Find scene")
                    .on_click(cx.listener(|this, _, w, cx| {
                        let Some(BookReport::Graph(board)) = &this.editor.novel.report else {
                            return;
                        };
                        let items = board
                            .book
                            .scenes
                            .iter()
                            .map(|s| {
                                PickerItem::new(s.id.clone(), s.title.clone()).detail(s.id.clone())
                            })
                            .collect();
                        this.pick(
                            "Find scene",
                            items,
                            |this, id, _, cx| this.focus_graph_scene(&id, cx),
                            w,
                            cx,
                        );
                    })),
            )
            .child(
                Button::new("graph-report")
                    .small()
                    .label("Diagnostics")
                    .on_click(cx.listener(|this, _, w, cx| this.show_graph_report(w, cx))),
            )
            .child(
                Button::new("graph-reload")
                    .small()
                    .label("Refresh")
                    .on_click(cx.listener(|this, _, w, cx| this.open_graph(w, cx))),
            )
            .child(
                Button::new("graph-start")
                    .small()
                    .primary()
                    .label("Preview")
                    .on_click(cx.listener(|this, _, w, cx| this.start_reader(w, cx))),
            )
    }

    pub(in crate::workspace::editor::novel) fn graph_canvas(
        &self,
        board: &Board,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mut canvas = div()
            .relative()
            .flex_none()
            .w(px(board.width))
            .h(px(board.height))
            .child(board.edges(cx));
        for (id, pos) in &board.cards {
            canvas = canvas.child(self.graph_card(board, id, pos, cx));
        }
        v_flex()
            .flex_none()
            .w(px(board.width))
            .items_start()
            .when_some(board.issues.get(""), |el, issues| {
                el.child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().warning)
                        .child(issues.join("  ")),
                )
            })
            .child(canvas)
    }

    fn graph_card(
        &self,
        board: &Board,
        id: &str,
        pos: &CardPosition,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme().clone();
        let scene = &board.book.scenes[pos.index];
        let is_entry = board.graph.entry.as_deref() == Some(id);
        let ending = board.graph.endings.contains(id);
        let selected = board.selected == id;
        let mut panel = v_flex()
            .id(SharedString::from(format!("scene-node-{id}")))
            .absolute()
            .left(px(pos.x))
            .top(px(pos.y))
            .w(px(WIDTH))
            .h(px(pos.height))
            .rounded_lg()
            .border_1()
            .bg(theme.secondary)
            .border_color(if selected {
                theme.primary
            } else {
                theme.border
            })
            .child(
                v_flex()
                    .id(("open-scene", pos.index))
                    .h(px(HEADER - 1.))
                    .flex_none()
                    .px_3()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(theme.primary.opacity(0.10)))
                    .child(
                        h_flex()
                            .gap_2()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(id.to_owned())
                            .when(is_entry, |row| {
                                row.child(div().text_color(theme.primary).child("ENTRY"))
                            })
                            .when(ending, |row| {
                                row.child(div().text_color(theme.success).child("ENDING"))
                            }),
                    )
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(scene.title.clone()),
                    )
                    .on_click(cx.listener({
                        let path = scene.path();
                        move |this, _, w, cx| this.open_file(path.clone(), w, cx)
                    })),
            );
        for (i, choice) in board
            .graph
            .choices
            .get(id)
            .into_iter()
            .flatten()
            .enumerate()
        {
            let target = board
                .cards
                .get(&choice.to)
                .map(|p| &board.book.scenes[p.index]);
            let name = target
                .map(|s| s.title.clone())
                .unwrap_or_else(|| format!("Missing: {}", choice.to));
            let destination = choice.to.clone();
            let valid = target.is_some();
            let follow = div()
                .id(SharedString::from(format!("follow-{id}-{i}")))
                .flex_1()
                .min_w_0()
                .cursor_pointer()
                .text_sm()
                .truncate()
                .text_color(if valid {
                    theme.foreground
                } else {
                    theme.warning
                })
                .hover(|s| s.text_color(theme.primary))
                .child(format!(
                    "{}{} → {}",
                    if choice.conditional() {
                        "[conditional] "
                    } else if !choice.rules.is_empty() {
                        "[effect] "
                    } else {
                        ""
                    },
                    choice.label,
                    name
                ))
                .on_click(cx.listener(move |this, _, w, cx| {
                    if valid {
                        this.focus_graph_scene(&destination, cx);
                    } else {
                        w.push_notification(
                            Notification::warning(
                                "Missing destination. Edit the choice to reconnect it.",
                            ),
                            cx,
                        );
                    }
                }));
            let source = id.to_owned();
            let link = choice.clone();
            let edit = Button::new(SharedString::from(format!("edit-{id}-{i}")))
                .small()
                .ghost()
                .label("Edit")
                .on_click(cx.listener(move |this, _, w, cx| {
                    this.edit_link_menu(source.clone(), link.clone(), w, cx);
                }));
            panel = panel.child(
                h_flex()
                    .id(SharedString::from(format!("route-{id}-{i}")))
                    .flex_none()
                    .h(px(ROW))
                    .px_2()
                    .gap_1()
                    .border_t_1()
                    .border_color(theme.border)
                    .child(follow)
                    .child(edit),
            );
        }
        let source = id.to_owned();
        let discovery = source.clone();
        let start = source.clone();
        let end = start.clone();
        panel
            .when_some(board.issues.get(id), |card, issues| {
                card.child(
                    div()
                        .h(px(24.))
                        .px_2()
                        .text_xs()
                        .text_color(theme.warning)
                        .truncate()
                        .child(issues.join(" · ")),
                )
            })
            .child(
                h_flex()
                    .h(px(FOOT - 1.))
                    .px_2()
                    .gap_1()
                    .border_t_1()
                    .border_color(theme.border)
                    .child(
                        Button::new(("add", pos.index))
                            .small()
                            .disabled(ending)
                            .label("+ Choice")
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.choice_form(source.clone(), None, w, cx)
                            })),
                    )
                    .child(
                        Button::new(("discovery", pos.index))
                            .small()
                            .ghost()
                            .label(if board.graph.discoveries.contains_key(id) {
                                "Gives •"
                            } else {
                                "Gives"
                            })
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.discovery_form(discovery.clone(), w, cx)
                            })),
                    )
                    .child(
                        Button::new(("entry", pos.index))
                            .small()
                            .ghost()
                            .disabled(is_entry)
                            .label(if is_entry { "Entry" } else { "Set entry" })
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.set_graph_entry(start.clone(), w, cx)
                            })),
                    )
                    .child(
                        Button::new(("ending", pos.index))
                            .small()
                            .ghost()
                            .label(if ending { "Unmark" } else { "End here" })
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.toggle_graph_ending(end.clone(), w, cx)
                            })),
                    ),
            )
    }
    fn edit_link_menu(
        &self,
        source: String,
        choice: Choice,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let items = vec![
            PickerItem::new("edit", "Change destination, label or rules")
                .detail(format!("{} → {}", choice.label, choice.to)),
            PickerItem::new("remove", "Remove choice"),
        ];
        self.pick(
            "Edit choice",
            items,
            move |this, action, w, cx| {
                if action == "edit" {
                    this.choice_form(source.clone(), Some(choice.clone()), w, cx)
                } else {
                    this.delete_choice(source.clone(), choice.clone(), w, cx)
                }
            },
            w,
            cx,
        );
    }
}
