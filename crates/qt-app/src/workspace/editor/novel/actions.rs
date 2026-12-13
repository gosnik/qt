use super::*;
use anyhow::{Result, ensure};
use qt_novel::StoryEntry;

impl Workspace {
    fn require_saved(&self, window: &mut Window, cx: &mut App) -> bool {
        if self.editor.busy_or_dirty() || self.editor.novel.busy {
            window.push_notification(
                Notification::warning("Save open edits and wait for pending operations first."),
                cx,
            );
            return false;
        }
        true
    }

    fn book_job(
        &mut self,
        work: impl FnOnce(&Path) -> Result<String> + Send + 'static,
        restore: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.require_saved(window, cx) {
            return;
        }
        self.editor.novel.busy = true;
        self.editor_job(
            move |root| qt_novel::with_book_lock(&root, work),
            move |this, result, window, cx| {
                this.editor.novel.busy = false;
                match result {
                    Ok(message) => {
                        window.push_notification(Notification::info(message), cx);
                        if restore {
                            this.editor.tabs.retain(|doc| doc.dirty || doc.saving);
                            this.editor.novel.review = None;
                            this.editor.novel.report = None;
                        }
                        this.reload_book(restore, window, cx);
                    }
                    Err(err) => editor_error("Novel operation failed", &err, window, cx),
                }
                cx.notify();
            },
            window,
            cx,
        );
    }

    pub(super) fn modify_book(
        &mut self,
        edit: impl FnOnce(&mut Book, &Path) -> Result<()> + Send + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(expected) = self.editor.novel.book.clone() else {
            return;
        };
        self.book_job(
            move |root| {
                let mut book = Book::load(root)?;
                ensure!(
                    book == expected,
                    "The manuscript changed on disk. Refresh the novel first."
                );
                edit(&mut book, root)?;
                let disk = Book::load(root)?;
                if disk != book {
                    ensure!(
                        disk == expected,
                        "The manuscript changed while editing. Refresh the novel first."
                    );
                    book.save(root)?;
                }
                Ok("Manuscript updated".into())
            },
            false,
            window,
            cx,
        );
    }

    pub(super) fn new_scene(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.form(
            "New scene",
            vec![("Title", String::new())],
            |this, v, w, cx| {
                this.modify_book(
                    move |book, root| {
                        ensure!(!v[0].trim().is_empty(), "Give the scene a title");
                        book.add_scene(root, v[0].trim())
                    },
                    w,
                    cx,
                )
            },
            window,
            cx,
        );
    }

    pub(super) fn scene_details(&self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(scene) = self.current_scene().cloned() else {
            return;
        };
        self.form(
            "Scene details",
            vec![
                ("Title", scene.title),
                ("Chapter", scene.chapter),
                ("Point of view", scene.pov),
                ("Day", scene.day.to_string()),
                ("Location", scene.location),
                ("Status", scene.status),
                ("Summary", scene.summary),
            ],
            move |this, v, w, cx| {
                let id = scene.id.clone();
                this.modify_book(
                    move |book, _| {
                        let i = scene_index(book, &id)?;
                        let scene = &mut book.scenes[i];
                        ensure!(!v[0].trim().is_empty(), "Title cannot be empty");
                        scene.title = v[0].clone();
                        scene.chapter = v[1].clone();
                        scene.pov = v[2].clone();
                        scene.day = v[3].parse()?;
                        scene.location = v[4].clone();
                        scene.status = v[5].clone();
                        scene.summary = v[6].clone();
                        Ok(())
                    },
                    w,
                    cx,
                )
            },
            w,
            cx,
        )
    }

    fn book_settings(&self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(book) = self.editor.novel.book.clone() else {
            return;
        };
        self.form(
            "Book settings",
            vec![
                ("Title", book.title),
                ("Author", book.author),
                ("Word target", book.target.to_string()),
                ("Daily target", book.daily_target.to_string()),
                ("Front matter", book.front_matter.replace('\n', "\\n")),
                ("Headings", book.headings.to_string()),
            ],
            |this, v, w, cx| {
                this.modify_book(
                    move |book, _| {
                        book.title = v[0].clone();
                        book.author = v[1].clone();
                        book.target = v[2].parse()?;
                        book.daily_target = v[3].parse()?;
                        book.front_matter = v[4].replace("\\n", "\n");
                        book.headings = v[5].parse()?;
                        Ok(())
                    },
                    w,
                    cx,
                )
            },
            w,
            cx,
        )
    }

