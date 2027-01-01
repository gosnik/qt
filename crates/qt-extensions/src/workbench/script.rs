//! A package script can describe a view. The host keeps ownership of the
//! project, projection, renderer and layout. No legacy extension API is linked.
use super::script_worker::{self, Job};
use anyhow::{Result, anyhow, ensure};
use rhai::{AST, Dynamic, Engine, ImmutableString, Map, Module, Scope};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::sync::atomic::AtomicBool;
use std::{
    collections::{BTreeSet, VecDeque},
    sync::{Arc, LazyLock, Mutex},
};

pub const SDK: &str = "1.0.0";
pub const SUPPORTED: &[&str] = &[
    "graph.calls.read",
    "graph.story.read",
    "layout.compose",
    "manuscript.ui",
    "document.navigation",
    "publisher.ui",
    "sound.ui",
    "instagram.ui",
    "activity.ui",
    "mesh.ui",
    "simulation.ui",
    "telemetry.read",
    "reference.ui",
    "workers.ui",
    "compute.kinematics",
    super::storage::GRANT,
];
const MAX_SOURCE: usize = 128 * 1024;
const MAX_CACHE: usize = 32;
pub(super) const MAX_MODULES: usize = 4;
type Cache = VecDeque<([u8; 32], AST)>;
static CACHE: LazyLock<Mutex<Cache>> = LazyLock::new(Default::default);

/// Module text has already been read through a package's authenticated inventory.
/// Dependencies precede their importers. Scripts never receive a filesystem handle.
pub(super) type Modules = Vec<(String, String)>;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Calls,
    Story,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GraphView {
    pub id: String,
    pub title: String,
    pub source: Source,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layout {
    pub id: String,
    pub title: String,
    pub graph: String,
    pub panels: Vec<String>,
}

/// A host-provided dock surface. Scripts only declare placement; document
/// access, editing, and recovery remain host-owned.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum SurfaceKind {
    Manuscript,
    StoryMemory,
    Outline,
    DraftPreview,
    Timeline,
    Canvas,
    Mesh,
    Execution,
    Workflow,
    Publisher,
    Sound,
    Instagram,
    Simulation,
    Telemetry,
    Reference,
    Workers,
}

