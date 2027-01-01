mod watch;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
pub use watch::watch_story;

use anyhow::{Context, Result};
use qt_core::{
    capabilities::{
        CapabilityKind, CapabilityRegistry, CapabilitySpec, DispatchRequest, Grant, Grants,
        HostBinding, HostInvocation, ReturnEnvelope, SchemaBounds,
    },
    editor_files::EditorFiles,
    projects::ProjectStore,
};
use std::sync::{
    Mutex,
    atomic::{AtomicU64, Ordering},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Domain {
    Calls,
    Story,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Graph {
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
    pub truncated: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Node {
    pub kind: String,
    pub id: String,
    pub label: String,
    pub path: Option<PathBuf>,
}
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Edge {
    pub id: String,
    pub from: usize,
    pub to: usize,
    pub label: String,
}

/// Keys are scoped to a project and graph domain. Length-prefix both
/// endpoints so punctuation in symbol names cannot introduce aliases.
fn relationship(graph: &Graph, from: usize, to: usize, label: &str) -> String {
    let a = &graph.nodes[from].id;
    let b = &graph.nodes[to].id;
    format!("{}:{a}{}:{b}{label}", a.len(), b.len())
}

const MAX_NODES: usize = 80;
const MAX_EDGES: usize = 160;

const GRAPH_READ: &str = "core.graph.read";
const DESKTOP: &str = "qt.desktop";

/// One registry per running project. Identity is bound on the first local read.
/// A replaced directory cannot inherit a previous runtime's authority.
pub(crate) struct GraphHost {
    registry: Mutex<CapabilityRegistry>,
    requests: AtomicU64,
}

impl GraphHost {
    pub(crate) fn new(project: &str) -> Result<Self> {
        let read = Grants::from([Grant::Read]);
        let mut registry = CapabilityRegistry::default();
        registry.register(
            CapabilitySpec {
                id: GRAPH_READ.into(),
                major_version: 1,
                kind: CapabilityKind::Query,
                required_grants: read.clone(),
                bounds: SchemaBounds {
                    max_output_bytes: 512 * 1024,
                    max_json_fields: 2048,
                    ..Default::default()
                },
            },
            HostBinding::trusted(
                project,
                DESKTOP,
                "qt.graph",
                1,
                read.clone(),
                read.clone(),
                read,
            ),
        )?;
        Ok(Self {
            registry: Mutex::new(registry),
            requests: AtomicU64::new(1),
        })
    }
}

/// Reserve before enqueueing. A busy project cannot grow the blocking
/// pool without bound, and a disposed view cancels queued work.
pub fn request(
    runtime: &crate::Runtime,
    domain: Domain,
) -> async_channel::Receiver<Result<Graph, String>> {
    static WORKERS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);
    let (tx, rx) = async_channel::bounded(1);
    let Some(slot) = runtime.reserve_graph() else {
        let _ = tx.try_send(Err("Graph queue full. Refresh to retry.".into()));
        return rx;
    };
    let work = runtime.clone();
    runtime.engine().spawn(async move {
        let worker = tokio::select! {
            result=WORKERS.acquire()=>match result{Ok(permit)=>permit,Err(_)=>return},
            _=tx.closed()=>return,
        };
        let cancelled = tx.clone();
        let result = tokio::task::spawn_blocking(move || {
            let _reservation = (worker, slot);
            load(&work, domain, || cancelled.is_closed())
        })
        .await
        .map_err(|e| e.to_string())
        .and_then(|r| r.map_err(|e| format!("{e:#}")));
        let _ = tx.send(result).await;
    });
    rx
}

/// Local UI queries read the latest available snapshot. The precondition here
/// is the project incarnation, not a promise that the index is up to date.
fn load(runtime: &crate::Runtime, domain: Domain, cancelled: impl Fn() -> bool) -> Result<Graph> {
    anyhow::ensure!(
        !runtime.engine().is_ssh_project(),
        "graph unavailable for SSH workspaces"
    );
    anyhow::ensure!(!cancelled(), "graph view closed");
    let store = ProjectStore::new(runtime.agent_home());
    let context = || -> Result<HostInvocation> {
        let project_id = store.identity(runtime.engine().cwd())?;
        Ok(HostInvocation {
            current_revision: project_id.clone(),
            project_id,
            owner_id: DESKTOP.into(),
            generation: 1,
            invocation_grants: Grants::from([Grant::Read]),
            proposal_owner_id: None,
        })
    };
    let host = context()?;
    let graphs = runtime.graph_host(&host.project_id)?;
    let lock = || {
        graphs
            .registry
            .lock()
            .map_err(|_| anyhow::anyhow!("graph registry unavailable"))
    };
    let id = format!("graph-{}", graphs.requests.fetch_add(1, Ordering::Relaxed));
    let request = DispatchRequest {
        request_id: id.clone(),
        correlation_id: id,
        capability: GRAPH_READ.into(),
        major_version: 1,
        expected_revision: host.current_revision.clone(),
        requested_grants: Grants::from([Grant::Read]),
        arguments: serde_json::json!({"domain":match domain {Domain::Story=>"story", Domain::Calls=>"calls"}}),
    };
    let permit = lock()?.dispatch(&request, &host)?;
    let result = (|| {
        let graph = project(runtime, domain)?;
        let reply = ReturnEnvelope {
            request_id: request.request_id.clone(),
            correlation_id: request.correlation_id,
            result: serde_json::to_value(&graph)?,
        };
        let current = context()?;
        let mut registry = lock()?;
        if cancelled() {
            registry.cancel(permit.request_id());
        }
        registry.validate_return(&permit, &reply, &current)?;
        registry.finish(&permit, &current)?;
        Ok(graph)
    })();
    if result.is_err() {
        lock()?.cancel(permit.request_id());
    }
    result
}

fn project(runtime: &crate::Runtime, domain: Domain) -> Result<Graph> {
    match domain {
        Domain::Calls => Ok(calls(
            runtime.engine().cwd(),
            runtime.index_service().project_root(),
            &runtime.index_service().code_index(),
        )),
        Domain::Story => story(runtime),
    }
}

/// Edges are call sites. Their file identifies the caller, never the callee.
/// Avoid guessing a source for ambiguous short names.
fn calls(root: &Path, index_root: &Path, index: &qt_index::code_index::CodeIndex) -> Graph {
    // The index can cover a whole repository even when the user opened
    // one nested folder. Scope before resolving names or counting nodes.
    let local = |path: &Path| confined_path(root, &index_root.join(path));
    let mut symbols = BTreeMap::new();
    for symbol in index.functions.iter().filter(|s| local(&s.file).is_some()) {
        for key in [&symbol.name, &symbol.qualified_name] {
            symbols
                .entry(key.as_str())
                .and_modify(
                    |found: &mut Option<&qt_index::code_index::FunctionSymbol>| {
                        if found.is_some_and(|first| {
                            first.file != symbol.file || first.line != symbol.line
                        }) {
                            *found = None;
                        }
                    },
                )
                .or_insert(Some(symbol));
        }
    }
    let mut graph = Graph {
        nodes: vec![],
        edges: vec![],
        truncated: false,
    };
    let mut ids = BTreeMap::new();
    let mut seen = BTreeSet::new();
    let mut intern = |graph: &mut Graph, name: &str, source: Option<&std::path::Path>| {
        let symbol = symbols
            .get(name)
            .copied()
            .flatten()
            .filter(|s| source.is_none_or(|path| path == s.file));
        let qualified = symbol.map_or(name, |s| s.qualified_name.as_str());
        let path = source
            .or_else(|| symbol.map(|s| s.file.as_path()))
            .and_then(local);
        let id =
            serde_json::to_string(&(path.as_ref().map(|p| p.to_string_lossy()), qualified)).ok()?;
        if let Some(&existing) = ids.get(&id) {
            return Some(existing);
        }
        if graph.nodes.len() >= MAX_NODES {
            graph.truncated = true;
            return None;
        }
        let i = graph.nodes.len();
        ids.insert(id.clone(), i);
        graph.nodes.push(Node {
            kind: if path.is_some() {
                "Function"
            } else {
                "External call"
            }
            .into(),
            id,
            label: symbol.map_or(name, |s| &s.name).into(),
            path,
        });
        Some(i)
    };
    for edge in index.call_graph.iter().filter(|e| local(&e.file).is_some()) {
        let Some(from) = intern(&mut graph, &edge.caller, Some(&edge.file)) else {
            continue;
        };
        let Some(to) = intern(&mut graph, &edge.callee, None) else {
            continue;
        };
        if !seen.insert((from, to)) {
            continue;
        }
        if graph.edges.len() == MAX_EDGES {
            graph.truncated = true;
            break;
        }
        graph.edges.push(Edge {
            id: relationship(&graph, from, to, "calls"),
            from,
            to,
            label: "calls".into(),
        });
    }
    if graph.nodes.is_empty() {
        for symbol in index.functions.iter().filter(|s| local(&s.file).is_some()) {
            if intern(&mut graph, &symbol.qualified_name, Some(&symbol.file)).is_none() {
                break;
            }
        }
    }
    graph
}

fn confined_path(root: &std::path::Path, path: &std::path::Path) -> Option<PathBuf> {
    let relative = if path.is_absolute() {
        path.strip_prefix(root).ok()?
    } else {
        path
    };
    if relative.components().any(|c| {
        matches!(
            c,
            std::path::Component::ParentDir
                | std::path::Component::RootDir
                | std::path::Component::Prefix(_)
        )
    }) {
        return None;
    }
    Some(relative.to_path_buf())
}

fn story(runtime: &crate::Runtime) -> Result<Graph> {
    let files = EditorFiles::open(runtime.engine().cwd())?;
    let text = match files.load("story/notes.json") {
        Ok(file) => file.contents,
        Err(qt_core::editor_files::EditorFileError::Io { source, .. })
            if source.kind() == std::io::ErrorKind::NotFound =>
        {
            return Ok(Graph {
                nodes: vec![],
                edges: vec![],
                truncated: false,
            });
        }
        Err(error) => return Err(error).context("load story/notes.json"),
    };
    project_story(qt_novel::Bible::parse(text)?)
}
fn project_story(bible: qt_novel::Bible) -> Result<Graph> {
    let mut graph = Graph {
        nodes: bible
            .entries
            .values()
            .take(MAX_NODES)
            .map(|e| Node {
                kind: e.kind.clone(),
                id: e.id.clone(),
                label: e.name.clone(),
                path: Some("story/notes.json".into()),
            })
            .collect(),
        edges: Vec::new(),
        truncated: bible.entries.len() > MAX_NODES,
    };
    let ids: BTreeMap<_, _> = graph
        .nodes
        .iter()
        .enumerate()
        .map(|(i, n)| (n.id.clone(), i))
        .collect();
    let mut seen_edges = BTreeSet::new();
    for link in &bible.links {
        if let (Some(&from), Some(&to)) = (ids.get(&link.from), ids.get(&link.to)) {
            if !seen_edges.insert((from, to, link.label.clone())) {
                continue;
            }
            if graph.edges.len() < MAX_EDGES {
                graph.edges.push(Edge {
                    id: relationship(&graph, from, to, &link.label),
                    from,
                    to,
                    label: link.label.clone(),
                });
            } else {
                graph.truncated = true;
                break;
            }
        }
    }
    Ok(graph)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn call_sites_do_not_redirect_callees_to_the_caller_file() {
        use qt_index::code_index::{CallGraphEdge, CodeIndex, FunctionSymbol};
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let function = |name: &str| FunctionSymbol {
            name: name.into(),
            qualified_name: name.into(),
            file: root.join(format!("{name}.rs")),
            line: 1,
            kind: "function".into(),
        };
        let call = CallGraphEdge {
            caller: "start".into(),
            callee: "run".into(),
            file: root.join("start.rs"),
            line: 3,
        };
        let index = CodeIndex {
            functions: vec![function("start"), function("run")],
            call_graph: vec![call.clone(), call],
            ..Default::default()
        };
        let graph = calls(root, root, &index);
        assert_eq!(graph.edges.len(), 1);
        assert_eq!(graph.nodes[graph.edges[0].to].path, Some("run.rs".into()));
        assert_eq!(
            confined_path(root, std::path::Path::new("../outside.rs")),
            None
        );
        assert_eq!(
            confined_path(root, &root.parent().unwrap().join("outside.rs")),
            None
        );
    }

    #[test]
    fn nested_projects_exclude_sibling_calls_and_rebase_sources() {
        use qt_index::code_index::{CallGraphEdge, CodeIndex};
        let dir = tempfile::tempdir().unwrap();
        let paths = ["south/main.rs", "north/main.rs", "north/../south/secret.rs"];
        let index = CodeIndex {
            call_graph: paths
                .iter()
                .enumerate()
                .map(|(i, file)| CallGraphEdge {
                    file: PathBuf::from(file),
                    caller: format!("caller{i}"),
                    callee: format!("callee{i}"),
                    line: 5,
                })
                .collect(),
            ..Default::default()
        };
        let graph = calls(&dir.path().join("north"), dir.path(), &index);
        assert_eq!(graph.nodes.len(), 2);
        assert_eq!(graph.nodes[0].label, "caller1");
        assert_eq!(graph.nodes[0].path.as_deref(), Some(Path::new("main.rs")));
        assert_eq!(graph.nodes[1].path, None);
    }

    #[test]
    fn bounded_notebook_keeps_only_links_between_visible_entities() {
        let entities:Vec<_>=(0..MAX_NODES+2).map(|i|serde_json::json!({"id":format!("p{i:03}"),"name":format!("Person {i}"),"kind":"character"})).collect();
        let data = serde_json::json!({"entities":entities,"relationships":[
            {"from":"p000","to":"p001","label":"knows"},
            {"from":"p000","to":"p001","label":"knows"},
            {"from":"p000","to":"p081","label":"knows"}
        ]});
        let graph = project_story(qt_novel::Bible::parse(data.to_string()).unwrap()).unwrap();
        assert!(graph.truncated);
        assert_eq!(graph.nodes.len(), MAX_NODES);
        assert_eq!(graph.edges.len(), 1);
        assert_eq!(graph.nodes[graph.edges[0].to].label, "Person 1");
    }
}