    pub(super) fn novel_menu(&self, w: &mut Window, cx: &mut Context<Self>) {
        let items = [
            ("settings", "Book settings and targets"),
            (
                "typewriter",
                if self.editor.novel.typewriter {
                    "Disable typewriter scrolling"
                } else {
                    "Enable typewriter scrolling"
                },
            ),
            ("new", "Add scene"),
            ("details", "Scene details"),
            ("cards", "Corkboard"),
            ("outline", "Outline"),
            ("search", "Search manuscript"),
            ("note", "Record a story fact"),
            ("approval", "Review and approve story facts"),
            ("beat", "Record an arc beat"),
            ("plot", "Open or resolve a thread"),
            ("plan", "Add a scene plan"),
            ("bible", "Story bible"),
            ("profile", "Character profile"),
            ("character", "Character knowledge through current scene"),
            ("timeline", "Timeline"),
            ("continuity", "Check continuity"),
            ("threads", "Plot threads"),
            ("arcs", "Character arcs"),
            ("pacing", "Pacing"),
            ("snapshot", "Create snapshot"),
            ("compare", "Compare snapshot"),
            ("restore", "Restore snapshot"),
            ("alternate", "Create alternate draft"),
            ("drafts", "Open alternate draft"),
            ("compile", "Publish manuscript"),
            ("refresh", "Refresh novel from disk"),
        ]
        .into_iter()
        .map(|(id, title)| PickerItem::new(id, title))
        .collect();
        self.pick(
            "Novel",
            items,
            |this, action, w, cx| {
                this.set_project_view(View::Editor, w, cx);
                match action.as_str() {
                    "settings" => this.book_settings(w, cx),
                    "new" => this.new_scene(w, cx),
                    "typewriter" => {
                        this.editor.novel.typewriter = !this.editor.novel.typewriter;
                        let padding = this.editor.novel.typewriter.then_some(14);
                        for doc in &this.editor.tabs {
                            if this.is_prose(&doc.path) {
                                doc.input.update(cx, |s, cx| {
                                    s.set_cursor_surrounding_lines(padding, w, cx);
                                    s.set_scroll_beyond_last_line(padding, w, cx);
                                });
                            }
                        }
                        cx.notify();
                    }
                    "details" => this.scene_details(w, cx),
                    "refresh" => this.reload_book(false, w, cx),
                    "note" => this.story_note(w, cx),
                    "approval" => this.review_notes(w, cx),
                    "beat" => this.record_beat("arcs".into(), w, cx),
                    "plot" => this.record_beat("threads".into(), w, cx),
                    "plan" => this.record_beat("plans".into(), w, cx),
                    "cards" => {
                        this.editor.novel.cards = true;
                        this.editor.novel.report = Some(String::new());
                        cx.notify();
                    }
                    "snapshot" | "alternate" => this.form(
                        "Save a copy",
                        vec![("Name", String::new())],
                        move |this, v, w, cx| {
                            let alternate = action == "alternate";
                            this.book_job(
                                move |root| {
                                    let book = Book::load(root)?;
                                    ensure!(!v[0].trim().is_empty(), "Enter a name");
                                    if alternate {
                                        let alt = book.create_alternate(root, &v[0])?;
                                        Ok(format!(
                                            "Saved {}. Use Open alternate draft to edit it.",
                                            alt.title
                                        ))
                                    } else {
                                        Ok(format!(
                                            "Saved snapshot {}",
                                            book.create_snapshot(root, &v[0])?.label
                                        ))
                                    }
                                },
                                false,
                                w,
                                cx,
                            )
                        },
                        w,
                        cx,
                    ),
                    "compare" | "restore" | "drafts" => this.versions(action, w, cx),
                    "compile" => this.pick(
                        "Publish manuscript",
                        ["md", "docx", "epub", "pdf"]
                            .into_iter()
                            .map(|fmt| PickerItem::new(fmt, fmt.to_uppercase()))
                            .collect(),
                        |this, fmt, w, cx| {
                            this.book_job(
                                move |root| {
                                    let path = qt_novel::compile(root, &Book::load(root)?, &fmt)?;
                                    Ok(format!("Published {}", path.display()))
                                },
                                false,
                                w,
                                cx,
                            )
                        },
                        w,
                        cx,
                    ),
                    "search" | "profile" | "character" => this.form(
                        "Search saved scenes",
                        vec![(
                            if action == "search" {
                                "Search for"
                            } else {
                                "Character"
                            },
                            String::new(),
                        )],
                        move |this, v, w, cx| {
                            let through = this.current_scene().map(|s| s.id.clone());
                            if action == "character" && through.is_none() {
                                window_scene_warning(w, cx);
                                return;
                            }
                            this.show_story(
                                action.clone(),
                                v[0].clone(),
                                if action == "character" { through } else { None },
                                w,
                                cx,
                            )
                        },
                        w,
                        cx,
                    ),
                    _ => this.show_story(action, String::new(), None, w, cx),
                }
            },
            w,
            cx,
        )
    }