impl SurfaceKind {
    pub fn grant(self) -> &'static str {
        match self {
            Self::Telemetry => "telemetry.read",
            Self::Publisher => "publisher.ui",
            Self::Sound => "sound.ui",
            Self::Instagram => "instagram.ui",
            Self::Execution => "activity.ui",
            Self::Workflow => super::storage::GRANT,
            Self::Mesh => "mesh.ui",
            Self::Simulation => "simulation.ui",
            Self::Reference => "reference.ui",
            Self::Workers => "workers.ui",
            Self::Manuscript
            | Self::Outline
            | Self::DraftPreview
            | Self::StoryMemory
            | Self::Timeline
            | Self::Canvas => "manuscript.ui",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Surface {
    pub id: String,
    pub title: String,
    pub kind: SurfaceKind,
}

/// An explicit user gesture routed to a host-owned manuscript operation.
/// This declaration grants no Rhai command or direct data access.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum ActionKind {
    LinkScene,
    NewScene,
    Chapters,
    Versions,
    StoryBible,
    WriterStyle,
    StoryContext,
    Outline,
    DraftPreview,
    Editions,
    Branches,
    Preview,
    Publishing,
    Research,
    Publish,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct UiAction {
    pub id: String,
    pub title: String,
    pub kind: ActionKind,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ActivityDescriptor {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub tone: ActivityTone,
    #[serde(default)]
    pub kind: ActivityKind,
    #[serde(default)]
    pub navigator_view: Option<String>,
    #[serde(default)]
    pub inspector_view: Option<String>,
    #[serde(default)]
    pub overview_view: Option<String>,
    #[serde(default)]
    pub overview: String,
    #[serde(default)]
    pub navigator: Vec<String>,
    pub surface: String,
    #[serde(default)]
    pub context: Vec<String>,
    #[serde(default)]
    pub create: Vec<String>,
    #[serde(default)]
    pub layouts: Vec<String>,
    #[serde(default)]
    pub review: String,
    #[serde(default)]
    pub extensions: Vec<String>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum ActivityKind {
    Software,
    Novel,
    #[default]
    Custom,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum ActivityTone {
    Prose,
    #[default]
    Compact,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Registration {
    #[serde(default)]
    pub views: Vec<GraphView>,
    #[serde(default)]
    pub layouts: Vec<Layout>,
    #[serde(default)]
    pub surfaces: Vec<Surface>,
    #[serde(default)]
    pub actions: Vec<UiAction>,
    #[serde(default)]
    pub activities: Vec<ActivityDescriptor>,
}

fn base_engine() -> Engine {
    let mut engine = Engine::new();
    engine
        .set_max_operations(50_000)
        .set_max_call_levels(24)
        .set_max_expr_depths(48, 32)
        .set_max_variables(128)
        .set_max_functions(64)
        .set_max_modules(MAX_MODULES)
        .set_max_array_size(512)
        .set_max_map_size(128)
        .set_max_string_size(8192)
        .disable_symbol("eval")
        .on_print(|_| {})
        .on_debug(|_, _, _| {});
    let mut module = Module::new();
    module.set_native_fn(
        "graph",
        |id: ImmutableString, title: ImmutableString, source: ImmutableString| {
            let mut row = Map::new();
            row.insert("id".into(), id.into());
            row.insert("title".into(), title.into());
            row.insert("source".into(), source.into());
            Ok(row)
        },
    );
    module.set_native_fn(
        "surface",
        |id: ImmutableString, title: ImmutableString, kind: ImmutableString| {
            let mut row = Map::new();
            row.insert("id".into(), id.into());
            row.insert("title".into(), title.into());
            row.insert("kind".into(), kind.into());
            Ok(row)
        },
    );
    module.set_native_fn(
        "action",
        |id: ImmutableString, title: ImmutableString, kind: ImmutableString| {
            let mut row = Map::new();
            row.insert("id".into(), id.into());
            row.insert("title".into(), title.into());
            row.insert("kind".into(), kind.into());
            Ok(row)
        },
    );
    module.set_native_fn("request", |capability: ImmutableString, arguments: Map| {
        let mut request = Map::new();
        request.insert("capability".into(), capability.into());
        request.insert("arguments".into(), Dynamic::from_map(arguments));
        Ok(request)
    });
    module.set_var("version", SDK.to_owned());
    engine.register_static_module("sdk", module.into());
    engine
}

fn engine(modules: &Modules) -> Result<Engine> {
    ensure!(modules.len() <= MAX_MODULES, "too many script modules");
    let mut resolver = rhai::module_resolvers::StaticModuleResolver::new();
    let mut engine = base_engine();
    for (path, source) in modules {
        ensure!(source.len() <= MAX_SOURCE, "module {path} exceeds 128 KiB");
        engine.set_module_resolver(resolver.clone());
        let ast = engine.compile(source).map_err(|e| anyhow!("{e}"))?;
        let module =
            Module::eval_ast_as_new(Scope::new(), &ast, &engine).map_err(|e| anyhow!("{e}"))?;
        resolver.insert(path, module);
    }
    engine.set_module_resolver(resolver);
    Ok(engine)
}

/// Ask Rhai to walk its own import statements. During discovery the compiler
/// receives empty placeholders only. No package code is evaluated or read here.
#[derive(Default, Clone)]
struct ImportNames(Arc<Mutex<Vec<String>>>);

impl rhai::ModuleResolver for ImportNames {
    fn resolve(
        &self,
        _: &Engine,
        _: Option<&str>,
        path: &str,
        _: rhai::Position,
    ) -> Result<rhai::Shared<Module>, Box<rhai::EvalAltResult>> {
        let mut paths = self
            .0
            .lock()
            .map_err(|_| "script import collection failed")?;
        if paths.len() >= MAX_MODULES {
            return Err("too many script modules".into());
        }
        paths.push(path.to_owned());
        Ok(Module::new().into())
    }
}

pub(super) fn imports(source: &str) -> Result<Vec<String>> {
    if script_worker::enabled() {
        return script_worker::invoke(
            source,
            &Modules::new(),
            "",
            &BTreeSet::new(),
            Job::Imports,
            &AtomicBool::default(),
        );
    }
    let collector = ImportNames::default();
    let mut engine = base_engine();
    engine.set_optimization_level(rhai::OptimizationLevel::None);
    engine.set_module_resolver(collector.clone());
    let _ = engine
        .compile_into_self_contained(&Scope::new(), source)
        .map_err(|e| anyhow!("{e}"))?;
    let mut names = collector
        .0
        .lock()
        .map_err(|_| anyhow!("script import collection failed"))?;
    Ok(std::mem::take(&mut *names))
}

thread_local! {
    static CACHE_HIT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(super) fn take_hit() -> bool {
    CACHE_HIT.replace(false)
}

pub(super) fn cache_key(
    source: &str,
    modules: &Modules,
    lock: &str,
    grants: &BTreeSet<String>,
) -> Result<[u8; 32]> {
    Ok(Sha256::digest(serde_json::to_vec(&(SDK, lock, source, modules, grants))?).into())
}

fn compile(
    engine: &Engine,
    source: &str,
    modules: &Modules,
    lock: &str,
    grants: &BTreeSet<String>,
) -> Result<AST> {
    ensure!(source.len() <= MAX_SOURCE, "entry script exceeds 128 KiB");
    let key = cache_key(source, modules, lock, grants)?;
    CACHE_HIT.set(false);
    let cache = || {
        CACHE
            .lock()
            .map_err(|_| anyhow!("script cache unavailable"))
    };
    if let Some((_, ast)) = cache()?.iter().find(|(k, _)| *k == key) {
        CACHE_HIT.set(true);
        return Ok(ast.clone());
    }
    // Keep evaluated modules in the per-call resolver. A self-contained AST
    // would retain their runtime values across requests.
    let ast = engine.compile(source).map_err(|e| anyhow!("{e}"))?;
    let mut cache = cache()?;
    if cache.len() >= MAX_CACHE {
        cache.pop_front();
    }
    cache.push_back((key, ast.clone()));
    Ok(ast)
}

pub(super) fn activate(
    source: &str,
    modules: &Modules,
    lock: &str,
    grants: &BTreeSet<String>,
    views: &[String],
    commands: &[String],
    layouts: &[String],
) -> Result<Registration> {
    let data: Registration = if script_worker::enabled() {
        script_worker::invoke(
            source,
            modules,
            lock,
            grants,
            Job::Activate,
            &AtomicBool::default(),
        )?
    } else {
        register(source, modules, lock, grants)?
    };
    // The parent checks declarations and permissions even for a worker reply.
    ensure!(
        data.views.len() <= 16
            && data.layouts.len() <= 8
            && data.surfaces.len() <= 8
            && data.actions.len() <= 16,
        "too many contributions"
    );
    ensure!(data.activities.len() <= 16, "too many activities");
    let mut names = BTreeSet::new();
    let valid_title =
        |s: &str| !s.trim().is_empty() && s.len() <= 80 && !s.chars().any(char::is_control);
    for view in &data.views {
        ensure!(
            views.contains(&view.id) && names.insert(&view.id) && valid_title(&view.title),
            "undeclared or invalid view {}",
            view.id
        );
        let grant = match view.source {
            Source::Calls => "graph.calls.read",
            Source::Story => "graph.story.read",
        };
        ensure!(grants.contains(grant), "missing project grant {grant}");
    }
    for surface in &data.surfaces {
        let grant = surface.kind.grant();
        ensure!(grants.contains(grant), "missing project grant {grant}");
        ensure!(
            views.contains(&surface.id) && names.insert(&surface.id) && valid_title(&surface.title),
            "undeclared or invalid surface {}",
            surface.id
        );
    }
    let mut surface_kinds = BTreeSet::new();
    ensure!(
        data.surfaces
            .iter()
            .all(|surface| surface_kinds.insert(surface.kind)),
        "duplicate surface kind"
    );
    for action in &data.actions {
        ensure!(
            grants.contains("manuscript.ui"),
            "missing project grant manuscript.ui"
        );
        ensure!(
            commands.contains(&action.id) && names.insert(&action.id) && valid_title(&action.title),
            "undeclared or invalid action {}",
            action.id
        );
    }
    let surfaces = data
        .surfaces
        .iter()
        .map(|surface| surface.id.as_str())
        .collect::<BTreeSet<_>>();
    let actions = data
        .actions
        .iter()
        .filter(|action| action.kind == ActionKind::NewScene)
        .map(|action| action.id.as_str())
        .collect::<BTreeSet<_>>();
    let graphs = data
        .views
        .iter()
        .map(|view| view.id.as_str())
        .collect::<BTreeSet<_>>();
    let valid_identifier = |s: &str| {
        !s.is_empty()
            && s.len() <= 128
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || ".-_".contains(c))
    };
    for activity in &data.activities {
        ensure!(
            valid_identifier(&activity.id)
                && names.insert(&activity.id)
                && valid_title(&activity.title)
                && valid_title(&activity.overview)
                && activity.id.ends_with(".activity"),
            "invalid activity {}",
            activity.id
        );
        ensure!(
            !activity.surface.is_empty()
                && (activity.surface == "Editor"
                    || surfaces.contains(activity.surface.as_str())
                    || graphs.contains(activity.surface.as_str())),
            "invalid activity surface {}",
            activity.id
        );
        ensure!(
            !matches!(activity.kind, ActivityKind::Software | ActivityKind::Novel)
                || activity.surface == "Editor",
            "activity {} requires the Editor surface",
            activity.id
        );
        ensure!(
            [
                &activity.navigator_view,
                &activity.inspector_view,
                &activity.overview_view
            ]
            .into_iter()
            .flatten()
            .all(|id| surfaces.contains(id.as_str()) || graphs.contains(id.as_str())),
            "activity {} references an unavailable view",
            activity.id
        );
        ensure!(
            activity.navigator.len() <= 16
                && activity.context.len() <= 16
                && activity.create.len() <= 16
                && activity.layouts.len() <= 16
                && activity.extensions.len() <= 16,
            "activity {} has too many entries",
            activity.id
        );
        ensure!(
            activity
                .navigator
                .iter()
                .chain(&activity.context)
                .all(|text| valid_title(text)),
            "invalid activity text {}",
            activity.id
        );
        ensure!(
            valid_title(&activity.review),
            "invalid activity review {}",
            activity.id
        );
        ensure!(
            activity
                .create
                .iter()
                .all(|id| id == "new_draft" || actions.contains(id.as_str())),
            "activity {} references an unavailable creation action",
            activity.id
        );
        ensure!(
            activity.layouts.iter().all(|id| valid_identifier(id)),
            "invalid activity layout {}",
            activity.id
        );
        ensure!(
            activity.extensions.iter().all(|ext| !ext.is_empty()
                && ext
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')),
            "invalid activity extension {}",
            activity.id
        );
    }
    let mut action_kinds = BTreeSet::new();
    ensure!(
        data.actions
            .iter()
            .all(|action| action_kinds.insert(action.kind)),
        "duplicate manuscript action kind"
    );
    ensure!(
        !surface_kinds.contains(&SurfaceKind::StoryMemory)
            || action_kinds.contains(&ActionKind::StoryContext),
        "Story Memory requires the same package's story_context action"
    );
    ensure!(
        surface_kinds.contains(&SurfaceKind::Outline)
            == action_kinds.contains(&ActionKind::Outline),
        "Outline requires the same package's outline action and surface"
    );
    ensure!(
        surface_kinds.contains(&SurfaceKind::DraftPreview)
            == action_kinds.contains(&ActionKind::DraftPreview),
        "Draft preview requires the same package's action and surface"
    );
    if !data.actions.is_empty() {
        ensure!(
            data.surfaces
                .iter()
                .any(|surface| surface.kind == SurfaceKind::Manuscript),
            "manuscript actions require a Manuscript surface"
        );
    }
    for layout in &data.layouts {
        ensure!(
            grants.contains("layout.compose"),
            "missing project grant layout.compose"
        );
        ensure!(
            layouts.contains(&layout.id) && names.insert(&layout.id) && valid_title(&layout.title),
            "undeclared or invalid layout {}",
            layout.id
        );
        ensure!(
            data.views.iter().any(|v| v.id == layout.graph),
            "layout references an unavailable graph"
        );
        let mut panels = BTreeSet::new();
        ensure!(
            layout.panels.iter().all(|panel| {
                let host = matches!(
                    panel.as_str(),
                    "Explorer" | "Editor" | "Assistant" | "Threads"
                );
                // A graph-only 1.0 layout can still load. Its former writing
                // slots stay inert until the author declares qualified views.
                let legacy = !grants.contains("manuscript.ui")
                    && matches!(panel.as_str(), "Manuscript" | "Timeline" | "Canvas");
                let surface =
                    panel.contains('.') && data.surfaces.iter().any(|surface| surface.id == *panel);
                (host || legacy || surface) && panels.insert(panel)
            }),
            "unsupported or duplicate panel"
        );
    }
    ensure!(
        data.views.len() + data.surfaces.len() == views.len()
            && data
                .activities
                .iter()
                .all(|activity| activity.id.ends_with(".activity"))
            && data.layouts.len() == layouts.len()
            && (if grants.contains("manuscript.ui") {
                data.actions.len() == commands.len()
            } else {
                data.actions.is_empty()
            }),
        "script did not provide declared exports"
    );
    Ok(data)
}

pub(super) fn register(
    source: &str,
    modules: &Modules,
    lock: &str,
    grants: &BTreeSet<String>,
) -> Result<Registration> {
    let engine = engine(modules)?;
    let ast = compile(&engine, source, modules, lock, grants)?;
    if grants.contains(super::storage::GRANT) {
        ensure!(
            ast.iter_functions()
                .any(|f| f.name == "run" && f.params.len() == 1),
            "storage command requires run(ctx)"
        );
    }
    let result = engine
        .call_fn::<Dynamic>(&mut Scope::new(), &ast, "activate", ())
        .map_err(|e| anyhow!("activation failed · {e}"))?;
    rhai::serde::from_dynamic(&result).map_err(|e| anyhow!("invalid registration · {e}"))
}

/// A script may propose a request. Identity, grants and backend selection
/// are supplied by the host after this function returns.
pub(super) fn command(
    source: &str,
    modules: &Modules,
    lock: &str,
    grants: &BTreeSet<String>,
    input: &serde_json::Value,
    cancelled: &AtomicBool,
) -> Result<serde_json::Value> {
    call(source, modules, lock, grants, "run", input, cancelled)
}

pub(super) fn call(
    source: &str,
    modules: &Modules,
    lock: &str,
    grants: &BTreeSet<String>,
    function: &str,
    input: &serde_json::Value,
    cancelled: &AtomicBool,
) -> Result<serde_json::Value> {
    if script_worker::enabled() {
        return script_worker::invoke(
            source,
            modules,
            lock,
            grants,
            Job::Call {
                function: function.into(),
                input: input.clone(),
            },
            cancelled,
        );
    }
    let engine = engine(modules)?;
    let ast = compile(&engine, source, modules, lock, grants)?;
    let result = engine
        .call_fn::<Dynamic>(
            &mut Scope::new(),
            &ast,
            function,
            (crate::script::json_to_dynamic(input),),
        )
        .map_err(|e| anyhow!("command failed · {e}"))?;
    let value = crate::script::dynamic_to_json(&result).map_err(|e| anyhow!("{e}"))?;
    ensure!(
        serde_json::to_vec(&value)?.len() <= 64 * 1024,
        "script request too large"
    );
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn activity_roles_require_local_views_and_editor_for_builtin_kinds() {
        let exports = ["example.graph".to_owned(), "example.panel".to_owned()];
        let grants = BTreeSet::from(["graph.calls.read".into(), "reference.ui".into()]);
        let make = |kind: &str, surface: &str, navigator: &str, id: &str| {
            format!(
                r#"
            fn activate() {{ #{{
                views: [sdk::graph("example.graph", "Graph", "calls")],
                surfaces: [sdk::surface("example.panel", "Panel", "reference")],
                activities: [#{{id: "{id}", title: "Activity", overview: "Overview", review: "Review",
                    kind: "{kind}", surface: "{surface}", navigator_view: "{navigator}",
                    inspector_view: "example.panel", overview_view: "example.graph"}}]
            }} }}"#
            )
        };
        let run =
            |source: &str| activate(source, &Modules::new(), "lock", &grants, &exports, &[], &[]);
        for kind in ["software", "novel", "custom"] {
            assert!(run(&make(kind, "Editor", "example.graph", "example.activity")).is_ok());
        }
        assert!(
            run(&make(
                "custom",
                "example.panel",
                "example.graph",
                "example.activity"
            ))
            .is_ok()
        );
        assert!(
            run(&make(
                "novel",
                "example.panel",
                "example.graph",
                "example.activity"
            ))
            .is_err()
        );
        assert!(
            run(&make(
                "software",
                "example.panel",
                "example.graph",
                "example.activity"
            ))
            .is_err()
        );
        assert!(
            run(&make(
                "custom",
                "Editor",
                "foreign.graph",
                "example.activity"
            ))
            .is_err()
        );
        let collision = r#"fn activate() { #{views: [sdk::graph("example.activity", "Graph", "calls")],
            activities: [#{id:"example.activity", title:"Activity", overview:"Overview", review:"Review", surface:"Editor"}] } }"#;
        assert!(
            activate(
                collision,
                &Modules::new(),
                "lock",
                &BTreeSet::from(["graph.calls.read".into()]),
                &["example.activity".into()],
                &[],
                &[]
            )
            .is_err()
        );
        let create = |kind: &str| {
            format!(
                r#"fn activate() {{ #{{
            surfaces: [sdk::surface("example.manuscript", "Manuscript", "manuscript")],
            actions: [sdk::action("example.command", "Command", "{kind}")],
            activities: [#{{id:"example.activity", title:"Activity", overview:"Overview", review:"Review", surface:"Editor", create:["example.command"]}}]
        }} }}"#
            )
        };
        let manuscript = BTreeSet::from(["manuscript.ui".into()]);
        for (kind, allowed) in [("new_scene", true), ("publish", false)] {
            assert_eq!(
                activate(
                    &create(kind),
                    &Modules::new(),
                    "lock",
                    &manuscript,
                    &["example.manuscript".into()],
                    &["example.command".into()],
                    &[]
                )
                .is_ok(),
                allowed
            );
        }
        let legacy: ActivityDescriptor = serde_json::from_value(
            serde_json::json!({"id":"example.activity", "title":"Activity", "surface":"Editor"}),
        )
        .unwrap();
        assert_eq!(legacy.kind, ActivityKind::Custom);
        assert_eq!(legacy.navigator_view, None);
    }

    #[test]
    fn cached_scripts_still_require_authority_and_cannot_access_ambient_apis() {
        let source = r#"fn activate() { #{views:[sdk::graph("example.calls","Calls","calls")],layouts:[]} }"#;
        let exports = ["example.calls".to_owned()];
        let grants = BTreeSet::from(["graph.calls.read".into()]);
        assert!(activate(source, &Modules::new(), "lock", &grants, &exports, &[], &[]).is_ok());
        assert!(
            activate(
                source,
                &Modules::new(),
                "lock",
                &BTreeSet::new(),
                &exports,
                &[],
                &[]
            )
            .is_err()
        );
        for script in [
            r#"fn activate(){ read_file("/etc/passwd"); }"#,
            r#"import "outside" as extra; fn activate(){ extra::view() }"#,
            "fn activate(){ loop {} }",
        ] {
            assert!(
                activate(script, &Modules::new(), "lock", &grants, &exports, &[], &[]).is_err()
            );
        }
    }

    #[test]
    fn compilation_reuse_stops_at_authority_and_source_boundaries() {
        use super::super::{Pin, script_lock};
        let source = r#"import "count.rhai" as count;
            fn activate() { #{views:[], layouts:[]} }
            fn run(ctx) { let n = count::start(); n += ctx; n }"#;
        let modules = vec![("count.rhai".into(), "fn start(){ 0 }".into())];
        let grants = BTreeSet::new();
        let mut pin = Pin {
            id: "fixture".into(),
            version: "1".into(),
            digest: "first".into(),
            grants: grants.clone(),
            provider: None,
        };
        let lock = |project: &str, generation, pin: &Pin| {
            script_lock(
                std::path::Path::new(project),
                generation,
                std::slice::from_ref(pin),
                &pin.id,
            )
            .unwrap()
        };
        let original = lock("north", 1, &pin);
        register(source, &modules, &original, &grants).unwrap();
        assert!(!take_hit());
        for value in [7, 3] {
            let result = command(
                source,
                &modules,
                &original,
                &grants,
                &value.into(),
                &AtomicBool::default(),
            )
            .unwrap();
            assert_eq!(result, value);
            assert!(take_hit());
        }
        let south = lock("south", 1, &pin);
        let upgraded = lock("north", 2, &pin);
        pin.digest = "changed".into();
        for other in [south, upgraded, lock("north", 1, &pin)] {
            register(source, &modules, &other, &grants).unwrap();
            assert!(!take_hit());
        }
        register(
            source,
            &modules,
            &original,
            &BTreeSet::from(["layout.compose".into()]),
        )
        .unwrap();
        assert!(!take_hit());
        register(&format!("{source} // edited"), &modules, &original, &grants).unwrap();
        assert!(!take_hit());
        let updated = vec![("count.rhai".into(), "fn start(){ 10 }".into())];
        assert_eq!(
            command(
                source,
                &updated,
                &original,
                &grants,
                &1.into(),
                &AtomicBool::default()
            )
            .unwrap(),
            11
        );
        assert!(!take_hit());
    }

    #[test]
    fn discover_only_rhai_import_statements() {
        let source = r##"
            let help = `type import "missing.rhai" here`;
            /* nested /* comment */ import "also-missing.rhai" as skip; */
            import "real.rhai" as real;
            fn activate() { real::view() }
        "##;
        assert_eq!(imports(source).unwrap(), ["real.rhai"]);
    }

    #[test]
    fn verified_modules_are_self_contained_and_bounded() {
        let source = r#"import "views.rhai" as views; fn activate() { #{views:[views::calls()],layouts:[]} }"#;
        let modules = Vec::from([(
            "views.rhai".to_owned(),
            r#"fn calls() { sdk::graph("example.calls", "Calls", "calls") }"#.to_owned(),
        )]);
        let exports = ["example.calls".to_owned()];
        let grants = BTreeSet::from(["graph.calls.read".into()]);
        assert!(activate(source, &modules, "lock", &grants, &exports, &[], &[]).is_ok());
        assert!(
            activate(
                r#"import "missing.rhai" as missing; fn activate() { missing::calls() }"#,
                &modules,
                "lock",
                &grants,
                &exports,
                &[],
                &[]
            )
            .is_err()
        );
    }

    #[test]
    fn story_memory_cannot_borrow_another_packages_context_action() {
        let source = r#"fn activate() { #{
            views: [], layouts: [],
            surfaces: [sdk::surface("example.novel.memory", "Story Memory", "story_memory")],
            actions: []
        }}"#;
        let grants = BTreeSet::from(["manuscript.ui".to_owned()]);
        let err = activate(
            source,
            &Modules::new(),
            "lock",
            &grants,
            &["example.novel.memory".into()],
            &[],
            &[],
        )
        .unwrap_err();
        assert!(err.to_string().contains("story_context"));
    }

