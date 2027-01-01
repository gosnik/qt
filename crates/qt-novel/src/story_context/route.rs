//! Project reader paths under the same snapshot lock as the working draft.
//! The checkpoint name, graph, source paths and rule state stay host-side.
use super::*;
use crate::ReadingRoute;
use std::collections::BTreeMap;

/// A live arrival belongs to one reader instance. Navigation replaces the
/// owner's token. Cloning a request must never extend that token's lifetime.
#[derive(Clone)]
pub struct ActiveRoute(Arc<Arrival>);
struct Arrival {
    root: PathBuf,
    reader: Arc<Reader>,
    route: ReadingRoute,
    lifetime: std::sync::Weak<()>,
}
impl std::fmt::Debug for ActiveRoute {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ActiveRoute")
            .field("scene", &self.current())
            .finish_non_exhaustive()
    }
}
impl PartialEq for ActiveRoute {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
impl Eq for ActiveRoute {}
impl ActiveRoute {
    pub fn new(root: &Path, reader: Arc<Reader>, route: ReadingRoute, lifetime: &Arc<()>) -> Self {
        Self(Arc::new(Arrival {
            root: root.into(),
            reader,
            route,
            lifetime: Arc::downgrade(lifetime),
        }))
    }
    pub fn current(&self) -> &str {
        self.0.route.current()
    }
    pub fn is_live(&self) -> bool {
        self.0.lifetime.strong_count() > 0
    }
    fn resolve(&self, root: &Path, reader: &Reader) -> Result<ReadingRoute> {
        ensure!(
            self.is_live() && self.0.root == root,
            "Reader moved. Choose the current visit again."
        );
        ensure!(
            self.0.reader.manuscript() == reader.manuscript()
                && self.0.reader.structure == reader.structure,
            "Reader source changed. Restart Reader preview."
        );
        Ok(self.0.route.clone())
    }
}

impl Options {
    pub fn has_route(&self) -> bool {
        self.route.is_some() || self.active.is_some() || self.shared_with.is_some()
    }
}

pub(super) struct Branch {
    pub corpus: Option<Corpus>,
    pub scope: String,
    pub dependencies: BTreeSet<PathBuf>,
    pub pin: String,
    pub optional: Vec<Section>,
    pub planning: Vec<Section>,
    pub incoming: BTreeMap<usize, Section>,
    pub divergent: [Vec<String>; 2],
}

impl Request {
    pub(super) fn route_context(&self, root: &Path, disk: &str) -> Result<Branch> {
        let options = &self.options;
        let planning = options.task == Task::Plan;
        if planning {
            ensure!(
                options.audience == Audience::Author
                    && options.shared_with.is_none()
                    && !options.facts
                    && options.query.is_empty(),
                "Private planning requires one author path without search or disclosed facts."
            );
        }
        ensure!(
            !options.style && !options.summaries && !options.examples,
            "Routes support only scoped passages and disclosed facts."
        );
        let reader = Reader::read_snapshot(root)?;
        let route = match (&options.route, &options.active) {
            (Some(name), None) => ReadingRoute::load_checkpoint(root, name)?,
            (None, Some(current)) => current.resolve(root, &reader)?,
            _ => anyhow::bail!("Choose one primary arrival."),
        };
        ensure!(route.is_branching(), "Choose a branching route.");
        let other = options
            .shared_with
            .as_deref()
            .map(|name| ReadingRoute::load_checkpoint(root, name))
            .transpose()?;
        let (book, originals) = reader.manuscript();
        let scenes: BTreeMap<_, _> = book.scenes.iter().map(|s| (s.id.as_str(), s)).collect();
        ensure!(
            scenes
                .get(route.current())
                .is_some_and(|s| s.path() == self.path),
            "Choose a saved route ending at the working scene."
        );
        let history = route.history(&reader)?;
        let texts = route.rendered(&reader)?;
        ensure!(
            texts.last().copied() == Some(disk),
            "This visit uses alternate prose. Review it in Reader preview or choose a route showing the editor passage."
        );
        let anchors = route.thread_anchors(&reader)?;
        let anchor = anchors.last().context("Missing route arrival")?;
        let mut pin = format!("{}{}", anchor.path, anchor.source);
        pin.push_str(&digest(&serde_json::to_string(book)?));
        let mut dependencies = BTreeSet::from([
            PathBuf::from(".qt/reading-routes.json"),
            PathBuf::from("story/structure.json"),
        ]);
        let mut optional = Vec::new();
        let mut incoming = BTreeMap::new();
        let count = route.len_steps();
        if planning {
            let whole = self.span.is_none() && self.prose == disk;
            let limit = count + usize::from(whole);
            for id in route.visited().take(count) {
                let path = scenes.get(id).context("Missing earlier scene")?.path();
                if path != self.path {
                    dependencies.insert(path);
                }
            }
            dependencies.insert(crate::reader::threads::FILE.into());
            let (threads, revision) =
                crate::reader::threads::planning_threads(root, &anchors[..limit])?;
            if let Some(revision) = revision {
                pin.push_str(&revision);
            }
            let mut planning: Vec<_> = threads.into_iter().map(thread_section).collect();
            // Newest arrivals first. Never include flags, unchosen effects or
            // the underlying guard expressions in the relationship picker.
            planning.extend(
                history
                    .iter()
                    .take(limit)
                    .enumerate()
                    .rev()
                    .flat_map(|(i, visit)| {
                        visit
                            .effects
                            .iter()
                            .enumerate()
                            .filter(|(_, effect)| {
                                matches!(effect, crate::RouteEffect::Relationship { .. })
                            })
                            .map(move |(index, effect)| Section {
                                kind: format!("Relationship · visit {}", i + 1),
                                text: effect.to_string(),
                                sources: vec![],
                                decisions: vec![],
                                evidence: Some(Evidence::Relationship {
                                    visit: i + 1,
                                    index,
                                }),
                            })
                    })
                    .take(128),
            );
            return Ok(Branch {
                corpus: None,
                scope: format!(
                    "Private author plan · {} visit {}",
                    if whole { "through" } else { "before" },
                    count + 1
                ),
                dependencies,
                pin,
                optional,
                incoming,
                planning,
                divergent: Default::default(),
            });
        }
        let viewpoint = match &options.audience {
            Audience::Reader => Viewpoint::Reader,
            Audience::Character(name) => {
                ensure!(
                    options.query.trim().is_empty(),
                    "Passage search requires reader scope."
                );
                Viewpoint::Character(name.clone())
            }
            _ => anyhow::bail!("Choose Reader or Character for this path."),
        };
        let character = matches!(viewpoint, Viewpoint::Character(_));
        let mut scope = format!("Reader route · visit {}", count + 1);
        if let Some(choice) = count.checked_sub(1).and_then(|i| history[i].chosen) {
            scope.push_str(&format!(" · via {}", choice.label));
        }
        // Each rendering borrows either the immutable base or the approved
        // variant from this same reader. Compare the complete rendering before
        // search or excerpting, including when two passages share an ending.
        let mut common = BTreeSet::new();
        if let Some(second) = &other {
            ensure!(
                second.is_branching() && second.current() == route.current(),
                "Select two paths ending at the same scene."
            );
            let second_anchor = second
                .thread_anchors(&reader)?
                .pop()
                .context("Missing second arrival")?;
            ensure!(
                anchor.path != second_anchor.path,
                "Choose two different paths."
            );
            pin.push_str(&second_anchor.path);
            pin.push_str(&second_anchor.source);
            let rendered = second.rendered(&reader)?;
            ensure!(
                rendered.last().copied() == Some(disk),
                "The paths use different versions of this passage."
            );
            for (id, text) in second.visited().zip(rendered).take(second.len_steps()) {
                let path = scenes.get(id).context("Missing earlier scene")?.path();
                if path != self.path {
                    dependencies.insert(path);
                }
                common.insert((id, text.as_ptr()));
            }
            scope = "Shared reader evidence · two arrivals".into();
        }
        if let Viewpoint::Character(name) = &viewpoint {
            scope = format!("Character · {name}");
            if other.is_some() {
                scope.push_str(" · shared knowledge");
            }
        }
        let query = options.query.trim().to_lowercase();
        let mut lines = related::Lines::default();
        let mut indexed = BTreeSet::new();
        let mut scanned = 16 * 1024 * 1024usize;
        let mut original_sources = BTreeMap::new();
        let mut visits: Vec<_> = (0..count).rev().collect();
        if other.is_some() {
            // A common projection must not imply either route's chronology.
            // Use stable source order before applying the excerpt cap.
            visits.sort_by_key(|&i| {
                (
                    history[i].scene,
                    originals
                        .get(history[i].scene)
                        .is_none_or(|s| s.as_ptr() != texts[i].as_ptr()),
                )
            });
        }
        for i in visits {
            let id = history[i].scene;
            let scene = scenes.get(id).context("Missing visited scene")?;
            let path = scene.path();
            let passage = texts[i];
            if path != self.path {
                dependencies.insert(path.clone());
            }
            if other.is_some() && !common.remove(&(id, passage.as_ptr())) {
                continue;
            }
            let original = originals.get(id).is_some_and(|s| s == passage);
            // A return to the active scene must not silently reintroduce
            // unselected or superseded text from the same Markdown file.
            if original && path == self.path && (self.span.is_some() || self.prose != disk) {
                continue;
            }
            if original {
                original_sources.entry(id).or_insert_with(|| Source {
                    path: path.clone(),
                    revision: digest(passage),
                    span: None,
                });
            }
            let index = options.semantic && !lines.full && indexed.insert((id, passage.as_ptr()));
            if character || (!index && optional.len() >= 8) || passage.is_empty() {
                continue;
            }
            scanned = scanned
                .checked_sub(passage.len())
                .context("Route search exceeds 16 MiB. Choose a shorter checkpoint.")?;
            if index {
                let kind = if other.is_some() {
                    "Shared related passage".to_owned()
                } else {
                    format!("Related passage · visit {}", i + 1)
                };
                let source = if original {
                    original_sources.get(id)
                } else {
                    None
                };
                lines.add(passage, source, &kind);
            }
            if optional.len() >= 8 {
                continue;
            }
            let end = passage.chars().count();
            let start = if query.is_empty() {
                end.saturating_sub(700)
            } else {
                // Locate the match in original character coordinates even when
                // lowercasing expands a Unicode scalar.
                let Some(byte) = passage.to_lowercase().find(&query) else {
                    continue;
                };
                let mut lower_bytes = 0;
                let offset = passage
                    .chars()
                    .take_while(|c| {
                        if lower_bytes >= byte {
                            return false;
                        }
                        lower_bytes += c.to_lowercase().map(char::len_utf8).sum::<usize>();
                        true
                    })
                    .count();
                offset.saturating_sub(80)
            };
            let excerpt: String = passage.chars().skip(start).take(700).collect();
            if excerpt.trim().is_empty() {
                continue;
            }
            // Only a single reader path establishes a chronological edge.
            // Keep its evidence out of the prompt until explicitly expanded.
            if other.is_none() && i > 0 {
                let previous = &history[i - 1];
                let prior = scenes
                    .get(previous.scene)
                    .context("Missing preceding visit")?
                    .path();
                let rendered = texts[i - 1];
                if prior != self.path && !rendered.trim().is_empty() {
                    let via = previous.chosen.context("Missing incoming choice")?;
                    let end = rendered.chars().count();
                    let start = end.saturating_sub(700);
                    let text: String = rendered.chars().skip(start).collect();
                    let sources = if originals.get(previous.scene).is_some_and(|s| s == rendered) {
                        vec![Source {
                            path: prior,
                            span: Some([start, end]),
                            revision: digest(rendered),
                        }]
                    } else {
                        // A variant has no matching original-file span.
                        Vec::new()
                    };
                    if !text.trim().is_empty() {
                        incoming.insert(
                            i + 1,
                            Section {
                                kind: format!("Visit {i} → {} · chose {}", i + 1, via.label),
                                text,
                                sources,
                                evidence: Some(Evidence::Transition { from: i, to: i + 1 }),
                                decisions: vec![],
                            },
                        );
                    }
                }
            }
            let choice = history[i].chosen.context("Missing traversed choice")?;
            let sources = if original {
                vec![Source {
                    span: Some([start, start + excerpt.chars().count()]),
                    ..original_sources[id].clone()
                }]
            } else {
                Vec::new()
            };
            optional.push(Section {
                kind: if other.is_some() {
                    "Shared earlier passage".into()
                } else {
                    format!("Visit {} · chose {}", i + 1, choice.label)
                },
                text: excerpt,
                evidence: Some(Evidence::Visit {
                    number: if other.is_some() {
                        optional.len() + 1
                    } else {
                        i + 1
                    },
                    complete: start == 0 && end <= 700,
                }),
                sources,
                decisions: Vec::new(),
            });
        }
        // A selection or a new draft must never disclose a fact revealed by
        // the rest of this arrival. Evaluate only the completed prefix.
        let mut divergent: [Vec<String>; 2] = Default::default();
        if options.facts {
            dependencies.insert("story/notes.json".into());
            let (facts, mut right) =
                crate::story::prefix_facts(root, &reader, &route, other.as_ref(), &viewpoint)?;
            for (key, (text, ids)) in facts {
                // Require the same notebook record, historical status, claim
                // and sources. Equal wording alone is insufficient.
                if let Some(other_facts) = &mut right {
                    if !other_facts
                        .get(&key)
                        .is_some_and(|(claim, sources)| *claim == text && *sources == ids)
                    {
                        divergent[0].push(text);
                        continue;
                    }
                    other_facts.remove(&key);
                }
                let sources = ids
                    .iter()
                    .filter_map(|id| original_sources.get(id.as_str()).cloned())
                    .collect();
                optional.push(Section {
                    kind: if character {
                        "Earlier character knowledge"
                    } else {
                        "Earlier reader knowledge"
                    }
                    .into(),
                    text,
                    sources,
                    evidence: Some(Evidence::Knowledge),
                    decisions: vec![],
                });
            }
            if let Some(right) = right {
                divergent[1] = right.into_values().map(|(claim, _)| claim).collect();
            }
        }
        let corpus = if options.semantic {
            Some(lines.finish(root, options.query.trim(), Some(digest(&pin)))?)
        } else {
            None
        };
        Ok(Branch {
            corpus,
            planning: Vec::new(),
            incoming,
            divergent,
            pin,
            scope,
            dependencies,
            optional,
        })
    }
}

fn thread_section(thread: crate::StoryThread) -> Section {
    let plan = thread.plan;
    let mut lines = vec![
        plan.title,
        format!(
            "{:?} · setup at visit {} · last at visit {}",
            thread.state, thread.opened, thread.last
        ),
    ];
    let mut add = |label: &str, value: &str| {
        if !value.trim().is_empty() {
            lines.push(format!("{label} · {value}"));
        }
    };
    add(
        "Last beat",
        thread.latest_note.as_deref().unwrap_or_default(),
    );
    add("Audience", &plan.audience);
    add("Planned payoff", &plan.payoff);
    add("Dependencies", &plan.dependencies);
    if let Some(notes) = &plan.consequences {
        add("Immediate", &notes.immediate);
        add("Delayed", &notes.delayed);
        add("Emotional", &notes.emotional);
        add("Thematic", &notes.thematic);
    }
    Section {
        kind: format!("Private thread · setup at visit {}", thread.opened),
        text: lines.join("\n"),
        sources: vec![],
        decisions: vec![],
        evidence: Some(Evidence::Thread { id: thread.id }),
    }
}
