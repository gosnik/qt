use super::*;
use anyhow::{Result, ensure};
use qt_novel::StoryEntry;
mod bible;
mod feedback;
pub(super) mod graph;
pub(super) mod reader;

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
                        if let Some(BookReport::Bible(_, page)) = &this.editor.novel.report {
                            this.open_bible(page.clone(), window, cx);
                        } else if matches!(this.editor.novel.report, Some(BookReport::Graph(_))) {
                            this.open_graph(window, cx);
                        }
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
                        book.assign_chapter(&id, &v[1])?;
                        let i = scene_index(book, &id)?;
                        let scene = &mut book.scenes[i];
                        ensure!(!v[0].trim().is_empty(), "Title cannot be empty");
                        scene.title = v[0].clone();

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
            ("link-file", "Add current Markdown file or edit its chapter"),
            ("new", "Add scene"),
            ("details", "Scene details"),
            ("cards", "Corkboard"),
            ("graph", "Story graph"),
            ("graph-tools", "Story graph actions"),
            ("preview", "Reader preview"),
            ("resume", "Resume reading route"),
            (
                "reader-package",
                "Export reader package (JSON and Markdown)",
            ),
            ("interactive-html", "Export offline interactive HTML"),
            ("author-bible", "Export private author bible"),
            ("write-feedback", "Export editorial feedback"),
            ("import-feedback", "Import editorial feedback"),
            ("review-feedback", "Review editorial feedback"),
            ("compare-editions", "Compare reader packages"),
            ("twine", "Import from Twine"),
            ("outline", "Outline"),
            ("search", "Search manuscript"),
            ("note", "Record a truth/fact, belief, or secret"),
            ("reveal", "Reveal a story record"),
            ("approval", "Review and approve story records"),
            ("beat", "Record an arc beat"),
            ("plot", "Open or resolve a thread"),
            ("plan", "Add a scene plan"),
            ("entity", "Add bible entry"),
            ("rename", "Rename bible entry"),
            ("relationship", "Add relationship"),
            ("bible", "Story bible"),
            ("links", "Review relationships"),
            ("bible-text", "Full story bible report"),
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
            ("prompts", "Install missing writing prompts in .pi/prompts"),
            ("refresh", "Refresh novel from disk"),
        ]
        .into_iter()
        .map(|(id, title)| PickerItem::new(id, title))
        .collect();
        self.pick(
            "Novel",
            items,
            |this, action, w, cx| {
                if this.editor.view == View::Split {
                    this.project_dock.show(Pane::Editor, w, cx);
                } else {
                    this.set_project_view(View::Editor, w, cx);
                }
                match action.as_str() {
                    "settings" => this.book_settings(w, cx),
                    "link-file" => this.organize_current(w, cx),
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
                    "prompts" => {
                        let engine = this.engine.clone();
                        this.book_job(
                            move |root| {
                                Book::install_prompts(root)?;
                                engine.reload_resources();
                                Ok("Writing prompts installed".into())
                            },
                            false,
                            w,
                            cx,
                        );
                    }
                    "refresh" => this.reload_book(false, w, cx),
                    "note" => this.story_note(w, cx),
                    "reveal" => this.reveal_note(w, cx),
                    "entity" => this.pick(
                        "Bible entry kind",
                        ["character", "location", "object", "organisation", "world"]
                            .into_iter()
                            .map(|kind| PickerItem::new(kind, kind))
                            .collect(),
                        |this, kind, w, cx| this.add_bible_entry(kind, w, cx),
                        w,
                        cx,
                    ),
                    "rename" => this.rename_bible_entry(w, cx),
                    "relationship" => this.add_relationship(w, cx),
                    "bible" => this.open_bible(BiblePage::Directory, w, cx),
                    "links" => this.open_bible(BiblePage::Review, w, cx),
                    "bible-text" => this.show_story("bible".into(), String::new(), None, w, cx),
                    "approval" => this.review_notes(w, cx),
                    "beat" => this.record_beat("arcs".into(), w, cx),
                    "plot" => this.record_beat("threads".into(), w, cx),
                    "plan" => this.record_beat("plans".into(), w, cx),
                    "graph" => this.open_graph(w, cx),
                    "graph-tools" => this.story_graph(w, cx),
                    "preview" => this.start_reader(w, cx),
                    "resume" => this.resume_reader(w, cx),
                    "reader-package" | "interactive-html" | "author-bible" => {
                        this.export_edition(&action, w, cx)
                    }
                    "write-feedback" => this.write_feedback(w, cx),
                    "import-feedback" => this.import_feedback(w, cx),
                    "review-feedback" => this.open_feedback(|_| Ok(None), w, cx),
                    "compare-editions" => this.form(
                        "Compare reader package folders",
                        vec![
                            ("Earlier edition", String::new()),
                            ("Later edition", String::new()),
                        ],
                        |this, values, w, cx| {
                            this.show_report(
                                move |root| {
                                    ensure!(
                                        values.iter().all(|v| !v.trim().is_empty()),
                                        "Enter both package folders."
                                    );
                                    qt_novel::compare_reader_packages(
                                        &root.join(values[0].trim()),
                                        &root.join(values[1].trim()),
                                    )
                                },
                                w,
                                cx,
                            )
                        },
                        w,
                        cx,
                    ),
                    "twine" => this.import_twine_dialog(w, cx),
                    "cards" => {
                        this.editor.novel.report = Some(BookReport::Cards);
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
                        this.editor.novel.report = Some(BookReport::Text(text));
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

    fn export_edition(&self, format: &str, w: &mut Window, cx: &mut Context<Self>) {
        let (title, output, default) = match format {
            "interactive-html" => (
                "Export all scenes as offline HTML",
                "New file",
                "story.html",
            ),
            "author-bible" => (
                "Export private bible and save missing IDs in notebook",
                "New folder",
                "author-bible",
            ),
            _ => (
                "Export all scenes to a new reader package",
                "New folder",
                "reader-package",
            ),
        };
        let format = format.to_owned();
        self.form(
            title,
            vec![("Stable story ID", String::new()), (output, default.into())],
            move |this, values, w, cx| {
                let format = format.clone();
                this.book_job(
                    move |root| {
                        let id = values[0].trim();
                        ensure!(!values[1].trim().is_empty(), "Enter a destination.");
                        let destination = root.join(values[1].trim());
                        match format.as_str() {
                            "interactive-html" => {
                                qt_novel::export_interactive_html(root, id, &destination)?
                            }
                            "author-bible" => {
                                qt_novel::export_author_bible(root, id, &destination)?;
                                qt_novel::load_author_bible(&destination)?;
                            }
                            _ => {
                                qt_novel::export_reader_package(root, id, &destination)?;
                                qt_novel::load_reader_package(&destination)?;
                            }
                        }
                        Ok(format!("Exported to {}", destination.display()))
                    },
                    false,
                    w,
                    cx,
                )
            },
            w,
            cx,
        )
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
            ("Kind (truth/fact, belief, or secret)", "fact".into()),
            ("Subject (name or @id)", scene.pov.clone()),
            ("Attribute", String::new()),
            ("Claim", String::new()),
            ("Known by (name or @id)", String::new()),
            ("Source quote", quote),
            ("State", "proposed".into()),
        ];
        self.form(
            "Record a truth/fact, belief, or secret from this scene",
            fields,
            move |this, v, w, cx| {
                let kind = match v[0].trim().to_lowercase().as_str() {
                    "truth" | "fact" => "fact".into(),
                    other => other.into(),
                };
                let entry = StoryEntry::Record {
                    kind,
                    subject: v[1].clone(),
                    attribute: v[2].clone(),
                    claim: v[3].clone(),
                    known_by: v[4].clone(),
                    quote: v[5].clone(),
                    state: v[6].clone(),
                };
                this.append_note(id.clone(), entry, w, cx);
            },
            w,
            cx,
        )
    }

    fn reveal_note(&self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(scene) = self.current_scene() else {
            window_scene_warning(w, cx);
            return;
        };
        if !self.require_saved(w, cx) {
            return;
        }
        let scene_id = scene.id.clone();
        self.editor_job(
            |root| {
                let before = EditorFiles::open(root)?.load("story/notes.json")?.contents;
                let data: serde_json::Value = serde_json::from_str(&before)?;
                let records = data["notes"]
                    .as_array()
                    .ok_or_else(|| anyhow::anyhow!("Expected a notes array"))?
                    .iter()
                    .filter(|record| {
                        record
                            .get("id")
                            .and_then(serde_json::Value::as_str)
                            .is_some()
                    })
                    .cloned()
                    .collect::<Vec<_>>();
                Ok(records)
            },
            move |this, result, w, cx| match result {
                Ok(records) => {
                    if records.is_empty() {
                        w.push_notification(
                            Notification::info(
                                "Record a claim first, or add IDs to existing notes.",
                            ),
                            cx,
                        );
                        return;
                    }
                    let items = records
                        .iter()
                        .enumerate()
                        .map(|(index, record)| {
                            let text = |key: &str| record[key].as_str().unwrap_or_default();
                            PickerItem::new(
                                index.to_string(),
                                format!(
                                    "{} · {} · {}",
                                    text("kind"),
                                    text("subject"),
                                    text("claim")
                                ),
                            )
                        })
                        .collect();
                    this.pick(
                        "Reveal story record",
                        items,
                        move |this, index, w, cx| {
                            let Ok(index) = index.parse::<usize>() else {
                                return;
                            };
                            let Some(record) = records.get(index).cloned() else {
                                return;
                            };
                            let Some(id) = record.get("id").and_then(serde_json::Value::as_str)
                            else {
                                return;
                            };
                            let id = id.to_owned();
                            let scene_id = scene_id.clone();
                            this.form(
                                "Reveal in current scene",
                                vec![("Recipients", "reader".into())],
                                move |this, values, w, cx| {
                                    let recipients = values[0]
                                        .split(',')
                                        .map(str::trim)
                                        .filter(|recipient| !recipient.is_empty())
                                        .collect::<Vec<_>>();
                                    let reader = recipients
                                        .iter()
                                        .any(|recipient| recipient.eq_ignore_ascii_case("reader"));
                                    let known_by = recipients
                                        .into_iter()
                                        .filter(|recipient| {
                                            !recipient.eq_ignore_ascii_case("reader")
                                        })
                                        .collect::<Vec<_>>()
                                        .join(",");
                                    this.append_note(
                                        scene_id.clone(),
                                        StoryEntry::Reveal {
                                            id: id.clone(),
                                            expected: record.clone(),
                                            known_by,
                                            reader,
                                        },
                                        w,
                                        cx,
                                    );
                                },
                                w,
                                cx,
                            );
                        },
                        w,
                        cx,
                    );
                }
                Err(err) => editor_error("Cannot reveal story record", &err, w, cx),
            },
            w,
            cx,
        );
    }

    fn add_bible_entry(&self, kind: String, w: &mut Window, cx: &mut Context<Self>) {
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
        self.form(
            "Add bible entry",
            vec![
                ("ID (e.g. ada)", String::new()),
                ("Name", String::new()),
                ("Description", String::new()),
                ("Source quote", quote),
            ],
            move |this, v, w, cx| {
                this.append_note(
                    id.clone(),
                    StoryEntry::Entity {
                        id: v[0].clone(),
                        kind: kind.clone(),
                        name: v[1].clone(),
                        description: v[2].clone(),
                        quote: v[3].clone(),
                    },
                    w,
                    cx,
                );
            },
            w,
            cx,
        )
    }

    fn rename_bible_entry(&self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(scene) = self.current_scene() else {
            window_scene_warning(w, cx);
            return;
        };
        let scene_id = scene.id.clone();
        self.form(
            "Rename bible entry",
            vec![
                ("ID (e.g. ada)", String::new()),
                ("New name", String::new()),
            ],
            move |this, v, w, cx| {
                this.append_note(
                    scene_id.clone(),
                    StoryEntry::Rename {
                        id: v[0].clone(),
                        name: v[1].clone(),
                    },
                    w,
                    cx,
                );
            },
            w,
            cx,
        )
    }

    fn add_relationship(&self, w: &mut Window, cx: &mut Context<Self>) {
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
        self.form(
            "Add relationship",
            vec![
                ("From ID", String::new()),
                ("Relationship", String::new()),
                ("To ID", String::new()),
                ("Source quote", quote),
            ],
            move |this, v, w, cx| {
                this.append_note(
                    id.clone(),
                    StoryEntry::Relationship {
                        from: v[0].clone(),
                        label: v[1].clone(),
                        to: v[2].clone(),
                        quote: v[3].clone(),
                    },
                    w,
                    cx,
                );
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
                let data = qt_novel::resolved_notes(&before)?;
                let records = data["notes"]
                    .as_array()
                    .ok_or_else(|| anyhow::anyhow!("Expected a notes array"))?
                    .clone();
                let items = records
                    .iter()
                    .enumerate()
                    .map(|(i, r)| {
                        let field = |key: &str| r[key].as_str().unwrap_or_default();
                        let kind = field("kind");
                        let kind = if kind.is_empty() { "fact" } else { kind };
                        PickerItem::new(
                            i.to_string(),
                            format!(
                                "{} · {} · {} · {}",
                                kind,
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
                    .collect::<Vec<_>>();
                Ok((before, records, items))
            },
            |this, result, w, cx| match result {
                Ok((before, records, items)) => {
                    this.pick(
                        "Review story records",
                        items,
                        move |this, index, w, cx| {
                            let before = before.clone();
                            let kind = records
                                .get(index.parse::<usize>().unwrap_or_default())
                                .and_then(|record| record["kind"].as_str())
                                .filter(|kind| !kind.is_empty())
                                .map(str::to_owned)
                                .unwrap_or_else(|| "fact".into());
                            let choices = [
                                ("approved", format!("Approve {kind}")),
                                ("proposed", format!("Mark {kind} as proposed")),
                                ("rejected", format!("Reject {kind}")),
                            ]
                            .into_iter()
                            .map(|(id, label)| PickerItem::new(id, label))
                            .collect();
                            this.pick(
                                "Set record status",
                                choices,
                                move |this, status, w, cx| {
                                    let before = before.clone();
                                    let index = index.clone();
                                    let kind = kind.clone();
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
                                            Ok(format!("{kind} status saved"))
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
                    );
                }
                Err(err) => editor_error("Cannot review notes", &err, w, cx),
            },
            w,
            cx,
        )
    }
}