    #[test]
    fn manuscript_contributions_are_declared_and_granted_without_a_script_command() {
        let source = r#"fn activate() { #{
            views: [], layouts: [],
            surfaces: [sdk::surface("example.novel.manuscript", "Manuscript", "manuscript")],
            actions: [
                sdk::action("example.novel.new_scene", "New scene", "new_scene"),
                sdk::action("example.novel.story_bible", "Story bible", "story_bible"),
                sdk::action("example.novel.editions", "Editions", "editions")
            ]
        } }"#;
        let views = ["example.novel.manuscript".to_owned()];
        let actions = [
            "example.novel.new_scene".to_owned(),
            "example.novel.story_bible".to_owned(),
            "example.novel.editions".to_owned(),
        ];
        let grants = BTreeSet::from(["manuscript.ui".to_owned()]);
        let registration = activate(
            source,
            &Modules::new(),
            "lock",
            &grants,
            &views,
            &actions,
            &[],
        )
        .unwrap();
        assert_eq!(registration.surfaces[0].kind, SurfaceKind::Manuscript);
        assert_eq!(registration.actions[0].kind, ActionKind::NewScene);
        assert_eq!(registration.actions[1].kind, ActionKind::StoryBible);
        assert_eq!(registration.actions[1].title, "Story bible");
        assert_eq!(registration.actions[2].kind, ActionKind::Editions);
        assert_eq!(registration.actions[2].title, "Editions");
        assert!(
            activate(
                source,
                &Modules::new(),
                "lock",
                &BTreeSet::new(),
                &views,
                &actions,
                &[]
            )
            .is_err()
        );

        let duplicate_kind = r#"fn activate() { #{
            views: [], layouts: [],
            surfaces: [
                sdk::surface("example.novel.manuscript", "Manuscript", "manuscript"),
                sdk::surface("example.novel.other", "Other", "manuscript")
            ], actions: []
        } }"#;
        assert!(
            activate(
                duplicate_kind,
                &Modules::new(),
                "lock",
                &grants,
                &[
                    "example.novel.manuscript".to_owned(),
                    "example.novel.other".to_owned()
                ],
                &[],
                &[]
            )
            .is_err()
        );

        let action_without_manuscript = r#"fn activate() { #{
            views: [], layouts: [], surfaces: [],
            actions: [sdk::action("example.novel.new_scene", "New scene", "new_scene")]
        } }"#;
        assert!(
            activate(
                action_without_manuscript,
                &Modules::new(),
                "lock",
                &grants,
                &[],
                &actions,
                &[]
            )
            .is_err()
        );

        let conflicting_roles = r#"fn activate() { #{
            views: [], layouts: [],
            surfaces: [sdk::surface("example.novel.shared", "Manuscript", "manuscript")],
            actions: [sdk::action("example.novel.shared", "New scene", "new_scene")]
        } }"#;
        let shared = ["example.novel.shared".to_owned()];
        assert!(
            activate(
                conflicting_roles,
                &Modules::new(),
                "lock",
                &grants,
                &shared,
                &shared,
                &[]
            )
            .is_err()
        );

        let legacy = r#"fn activate() { #{views: [], layouts: []} }"#;
        assert!(
            activate(
                legacy,
                &Modules::new(),
                "lock",
                &BTreeSet::new(),
                &[],
                &["example.legacy.command".to_owned()],
                &[]
            )
            .is_ok()
        );
    }

    #[test]
    fn each_host_surface_requires_its_own_project_grant() {
        for (kind, required) in [
            ("execution", "activity.ui"),
            ("publisher", "publisher.ui"),
            ("sound", "sound.ui"),
            ("instagram", "instagram.ui"),
            ("mesh", "mesh.ui"),
            ("simulation", "simulation.ui"),
            ("telemetry", "telemetry.read"),
            ("reference", "reference.ui"),
            ("workers", "workers.ui"),
        ] {
            let source = format!(
                r#"fn activate() {{ #{{surfaces:[sdk::surface("example.panel", "Panel", "{kind}")]}} }}"#
            );
            for grant in [
                "publisher.ui",
                "sound.ui",
                "instagram.ui",
                "activity.ui",
                "mesh.ui",
                "simulation.ui",
                "telemetry.read",
                "reference.ui",
                "workers.ui",
                "manuscript.ui",
            ] {
                let result = activate(
                    &source,
                    &vec![],
                    "",
                    &BTreeSet::from([grant.to_owned()]),
                    &["example.panel".into()],
                    &[],
                    &[],
                );
                assert_eq!(
                    result.is_ok(),
                    grant == required,
                    "{kind} with {grant}: {result:?}"
                );
            }
        }
    }

    #[test]
    fn layouts_accept_only_their_own_qualified_surfaces() {
        let source = r#"fn activate() { #{
            views: [sdk::graph("example.novel.story", "Story", "story")],
            surfaces: [sdk::surface("example.novel.manuscript", "Manuscript", "manuscript")],
            actions: [],
            layouts: [#{
                id: "example.novel.layout", title: "Novel", graph: "example.novel.story",
                panels: ["example.novel.manuscript", "Editor"]
            }]
        } }"#;
        let grants = BTreeSet::from([
            "graph.story.read".to_owned(),
            "layout.compose".to_owned(),
            "manuscript.ui".to_owned(),
        ]);
        assert!(
            activate(
                source,
                &Modules::new(),
                "lock",
                &grants,
                &[
                    "example.novel.story".to_owned(),
                    "example.novel.manuscript".to_owned()
                ],
                &[],
                &["example.novel.layout".to_owned()]
            )
            .is_ok()
        );
        for invalid in ["other.novel.manuscript", "Manuscript", "Timeline", "Canvas"] {
            let invalid_source = source.replace(
                r#"panels: ["example.novel.manuscript","#,
                &format!(r#"panels: ["{invalid}","#),
            );
            assert!(
                activate(
                    &invalid_source,
                    &Modules::new(),
                    "lock",
                    &grants,
                    &[
                        "example.novel.story".to_owned(),
                        "example.novel.manuscript".to_owned()
                    ],
                    &[],
                    &["example.novel.layout".to_owned()]
                )
                .is_err()
            );
        }
    }
}