    fn show_story(
        &self,
        view: String,
        query: String,
        through: Option<String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.require_saved(w, cx) {
            return;
        }
        let index = self.editor.novel.index.clone();
        self.show_report(
            move |root| index.report(root, &Book::load(root)?, &view, &query, through.as_deref()),
            w,
            cx,
        );
    }

    fn show_report(
        &self,
        work: impl FnOnce(&Path) -> Result<String> + Send + 'static,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.editor_job(
            move |root| work(&root),
            |this, result, w, cx| {
                match result {
                    Ok(text) => {
                        this.editor.novel.cards = false;
                        this.editor.novel.report = Some(text);
                    }
                    Err(err) => editor_error("Could not generate report", &err, w, cx),
                }
                cx.notify();
            },
            w,
            cx,
        )
    }

    fn versions(&self, action: String, w: &mut Window, cx: &mut Context<Self>) {
        let drafts = action == "drafts";
        self.editor_job(
            move |root| {
                Ok(if drafts {
                    Book::list_alternates(&root)?
                        .into_iter()
                        .map(|v| PickerItem::new(v.id, v.title).detail(v.created_at))
                        .collect::<Vec<_>>()
                } else {
                    Book::list_snapshots(&root)?
                        .into_iter()
                        .map(|v| PickerItem::new(v.id, v.label).detail(v.created_at))
                        .collect()
                })
            },
            move |this, result, w, cx| match result {
                Ok(items) => this.pick(
                    "Choose a version",
                    items,
                    move |this, id, w, cx| {
                        if drafts {
                            this.editor_job(
                                move |root| {
                                    let draft = Book::load_alternate(&root, &id)?;
                                    let label = Book::list_alternates(&root)?
                                        .into_iter()
                                        .find(|a| a.id == id)
                                        .map(|a| a.title)
                                        .unwrap_or_else(|| id.clone());
                                    let path = root.join(".qt/alternates").join(id);
                                    Ok((path, format!("{} · {label}", draft.title)))
                                },
                                |_, result, w, cx| match result {
                                    Ok((path, title)) => cx.emit(
                                        crate::workspace::WorkspaceEvent::OpenNovel(path, title),
                                    ),
                                    Err(err) => {
                                        editor_error("Could not open alternate", &err, w, cx)
                                    }
                                },
                                w,
                                cx,
                            );
                        } else if action == "compare" {
                            this.show_report(
                                move |root| qt_novel::comparison_report(root, &id),
                                w,
                                cx,
                            );
                        } else {
                            this.confirm_restore(id, w, cx);
                        }
                    },
                    w,
                    cx,
                ),
                Err(err) => editor_error("Could not list versions", &err, w, cx),
            },
            w,
            cx,
        )
    }

    pub(super) fn confirm_recovery(&self, w: &mut Window, cx: &mut Context<Self>) {
        let weak = cx.entity().downgrade();
        w.open_alert_dialog(cx,move|dialog,_,_|{
            let weak=weak.clone();
            dialog.confirm().title("An earlier restore was interrupted")
                .description("Recover the book from its pre-restore snapshot? The current files will also be backed up.")
                .ok_text("Recover book")
                .on_ok(move|_,w,cx|{
                    let _=weak.update(cx,|this,cx|{
                        this.book_job(|root|{
                            Book::recover_interrupted_restore(root)?;
                            Ok("Manuscript recovered".into())
                        },true,w,cx)
                    });
                    true
                })
        });
    }

    fn confirm_restore(&self, id: String, w: &mut Window, cx: &mut Context<Self>) {
        let weak = cx.entity().downgrade();
        let description = "Restore saved novel files after taking a recovery snapshot?";
        w.open_alert_dialog(cx, move |dialog, _, _| {
            let id = id.clone();
            let weak = weak.clone();
            dialog
                .confirm()
                .title("Restore manuscript?")
                .description(description)
                .ok_text("Restore")
                .on_ok(move |_, w, cx| {
                    let id = id.clone();
                    let _ = weak.update(cx, |this, cx| {
                        this.book_job(
                            move |root| {
                                Book::restore_snapshot(root, &id)?;
                                Ok("Snapshot restored".into())
                            },
                            true,
                            w,
                            cx,
                        )
                    });
                    true
                })
        });
    }

    fn story_note(&self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(scene) = self.current_scene() else {
            window_scene_warning(w, cx);
            return;
        };
        let id = scene.id.clone();
        let quote = self
            .editor
            .current()
            .map(|doc| doc.input.read(cx).selected_value().to_string())
            .unwrap_or_default();
        let fields = vec![
            ("Subject", scene.pov.clone()),
            ("Attribute", String::new()),
            ("Claim", String::new()),
            ("Known by", String::new()),
            ("Source quote", quote),
            ("State", "proposed".into()),
        ];
        self.form(
            "Record a fact from this scene",
            fields,
            move |this, v, w, cx| {
                let entry = StoryEntry::Fact {
                    subject: v[0].clone(),
                    attribute: v[1].clone(),
                    claim: v[2].clone(),
                    known_by: v[3].clone(),
                    quote: v[4].clone(),
                    state: v[5].clone(),
                };
                this.append_note(id.clone(), entry, w, cx);
            },
            w,
            cx,
        )
    }

    fn append_note(
        &mut self,
        id: String,
        entry: StoryEntry,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.book_job(
            move |root| {
                let files = EditorFiles::open(root)?;
                let path = "story/notes.json";
                let before = files.load(path)?.contents;
                scene_index(&Book::load(root)?, &id)?;
                let after = entry.append(&before, &id)?;
                files.save(path, &before, &after)?;
                Ok("Story notes saved".into())
            },
            false,
            w,
            cx,
        )
    }
}

fn window_scene_warning(w: &mut Window, cx: &mut App) {
    w.push_notification(Notification::warning("Open a manuscript scene first."), cx);
}

impl Workspace {
    fn record_beat(&self, kind: String, w: &mut Window, cx: &mut Context<Self>) {
        let Some(scene) = self.current_scene() else {
            window_scene_warning(w, cx);
            return;
        };
        let id = scene.id.clone();
        let (title, label) = match kind.as_str() {
            "arcs" => ("Record an arc beat", "Arc name"),
            "threads" => ("Open or resolve a thread", "Thread name"),
            _ => ("Plan a scene", "Plan name"),
        };
        let mut fields = vec![(label, String::new())];
        if kind == "threads" {
            fields.push(("State", "open".into()));
        } else {
            fields.push(("Description", String::new()));
        }
        self.form(
            title,
            fields,
            move |this, v, w, cx| {
                let title = v[0].clone();
                let description = v[1].clone();
                let entry = match kind.as_str() {
                    "threads" => StoryEntry::Thread {
                        title,
                        state: description,
                    },
                    "arcs" => StoryEntry::Beat { title, description },
                    _ => StoryEntry::Plan { title, description },
                };
                this.append_note(id.clone(), entry, w, cx);
            },
            w,
            cx,
        )
    }

    fn review_notes(&self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.require_saved(w, cx) {
            return;
        }
        self.editor_job(
            |root| {
                let before = EditorFiles::open(root)?.load("story/notes.json")?.contents;
                let data: serde_json::Value = serde_json::from_str(&before)?;
                let records = data["notes"]
                    .as_array()
                    .ok_or_else(|| anyhow::anyhow!("Expected a notes array"))?;
                let items = records
                    .iter()
                    .enumerate()
                    .map(|(i, r)| {
                        let field = |key: &str| r[key].as_str().unwrap_or_default();
                        PickerItem::new(
                            i.to_string(),
                            format!(
                                "{} · {} · {}",
                                field("subject"),
                                field("attribute"),
                                field("claim")
                            ),
                        )
                        .detail(format!(
                            "{} · {}",
                            field("state"),
                            r["sources"]
                        ))
                    })
                    .collect();
                Ok((before, items))
            },
            |this, result, w, cx| match result {
                Ok((before, items)) => this.pick(
                    "Review story facts",
                    items,
                    move |this, index, w, cx| {
                        let before = before.clone();
                        let choices = [
                            ("approved", "Approve as canon"),
                            ("proposed", "Mark as inference"),
                            ("rejected", "Discard"),
                        ]
                        .into_iter()
                        .map(|(id, label)| PickerItem::new(id, label))
                        .collect();
                        this.pick(
                            "Set fact status",
                            choices,
                            move |this, status, w, cx| {
                                let before = before.clone();
                                let index = index.clone();
                                this.book_job(
                                    move |root| {
                                        let mut data: serde_json::Value =
                                            serde_json::from_str(&before)?;
                                        let record = data["notes"]
                                            .get_mut(index.parse::<usize>()?)
                                            .filter(|v| v.is_object())
                                            .ok_or_else(|| anyhow::anyhow!("Invalid note"))?;
                                        record["state"] = status.into();
                                        EditorFiles::open(root)?.save(
                                            "story/notes.json",
                                            &before,
                                            &serde_json::to_string_pretty(&data)?,
                                        )?;
                                        Ok("Fact status saved".into())
                                    },
                                    false,
                                    w,
                                    cx,
                                )
                            },
                            w,
                            cx,
                        )
                    },
                    w,
                    cx,
                ),
                Err(err) => editor_error("Cannot review notes", &err, w, cx),
            },
            w,
            cx,
        )
    }
}
