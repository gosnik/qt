# AI-native workspace engine — Architecture and Plugin SDK Handover

**Status:** Proposed engineering specification / architecture decision record  
**Revision:** 1.0 (28 December 2026)  
**Audience:** Rust platform, UI/rendering, plugin-runtime, editor, AI orchestration and security engineers  
**Product name:** Not final. “Workspace Engine” is a neutral technical name, not a cleared trademark.  
**Companion document:** `folio-space-design-handover.md`, revision 1.0 (28 December 2026). That document defines the UX; this document defines the recommended implementation architecture and extension contracts.

> This is a proposed design, not an implementation report. The current application is understood to use Rust + GPUI. No source repository was inspected, no engine migration has been performed, and the proposed API declarations, WIT and examples are not yet compiled against a pinned dependency set. Adopt the contracts through a vertical slice and conformance tests before freezing SDK v1.

## Contents

1. [Executive summary and decisions](#1-executive-summary-and-decisions)
2. [Architecture and ownership](#2-architecture-and-ownership)
3. [Workspace engine, visualisation and semantic navigation](#3-workspace-engine-visualisation-and-semantic-navigation)
4. [Plugin model and package format](#4-plugin-model-and-package-format)
5. [Discovery, lifecycle and reload](#5-discovery-lifecycle-and-reload)
6. [Unified capability protocol](#6-unified-capability-protocol)
7. [Rhai SDK and runtime](#7-rhai-sdk-and-runtime)
8. [Native provider ABI](#8-native-provider-abi)
9. [WebAssembly Component Model API](#9-webassembly-component-model-api)
10. [End-to-end plugin examples](#10-end-to-end-plugin-examples)
11. [Security, permissions and trust](#11-security-permissions-and-trust)
12. [Concurrency, persistence and performance](#12-concurrency-persistence-and-performance)
13. [Developer experience and distribution](#13-developer-experience-and-distribution)
14. [Repository structure and implementation roadmap](#14-repository-structure-and-implementation-roadmap)
15. [Acceptance criteria and verification](#15-acceptance-criteria-and-verification)
16. [Open decisions, risks and references](#16-open-decisions-risks-and-references)

---

## 1. Executive summary and decisions

Build a local-first, AI-native creative operating environment rather than a conventional IDE with a chatbot. The application supports coding, long-form writing, research, project planning, game development and extensible specialist workbenches. Its central differentiators are persistent concurrent projects, independent autonomous activities, and semantic navigation through Portfolio → Project → Activity → Artifact → Focus.

The proposed platform is a Rust application core, a Bevy spatial presentation engine, egui professional interface, and Rhai as the primary composition and orchestration language. Trusted native providers and portable sandboxed WebAssembly components add capabilities that require compiled code. The same extension registry and capability dispatcher serves scripts, native UI, commands and authorised AI tools.

| ID | Proposed decision | Rationale |
|---|---|---|
| ADR-01 | Keep project, document and activity models independent of all UI frameworks. | Preserve state across views, agents, frontends and future migrations. |
| ADR-02 | Evaluate Bevy + egui as the primary desktop presentation engine. | Cameras, ECS, rendering layers and render-to-texture support spatial views; egui supports screen-space tooling. Validate text editing and accessibility before migrating GPUI wholesale. |
| ADR-03 | Treat Rhai as the default extension composition language. | Script-only plugins can be installed and modified without rebuilding the host or distributing platform binaries. |
| ADR-04 | Provide compiled capability providers through a versioned C ABI and Wasm Component Model/WIT. | Independent compilation without crossing unstable Rust ABI boundaries. |
| ADR-05 | Use the same semantic SDK for all backends. | Rhai scripts can consume built-in, native, Wasm or later remote services without changing domain logic. |
| ADR-06 | Load optional native libraries at process startup; do not unload or hot-swap them while running. | ECS callbacks, code pointers, threads and destructors make arbitrary native unloading unsafe. |
| ADR-07 | The host owns rendering, authoritative state, commands, permissions, jobs and persistence. | Plugins contribute data, descriptors, scoped operations and presentation models rather than owning unrestricted engine state. |
| ADR-08 | Native code is trusted by definition; Wasm and Rhai are restricted by capabilities and limits. | A manifest or signature is not a sandbox. Untrusted high-risk scripts/providers need stronger isolation. |
| ADR-09 | Use reactive, incremental updates and render only when needed. | Avoid game-loop overhead while idle; protect editing responsiveness during concurrent background work. |
| ADR-10 | Preserve the existing UX handover as the product contract. | Extension capability cannot fragment navigation, create conflicting activity state or bypass human review. |

### 1.1 Scope

**Initial delivery:** desktop engine proof of concept; built-in reusable graph/timeline/canvas and document views; two domain plugins (development and writing); manifest discovery; per-project activation; Rhai SDK; persistent layouts and activity integration; startup loading of independently compiled example native and Wasm providers.

**Later:** advanced 3D/CAD/simulation workbenches, marketplace, remote providers, process-isolated native workers, plugin authoring tools, richer editor surfaces, browser frontend compatibility and collaborative features.

**Non-goals for SDK v1:** arbitrary third-party Bevy `Plugin` trait objects loaded as native Rust libraries; unrestricted ECS access from scripts; native hot-unloading; custom GPU command submission by untrusted plugins; replacing mature code editing with a basic egui text widget; treating viewport focus as authorization.

### 1.2 Terminology

- **Host:** the main application and all trusted built-in services.
- **Plugin package:** independently installed manifest, Rhai sources, optional compiled providers and assets.
- **Provider:** an implementation of a versioned capability interface; built-in, native, Wasm or eventually remote.
- **Capability:** a namespaced, schema-described operation such as `graph.layout`, `robotics.kinematics.solve-ik` or `documents.propose-edit`.
- **View instance:** a specific docked, floating or spatial representation of an object, bound to a project, a stable view ID, selection and local state.
- **Activity:** durable user/agent work managed by the activity service, not a viewport or script invocation.
- **SDK:** the stable semantic interface plus binding generation, package tooling, documentation and conformance tests.

## 2. Architecture and ownership

~~~mermaid
flowchart TB
    U[User / keyboard / command palette]
    S[Workspace shell: egui dock / inspector / activity dock]
    V[Bevy spatial presentation and reusable visual engines]
    R[Rhai runtime: package init, view composition, events, workflows]
    G[Registry and capability dispatcher]
    P[Permission, schema and revision validation]
    B[Built-in Rust services]
    N[Trusted native provider: C ABI]
    W[Wasm provider: WIT / Wasmtime]
    J[Job manager and async workers]
    D[(Project, document, activity, decision and changeset stores)]
    E[Sequenced event bus / projections]
    U --> S
    S <--> V
    S --> R
    R --> G
    S --> G
    G --> P
    P --> B
    P --> N
    P --> W
    B <--> J
    N --> J
    W --> J
    B <--> D
    J --> D
    D --> E
    E --> S
    E --> V
    E --> R
~~~

### 2.1 Component boundaries

| Layer | Owns | Must not own |
|---|---|---|
| Domain core | Projects, stable artifact/entity IDs, revisions, relations, typed commands, decisions and change records | Window handles, ECS entities or egui IDs |
| Activity service | Durable activity FSM, checkpoints, task scheduler, provider abstraction, tool policy, approval/review workflow | Visible project or panel state |
| Workspace shell | Dock tree, per-project sessions, command palette, shortcuts, editor bindings, light/dark theme, accessibility | Canonical document contents or agent execution |
| Bevy presentation | World-space entities, cameras, animations, picking, culling, render layers, view instances, thumbnails | Authoritative project state or unrestricted script security |
| Visual engines | Native graph, timeline, canvas, map, 3D, plots and board rendering/edit interaction | Domain-specific business logic |
| Rhai runtime | Compiled AST cache, package environments, event handlers, composition, validated command generation | Blocking I/O, rendering loops, native mutable references |
| Capability runtime | Registry, schema validation, dispatch, identity/scope, job handles, errors, tracing | Rendering implementation or permission escalation |
| Compiled providers | Computational kernels, format importers, analyses, simulation, specialist integrations | Direct access to host Rust internals or unmediated canonical writes |
| Plugin manager | Discovery, verification, dependency solving, activation, migration, disable/recovery | Host rebuild or direct arbitrary native hot-swap |

The canonical data layer remains usable from a GPUI frontend during migration and from future frontends. Build a narrow shared API rather than making services depend on Bevy. In-process domain services may use direct Rust APIs; extensions must use the stable SDK.

### 2.2 Canonical domain records

The following are conceptual Rust types; actual database schema and ID choices are to be agreed.

~~~rust
struct Project { id: ProjectId, roots: Vec<ProjectRoot>, revision: RevisionId }
struct Artifact { id: ArtifactId, project: ProjectId, revision: RevisionId, kind: ArtifactKind }
struct SemanticEntity { id: SemanticEntityId, project: ProjectId, kind: String }
struct Relationship { from: SemanticEntityId, to: SemanticEntityId, kind: String, evidence: EvidenceRef }
struct Activity { id: ActivityId, project: ProjectId, state: ActivityState, checkpoint: Option<CheckpointId> }
struct Decision { id: DecisionId, activity: ActivityId, status: DecisionStatus }
struct ChangeSet { id: ChangeSetId, project: ProjectId, base_revisions: Vec<ArtifactRevision> }
struct ViewInstance {
    id: ViewInstanceId,
    plugin: PluginId,
    view_type: ViewTypeId,
    project: Option<ProjectId>,
    target: Option<TargetRef>,
    state_version: u32,
    // presentation-only camera/selection/layout state
}
~~~

Persist domain IDs and plugin/view IDs; do not persist raw Bevy `Entity`, wgpu handles, Rhai `Dynamic`, egui runtime IDs or native pointers as durable references. Resolve them to instance-local handles on demand. A handle is an ephemeral, scoped reference, not a bearer authorization token.

### 2.3 Separation of contexts

Keep at least these distinct: active editor project, camera-visible project, selected scene entity, peeked/pinned activity, AI conversation scope, and effective execution identity. Every provider/command request includes an explicit context and the host verifies it against effective grants. Plugins must never infer permissions from the currently visible project. Closing a view cannot cancel an agent's durable work.

### 2.4 Native-first, UI-independent services

A Tokio-based service layer can run indexing, git/LSP integration, builds, AI calls, document parses, remote tools, simulation and plugin jobs off the UI thread. Use bounded channels and backpressure. The host commits commands and domain changes with revision checks, persists lifecycle events, then publishes read projections. The renderer consumes snapshots/deltas; it is not the source of truth.

## 3. Workspace engine, visualisation and semantic navigation

### 3.1 Bevy + egui responsibilities

- **Bevy world space:** orthographic 2D by default; optional 2.5D/3D where content benefits; persistent coordinates, scene hierarchy, camera targets, picking, transition easing, viewport culling, level of detail, graph edges and scene previews.
- **egui screen space:** stable-size toolbars, tabs, menus, dock manager, inspectors, activity dock, attention inbox, preferences, command palette, accessible keyboard actions. Use `bevy_egui` integration and evaluate `egui_dock`.
- **Specialised editing:** maintain real editor sessions and buffers independent of view. Evaluate Ropey, Tree-sitter, LSP client, advanced shaping/IME, bidi, undo, multi-cursor, virtualization, rich prose, export; do not assume `egui::TextEdit` meets production IDE/writing needs. Consider using proven existing editor components or retaining GPUI editing during a staged migration.
- **Render-to-texture:** Bevy cameras can render to image targets; the shell can present those textures in egui viewports. Each live view owns a camera, render target, input/focus routing and visibility. Use render layers or suitable view-specific entity filtering. Do not create one continuously rendering camera per hidden tab.

Bevy's standard `Plugin` and `PluginGroup` are used for built-in engine modules and host adapters assembled before `App::run()`. They are not a stable external binary loading mechanism. Bevy previously deprecated its dynamic plugin mechanism in 0.14 and removed it in 0.15; avoid restoring raw cross-library Rust plugin objects.

~~~rust
// Illustrative host composition; crate types below are proposed.
App::new()
    .add_plugins(DefaultPlugins)
    .add_plugins(EguiPlugin::default())
    .add_plugins((
        WorkspaceCorePlugin,
        NavigationPlugin,
        DockingPlugin,
        ThemePlugin,
        ActivityProjectionPlugin,
        VisualizationRegistryPlugin,
        CapabilityRuntimePlugin,
        RhaiRuntimePlugin,
        ExternalPluginHostPlugin,
    ))
    // Verified external descriptors are adapted by host-owned systems.
    .run();
~~~

Pin compatible versions of Bevy, bevy_egui, egui_dock and graphics/text crates together. Startup discovery should be performed before running schedules, with GPU-dependent resource realization deferred until Bevy and the renderer are ready. Register a single external-plugin adapter/framework, not one unique Bevy Plugin type per external package. Instance activation is managed by resources and ECS systems rather than repeatedly adding/removing Bevy plugins.

### 3.2 View registry and composable engines

| Engine ID | Native responsibilities | Plugin contributions |
|---|---|---|
| `core.graph` | Graph data, incremental layout, edge routing, hit testing, node culling, grouping | Node/edge schemas, mapping, palette, commands, relationships |
| `core.timeline` | Time projection, lanes, selection, range navigation, zoom | Tracks, events, time units, provenance |
| `core.canvas` | Pan/zoom, geometry, selection, snapping, lasso | Cards, connectors, grouped objects, overlays |
| `core.map` | Coordinate projection, tile/image layers, geometry and markers | Geography/world atlas data, places, overlays |
| `core.scene3d` | Cameras, native meshes, materials, animations, picking | Assets, scene descriptors, model transforms, domain tools |
| `core.plot` | Large-series decimation, axes, streaming traces | Datasets, units, series, channels |
| `core.document` | Editor sessions, buffer access, selection, rendering | Formats, commands, language/domain integrations, annotations |
| `core.workflow` | DAG/flow visualisation, status, task selection | Workflow schemas, state mapping, actions |
| `core.board` | Columns, cards, drag, virtualisation | Grouping policies, filters, metadata |
| `core.dashboard` | Widget grids, native labels and charts | Schema-bound KPIs, actions, projections |

Use normalized model descriptors and incremental patches, not one Rhai-to-host call for every primitive in a large dataset. A view may use more than one engine (e.g., timeline + manuscript; graph + code; 3D scene + telemetry). A complex custom engine may require a first-party host module or an extended rendering protocol; the SDK cannot promise arbitrary Bevy system or GPU access without architectural work.

### 3.3 View instance lifecycle

A view descriptor declares view id, supported target kinds, semantic scales, engine, create/update handlers, context actions and state schema version. The host instantiates independent views with a `ViewInstanceId`, project/target references and viewport/camera state. Native view controllers handle pointer and keyboard input, camera gestures, accessibility, widget focus and drag capture. Scripts supply semantic intent and validated visual models.

- `create`: capture scoped snapshot, build retained view model.
- `update`: process event/diff, produce bounded patches; host checks instance generation/version.
- `hide`: pause view-specific subscriptions/rendering if allowed, retain editor state.
- `show`: restore camera/selection, reconcile against current revision.
- `dispose`: release camera, texture, model, subscriptions and ephemeral handles.
- `serialize/migrate`: store versioned data only; unavailable plugins appear as recoverable placeholders rather than deleting layouts.

Two views of the same project must not share mutable viewport selection or camera by accident. A dock tab may be pinned to another project even while the current editor changes.

### 3.4 Semantic zoom is a shared UX contract

| Level | Common representation | Development example | Writing example |
|---|---|---|---|
| 0 Portfolio | Spatial project regions, agent status, attention | Repositories / build status | Novels / writing activities |
| 1 Project | Workstreams and knowledge topology | Modules/dependencies | Acts, characters, plot |
| 2 Activity | Objective, phase, log, decisions | Refactor mission | Continuity review |
| 3 Artifact | Specialised editor | Source file/diff | Chapter/manuscript |
| 4 Focus | Precision target and actions | Selected function/diagnostic | Passage/character/detail |

Navigation and layout presets are orthogonal: Develop, Write, Plan, Research, Review, Focus all use the same dock manager. A plugin registers representations, contextual actions and optional layouts, not its own navigation hierarchy. Support direct links, history, bookmarks, continuous camera zoom with hysteresis, persistent spatial positions, selection separate from entering, keyboard alternatives, reduced motion and explicit rendering/input focus.

### 3.5 Activities and cross-project controls

The Activity Dock, Attention Inbox, Project Compass and Mission Atlas subscribe to the same activity projections. Plugins can contribute project/activity visual summaries and commands but cannot redefine authoritative status or invent progress percentages. Distinguish plan approval from accepting resulting changes. Background project peeks must not alter the camera, editor context or permission scope. Changesets require base revisions and human policy review. A failed/disabled view must not disable core activity monitoring.

## 4. Plugin model and package format

### 4.1 Composition model

| Package type | Entry | Implementation | Intended use |
|---|---|---|---|
| Declarative | Manifest/assets | Host descriptors | Themes, templates, layouts, schemas |
| Script-only | Rhai | Native capabilities already in host | Typical domain workbenches, automation and visual composition |
| Rhai + native | Rhai + platform CDylib | Native compiled provider | Trusted compute, hardware, specialist formats |
| Rhai + Wasm | Rhai + component | Wasm compiled provider | Portable third-party algorithms/tools |
| Rhai + both | Rhai + per-platform native + Wasm | Explicitly selected backend | Native acceleration plus portable fallback |
| Future | Rhai + remote binding | Versioned service protocol | Remote compute, builds or simulations |

Rhai is an optional composition layer, not the required execution bridge for host-driven high-throughput services. The host and authorised agents may invoke the same typed capability dispatcher directly. A script-only plugin can add views and behaviour at runtime without a host rebuild. A compiled extension can introduce new computational capabilities, but new *rendering semantics* require support by host scene/visual APIs or a trusted built-in engine.

### 4.2 On-disk layout (proposed .wspkg archive)

~~~text
robotics.workbench/
├── plugin.toml
├── init.rhai
├── views/
│   ├── robot_view.rhai
│   └── architecture.rhai
├── workflows/
│   └── test_report.rhai
├── layouts/
│   └── engineering.rhai
├── schemas/
│   ├── kinematics-solve-input.json
│   └── kinematics-solve-output.json
├── providers/
│   ├── robotics.component.wasm
│   ├── linux-x86_64/
│   │   └── librobotics.so
│   ├── windows-x86_64/
│   │   └── robotics.dll
│   └── macos-aarch64/
│       └── librobotics.dylib
├── assets/
│   ├── models/
│   └── icons/
├── LICENSE
└── checksums.json
~~~

Archive extension/name is provisional. Installation must extract to a staging location with strict limits and reject absolute paths, traversal, symlink escapes, duplicate normalized names, excessive decompression, unsigned substitutions and files outside a plugin's own package root. Activate versioned immutable package directories atomically. Do not trust a manifest's self-declared grants or checksums as proof of publisher identity.

### 4.3 Manifest example

~~~toml
manifest_version = 1

[plugin]
id = "example.robotics.workbench"
name = "Robotics Workbench"
version = "1.0.0"
publisher = "Example"
sdk = ">=1.0.0, <2.0.0"
entry = "init.rhai"
activation = "project"
state_schema = 1

[dependencies]
"core.scene3d" = ">=1.0.0, <2.0.0"
"core.graph" = ">=1.0.0, <2.0.0"
"core.plot" = ">=1.0.0, <2.0.0"

[permissions]
request = [
  "project.metadata.read",
  "artifact.read:robot-model",
  "scene.compose",
  "jobs.submit",
  "plugin.storage"
]
# Requested scopes, NOT automatically granted permissions.

[[providers]]
id = "kinematics"
interface = "example.robotics.kinematics@1"
order = ["wasm", "native"] # deployment preference; host policy is authoritative
wasm = "providers/robotics.component.wasm"
native.linux-x86_64 = "providers/linux-x86_64/librobotics.so"
native.windows-x86_64 = "providers/windows-x86_64/robotics.dll"
native.macos-aarch64 = "providers/macos-aarch64/librobotics.dylib"

[[capabilities]]
id = "example.robotics.kinematics.solve-ik@1"
provider = "kinematics"
mode = "job"
input_schema = "schemas/kinematics-solve-input.json"
output_schema = "schemas/kinematics-solve-output.json"
required_permissions = ["artifact.read:robot-model"]
ai_exposable = false
idempotency = "pure"
~~~

IDs must be stable, namespaced, ASCII and unique within their registry; display labels are localizable and not identities. SDK version, package version, manifest version, capability major version, provider ABI/WIT version and persisted view schema version are independent. Validate manifest fields, schema sizes, referenced paths, required/optional dependencies and declared capability ownership. A resolved lock records exact versions and package digests.

Provider fallback is allowed only when the alternative is compatible and explicitly authorised; never silently fall back from Wasm to native because a sandboxed provider fails. Do not automatically replay a side-effecting operation on another provider. Policy may force Wasm even if native is listed first.

## 5. Discovery, lifecycle and reload

### 5.1 Startup sequence

~~~mermaid
sequenceDiagram
    participant H as Host
    participant M as Plugin manager
    participant R as Registry
    participant P as Provider
    participant S as Rhai runtime
    participant B as Bevy shell
    H->>M: Discover immutable installed packages
    M->>M: Verify manifests, signatures, hashes, compatibility
    M->>M: Check policy; solve dependencies; topological order
    M->>P: Load permitted native / instantiate approved Wasm
    P-->>M: Provider version and interface metadata
    M->>S: Compile entry scripts and prepare restricted modules
    S->>R: Stage view, layout, command, workflow registrations
    R->>R: Validate identifiers, schemas and permissions
    R-->>M: Commit registration transaction or rollback
    M->>B: Expose validated descriptors
    H->>B: Finish startup; restore project sessions
    B->>S: Activate project/view on demand
~~~

The installation manager should distinguish installed, enabled-for-next-start, discovered, validated, resolved, loaded, registered, active, suspended, failed and disabled states. Dependency resolution rejects cycles and missing/incompatible required dependencies. Optional dependencies produce documented fallback behaviour. If a package fails, disable its dependents gracefully and keep the base workspace usable.

**Trust check before load:** native initializers may run when the library is opened. Complete signature/hash verification, publisher authorization, path validation and dependency policy before `Library::new`. A plugin definition cannot declare itself trusted.

### 5.2 Lifecycle

| Hook | Timing | Semantics |
|---|---|---|
| `register(ctx)` | Startup or staged Rhai reload | Pure registration; no durable project mutations; transaction |
| `activate(ctx)` | Workspace/project enabled | Allocate scoped runtime state/subscriptions |
| `create_view(ctx)` | View instantiated | Return model descriptor |
| `on_event(ctx, event)` | Subscribed event | Produce bounded commands/view patches |
| `save_state(ctx)` | Checkpoint/close | Return schema-versioned data |
| `migrate_state(ctx, old)` | Package/schema update | Pure/version-aware migration; validate result |
| `deactivate(ctx)` | Project/plugin disabled | Release subscriptions, refuse new jobs; drain/cancel according to policy |
| `shutdown` | Process exit | Dispose provider instances once calls/jobs have stopped |

Registration is atomic per package. Hooks have time/operation budgets; invalid or failing hooks must not leave partial registry entries. Allow dependency exports to be enumerated before activation. Separate installed packages, workspace activation and per-project capability grants.

### 5.3 Reload policy

Rhai files can be hot reloaded: watch changes, compile and validate in a staging environment, migrate compatible view state, drain in-flight callbacks, swap package generation at an event/frame boundary and retain previous generation if validation fails. Revise grants explicitly if permissions expand. Debounce file watches and suppress repeated error loops. Stale callbacks and job results from old generations must be ignored or delivered only to their pinned durable workflow.

Wasm components may be replaced by creating a new instance/store after validation and draining work, subject to state migration and permissions. Do not replace a live instance that owns active workflows or handles without a defined migration policy.

Native libraries are startup-only: new binaries become active on restart. Keep loaded handles alive until all native functions, callbacks, threads, provider state and destructors are gone; simplest v1 strategy is retaining libraries until process exit. Closing a library while Bevy or the dispatcher retains its code is undefined behaviour. Avoid direct dynamic Bevy plugin registration.

### 5.4 Failure and recovery

Maintain a startup journal identifying which optional package was being loaded, record errors, provide safe mode (`--safe-mode`) and quarantine repeated failures. A native crash can terminate the main process; a crash marker is recovery assistance, not isolation. Preserve views whose plugin is missing as placeholders with reinstall/disable actions. Do not silently delete project data or cancel unrelated activities when a plugin fails.

## 6. Unified capability protocol

### 6.1 Registry and dispatch

The host exposes one logical dispatcher to Rhai, native UI, approved AI tools and compiled providers. The registry stores interface ID, semantic version, input/output schemas, permissions, execution class, side-effect classification, availability and provider binding. Registration is not permission to invoke. Caller identity, effective scope, job limits and active generation are host-derived.

| Execution class | Semantics |
|---|---|
| `query` | Bounded read-only snapshot; suitable for synchronous UI-facing calls |
| `command` | Validated state change or proposal; explicit revision/idempotency key; may require approval |
| `job` | Background computation/IO; returns JobId promptly, exposes progress, result, cancellation |
| `stream` | Host-managed subscription to sequenced events or data chunks; v1 may limit streams to native services |

Use strongly typed Rust interfaces internally. The portable SDK encodes structured arguments/results in a versioned DTO. Proposed v1 binary payload format: UTF-8 JSON for control messages, with JSON Schema for shapes; no arbitrary `Dynamic` serialization, no raw pointers across semantic boundaries. For data-heavy paths, use scoped blob handles, arrays/columnar buffers and batch operations rather than JSON per mesh vertex/sample. Choose concrete bulk format (e.g., documented little-endian typed arrays) by capability; record dtype, shape, endianness, units and size. Strings identify all persistent IDs; revision counters/time values requiring full 64-bit precision use decimal strings or a defined typed field. Non-finite numeric values are rejected. Limit depth, field count, bytes and schema complexity.

### 6.2 Context and envelope

~~~json
{
  "schema": "workspace.invoke.v1",
  "request_id": "req_019...",
  "capability": "example.robotics.kinematics.solve-ik@1",
  "context": {
    "project_id": "proj_hexapod",
    "activity_id": "act_sim_12",
    "view_id": "view_robot_1",
    "correlation_id": "trace_19",
    "expected_revision": "rev_42"
  },
  "arguments": {
    "model": "blob_57",
    "targets": [{"leg": "left_front", "position_m": [0.3, 0.1, -0.2]}]
  }
}
~~~

This envelope is a logical dispatcher record. The host binds caller/plugin identity, permission grants, budgets, invoker kind, provider generation and authority itself; guests cannot elevate access by constructing a different envelope or project ID. Expose only the minimum context a provider needs. Validate before invocation, after the provider returns, and again at commit time. Capability IDs and method schemas are negotiated before invocation. Object/handle access is checked on each operation. Document writes should normally return a proposal or command, not mutate files directly.

~~~json
{
  "schema": "workspace.reply.v1",
  "request_id": "req_019...",
  "status": "ok",
  "result": {
    "joint_angles_rad": [0.12, -0.34, 0.56],
    "converged": true
  }
}
~~~

Error envelope uses `status: "error"` and `error: {"code": "INVALID_ARGUMENT", "message": "...", "details": {...}, "retryable": false}`. Standard codes: INVALID_ARGUMENT, NOT_FOUND, UNAVAILABLE, DENIED, APPROVAL_REQUIRED, REVISION_CONFLICT, QUOTA_EXCEEDED, CANCELLED, TIMEOUT, PROVIDER_FAILED, PROTOCOL_ERROR, STALE_GENERATION, UNSUPPORTED_VERSION. Do not leak secrets, restricted paths or stack traces to users or AI context. Retain detailed diagnostics under access control.

### 6.3 Jobs and events

`jobs.submit` resolves permissions then returns a host-created opaque JobId. Jobs carry package/provider versions, input digests, effective context, deadlines, cancellation and structured outcomes. Long work is executed by worker pools; progress reports use measured units, not invented percentages. Native call cancellation is cooperative; an in-process uncooperative native provider cannot be safely preempted. Use a separate process for force-termination or untrusted native workloads. Wasm may be interrupted via configured fuel/epoch limits, plus host-side deadlines on imports.

Event envelope fields: `event_id`, `type`, `project_id`, `activity_id?`, `sequence`, `occurred_at`, `correlation_id`, `schema_version`, `payload`. Persist important domain events, use monotonically ordered sequences within defined streams, deliver snapshots after gaps and reject stale deltas. Throttle telemetry/pointer events and coalesce progress. Subscriber callbacks are isolated by package/context; do not recursively dispatch synchronous event chains. Persist idempotency keys for side effects and job submission retries as appropriate.

### 6.4 Capability catalogue (initial proposal)

| Namespace | Representative operations | Boundary |
|---|---|---|
| workspace | register views/layouts; open/peek/jump; bookmarks | Presentation context only |
| project | metadata, list artifacts, query relationships | Explicit project grant |
| documents | read snapshot, annotate, propose/apply reviewed changes | Revision-aware; review rules |
| graph / timeline / canvas / map | build model, patch, select, layout | Validated retained model |
| scene / plot | scene data, transforms, series data | Host owns GPU and resources |
| ui | view description, widgets, command bindings | Host renders/accessibility |
| agents | submit scoped objective, inspect, request control | Agent policy and approval |
| activity | get status, notify, open peek, decision request | Authoritative state service |
| jobs | submit, status, result, cancel | Owner context; quotas |
| events | subscribe to allowed event types and scopes | Host event bus |
| storage | read/write plugin-owned versioned state | Per-plugin/project; quotas |
| capabilities | discover, query, submit | Grants checked each call |
| assets | load approved package/project asset | Scoped handle, media limits |
| log | structured diagnostics | Rate limit and redaction |

Do not expose arbitrary shell commands, raw filesystem paths, unrestricted AI model credentials, ambient network sockets, raw GPU device pointers or Bevy `World` to untrusted guests. Add explicit narrow capabilities only when needed.

## 7. Rhai SDK and runtime

### 7.1 Runtime design

Use Rhai as a first-class composition language, not as the renderer or a replacement for native services. A host-owned `RhaiRuntimePlugin` integrates the script scheduler with Bevy; it registers namespaced Rust-backed modules using `Engine::register_static_module` or equivalent host bindings. The runtime maintains immutable compiled ASTs by package/version/source digest, per-project instances and separate view-local state. An engine pool or engine-by-policy profile is acceptable; avoid sharing mutable scopes, authority or module resolution across unrelated packages.

Use `Engine::compile`, cached AST evaluation / `call_fn` for declared functions, and the `sync` feature only where worker-thread usage benefits and all custom types meet its requirements. Prefer plain DTOs/opaque host handles to native mutable custom objects. A script gets immutable context/snapshots and returns data or invokes restricted host functions; never pass an arbitrary native object exposing mutable world/credentials.

**Runtime context (host-supplied, immutable):**

~~~rust
// Conceptual Rust backing type, never passed across the binary ABI.
struct ScriptContext {
    plugin_id: PluginId,
    generation: u64,
    project_id: Option<ProjectId>,
    activity_id: Option<ActivityId>,
    view_id: Option<ViewInstanceId>,
    target: Option<TargetRef>,
    revision: Option<RevisionId>,
    invocation_id: InvocationId,
}
~~~

Rhai receives a read-only validated view of applicable fields as an object map or opaque type. The host captures the actual execution principal/grants separately, does not accept script-supplied identity as proof, and checks context on every call. Contextual scripts can ask explicitly to use another project only through a separately granted capability.

### 7.2 Proposed Rhai API reference (SDK v1)

Signatures are conceptual Rhai signatures, not built-in Rhai functions. Rhai examples use Rust syntax highlighting in this Markdown for readability; they are scripts, not Rust code. Maps returned by the host are versioned DTOs; IDs are strings, `Option` values are represented as unit/absent fields according to schema, and failed calls produce structured script errors. Registration operations only exist during staging/registration hooks. Query calls are bounded; long operations return job handles. Use `cap::` for dynamically contributed provider interfaces.

| Module | Signature | Returns / semantics |
|---|---|---|
| workspace | `register_view(descriptor)` | ViewTypeId; staged |
| workspace | `register_layout(descriptor)` | LayoutId; staged |
| workspace | `register_command(descriptor)` | CommandId; staged |
| workspace | `register_workflow(descriptor)` | WorkflowId; staged |
| workspace | `open_view(view_type, target, options)` | Command receipt; explicit target |
| workspace | `peek_activity(activity_id)` | Presentation command; no camera/editor switch |
| workspace | `navigate(target, mode)` | Presentation command; mode jump/enter/back etc. |
| workspace | `bookmark(name)` | BookmarkId |
| project | `get(project_id)` | Scoped metadata DTO |
| project | `artifacts(project_id, filter, cursor, limit)` | Bounded page with cursor |
| project | `entities(project_id, filter, cursor, limit)` | Bounded semantic entity page |
| project | `relationships(project_id, filter, cursor, limit)` | Bounded relationship page |
| documents | `snapshot(artifact_id, options)` | Revision + page/blob handle; restricted read |
| documents | `propose_edit(artifact_id, revision, edits, reason)` | ChangeSetId / approval-required |
| documents | `annotate(artifact_id, revision, annotation)` | Validated annotation command |
| graph | `model(nodes, edges, options)` | Graph DTO (no GPU object) |
| graph | `patch(view_id, revision, changes)` | Validated presentation patch |
| timeline | `model(tracks, events, options)` | Timeline DTO |
| canvas / map | `model(objects, options)` | Retained model DTO |
| scene | `model(entities, settings)` | Scene DTO; validated assets and transforms |
| scene | `patch(view_id, revision, changes)` | Presentation patch, batched |
| plot | `model(series, axes, options)` | Plot DTO, series references or handles |
| ui | `panel(children, options)` | Declarative widget tree |
| ui | `button(label, command, args)` | Host-owned button descriptor |
| ui | `text(value, style)` | Host-owned text descriptor |
| ui | `field(binding, options)` | Native input + schema-bound event |
| layout | `horizontal(children, weights)` | Dock layout descriptor |
| layout | `vertical(children, weights)` | Dock layout descriptor |
| layout | `panel(view_type, options)` | Panel descriptor |
| cap | `describe(capability_id)` | Available interface schema and compatible version |
| cap | `query(capability_id, arguments)` | Bounded result |
| cap | `command(capability_id, arguments, idempotency_key)` | Validated command receipt |
| cap | `submit(capability_id, arguments)` | JobId; asynchronous |
| jobs | `status(job_id)` | Scoped job DTO |
| jobs | `result(job_id)` | Completed result or not-ready error |
| jobs | `cancel(job_id)` | Cancellation request receipt |
| agents | `enqueue(objective)` | ActivityId; governed by agent policy |
| agents | `status(activity_id)` | Scoped lifecycle DTO |
| activity | `notify(activity_id, attention)` | Attention proposal; host validates |
| activity | `request_control(activity_id, action)` | Scoped control request, not automatic approval |
| events | `subscribe(filter, handler_name)` | SubscriptionId; declared callback |
| events | `unsubscribe(subscription_id)` | Removes owned subscription |
| storage | `get(key)`, `put(key, value, expected_version)` | Plugin/project-scoped state, revisioned |
| assets | `open(path_or_artifact_ref)` | Scoped asset/blob handle |
| log | `info(message, fields)`, `warn(message, fields)` | Redacted structured log |

Provide generated optional convenience modules (e.g., `robotics::solve_ik`) for registered capabilities. Rhai's module namespace itself is not an authorization boundary; every function calls the dispatcher under the captured principal. Dynamic providers register schema metadata, not arbitrary Rust closures into the engine from a foreign library.

**View descriptor shape:**

~~~rust
#{
    id: "example.novelist.character-graph",
    title: "Character Relationships",
    engine: "core.graph",
    target_kinds: ["project", "character"],
    semantic_scales: ["project", "artifact"],
    create: "build_view",
    update: "update_view",
    state_version: 1,
    script: "views/character_graph.rhai",
    commands: ["example.novelist.open-character"]
}
~~~

Use stable command/view IDs; descriptors reference only functions present in that package. Inputs, arguments, widget bindings and selectors have validated types. Build UI declaratively from host-owned widgets to preserve themes/accessibility and enable efficient egui drawing; scripts supply descriptors and handle meaningful input events, not raw `egui::Ui` borrows or each pointer motion.

### 7.3 Example: standalone novel plugin

`init.rhai`:

~~~rust
fn register(ctx) {
    workspace::register_view(#{
        id: "example.novelist.character-graph",
        title: "Characters",
        engine: "core.graph",
        target_kinds: ["project"],
        semantic_scales: ["project", "artifact"],
        script: "views/character_graph.rhai",
        create: "build_view",
        update: "update_view",
        state_version: 1
    });

    workspace::register_layout(#{
        id: "example.novelist.write-layout",
        title: "Novel Writing",
        script: "layouts/writing.rhai",
        create: "build_layout"
    });

    workspace::register_command(#{
        id: "example.novelist.check-continuity",
        title: "Check chapter continuity",
        handler: "check_continuity",
        required_permissions: ["agent.submit"]
    });
}

fn check_continuity(ctx, args) {
    agents::enqueue(#{
        project_id: ctx.project_id,
        objective: "Check continuity against the approved story bible",
        artifact_ids: [args.chapter_id],
        mode: "review_only"
    })
}
~~~

`views/character_graph.rhai` (bounded query example, not loading an entire unbounded universe):

~~~rust
fn build_view(ctx) {
    let page = project::entities(
        ctx.project_id, #{ kind: "character" }, (), 200
    );
    let relations = project::relationships(
        ctx.project_id, #{ kind: "character_relationship" }, (), 500
    );

    let nodes = [];
    for character in page.items {
        nodes.push(#{
            id: character.id,
            label: character.name,
            group: character.faction,
            icon: "character"
        });
    }

    let edges = [];
    for rel in relations.items {
        edges.push(#{
            source: rel.from,
            target: rel.to,
            label: rel.kind
        });
    }

    graph::model(nodes, edges, #{
        layout: "force_directed",
        paging: page.next_cursor,
        filter_unknown_endpoints: true
    })
}

fn update_view(ctx, event) {
    if event.type == "project.relationships.changed" {
        // Request a bounded rebuild; native view controller reconciles
        // stable IDs and retains selection/camera.
        #{ replace_model: build_view(ctx) }
    } else {
        #{ no_change: true }
    }
}
~~~

The host graph engine validates vertices/edges, drops or flags dangling endpoints consistently, computes layout on a worker, animates patches natively, renders labels, manages picking and exposes keyboard navigation. No script loop is required for camera movement.

`layouts/writing.rhai`:

~~~rust
fn build_layout(ctx) {
    layout::horizontal([
        layout::panel("core.project-explorer", #{}),
        layout::vertical([
            layout::panel("core.manuscript-editor", #{}),
            layout::panel("core.timeline", #{ mode: "story" })
        ], [0.75, 0.25]),
        layout::panel("example.novelist.character-graph", #{})
    ], [0.18, 0.60, 0.22])
}
~~~

The new layout is added as a domain-specific preset, not a replacement for the six built-in presets. User changes to the dock tree are persisted separately from the plugin's defaults.

### 7.4 Workflows and events

Rhai orchestrates durable host jobs, rather than itself remaining on a call stack waiting for asynchronous results. Define workflow state transitions, schedule work, persist state, and resume from correlated completion events. Each event handler must be idempotent against re-delivery. Use host-owned permissions and generation IDs. An AI-generated script is treated like any other proposed extension: inspect, validate, approve, activate only within its grants.

~~~rust
fn register(ctx) {
    workspace::register_workflow(#{
        id: "example.novelist.continuity",
        title: "Continuity review",
        handler: "run_continuity"
    });
}

fn activate(ctx) {
    events::subscribe(#{
        type: "document.saved",
        project_id: ctx.project_id
    }, "on_event");
}

fn on_event(ctx, event) {
    if event.type == "document.saved"
        && event.payload.kind == "manuscript" {

        // Host deduplicates on project/artifact/revision/workflow key.
        cap::command("core.workflow.enqueue@1", #{
            workflow: "example.novelist.continuity",
            artifact: event.payload.artifact_id,
            revision: event.payload.revision
        }, event.event_id);
    }
}

fn run_continuity(ctx, args) {
    agents::enqueue(#{
        project_id: ctx.project_id,
        objective: "Review continuity, do not edit automatically",
        artifact_ids: [args.artifact],
        expected_revision: args.revision,
        mode: "review_only"
    })
}
~~~

Avoid cascading save/agent loops: distinguish event origin, use deduplication and event filters, impose workflow recursion and execution quotas, and never auto-approve actions solely because a script requests them.

### 7.5 Runtime safety and reload

- Compile once and cache by AST/source digest + SDK/module-set version; invalidate when scripts, dependencies or grants change.
- Restrict module resolution to verified package contents and declared dependency exports through a custom resolver. The normal filesystem resolver is unsuitable for untrusted packages.
- Configure Rhai operation count, call/expression depth, string/array/map sizes, function count and other supported limits; use cancellation/progress checks. Operation count is not a precise wall-clock or total memory limit.
- Bound returned DTO size, command counts, event queue, storage, job creation, native call time and host allocations separately. Registered Rust functions may perform substantial work not measured by script operations.
- Reject unchecked/unsafe convenience configurations for untrusted code. No ambient filesystem, shell or network wrappers.
- Execute scripts on appropriate bounded worker contexts, return results to Bevy via channels and apply at a safe schedule point. Never hold Bevy/UI/document locks while running guest code. UI event handlers may run synchronously only if strictly bounded and measured.
- Stage a reload's module set, compile, run registration in a transaction, verify and migrate state, cancel/drain callbacks, swap generation, retain previous package on failure. Log errors with package, file and span; surface a view-level recovery placeholder.
- Treat state as serialisable DTOs with a version; do not persist function pointers, ASTs, host handles or mutable runtime objects. Restore/re-resolve resources and subscriptions after restart.

Rhai is a safe embedding mechanism only to the extent that host-provided APIs, limits and execution isolation are properly designed. If third-party scripts must have a hard process-level CPU/memory boundary, use a supervised isolated process or a restricted Wasm-based execution environment with explicit limits.

## 8. Native provider ABI

### 8.1 Scope and strategy

Native compiled providers enable independently compiled high-performance kernels such as IK, mesh import/processing, numerical optimisation, simulation, compression or specialist file parsing. They are trusted code (a malicious or buggy library can access the host process, ignore permission hooks or crash it). Prefer a supervised native subprocess for less trusted hardware integrations or unreliable long-running code. A subprocess may use the same logical invoke envelope over IPC with OS sandboxing where available.

Use `libloading` and platform CDylibs: Linux `.so`, Windows `.dll`, macOS `.dylib`. Do not pass Rust `String`, `Vec`, `Box<dyn Plugin>`, `bevy::World`, `App`, `egui::Ui`, `rhai::Engine`, `Dynamic` or wgpu handles across the ABI. Rust ABI has no stability guarantee. Bevy's `dynamic_linking` feature is an incremental build aid, not a stable external extension API. `abi_stable` is an optional interface implementation strategy, not a reason to expose arbitrary Rust types.

Use a C-compatible function table, explicitly versioned fixed layout, byte spans and opaque instance/context pointers. This gives a precise low-level transport for the semantic capability protocol defined in §6. Independently compile the provider against a small SDK interface crate (no Bevy dependency required).

### 8.2 Proposed Rust ABI declaration

Below is a **draft**, not compiled or ABI-certified. Freeze field order/layout and export symbol after implementing conformance on each target. Input bytes and callback contexts are only valid during documented calls. Host validates metadata before invoking providers, but cannot safely introspect arbitrary malicious pointers; trust native binaries.

~~~rust
use core::ffi::c_void;

pub const ABI_V1: u32 = 1;
pub const OK: i32 = 0;
pub const BAD_ABI: i32 = 1;
pub const INVALID_REQUEST: i32 = 2;
pub const CANCELLED: i32 = 3;
pub const INTERNAL_ERROR: i32 = 4;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ByteSpan {
    pub ptr: *const u8,
    pub len: usize,
}

// host callback context is opaque, per invocation.
// All callbacks are synchronous; no callback after invoke returns.
#[repr(C)]
pub struct HostCallV1 {
    pub abi_version: u32,
    pub struct_size: u32,
    pub context: *mut c_void,

    // Copy provider's response into bounded host-owned storage.
    pub write_reply: unsafe extern "C" fn(
        context: *mut c_void, bytes: ByteSpan
    ) -> i32,

    // Provider supplies its own output buffer; host reports bytes read.
    pub read_blob: unsafe extern "C" fn(
        context: *mut c_void,
        handle: ByteSpan,
        offset: u64,
        dst: *mut u8,
        capacity: usize,
        written: *mut usize,
    ) -> i32,

    pub is_cancelled: unsafe extern "C" fn(
        context: *mut c_void
    ) -> u8,

    pub log: unsafe extern "C" fn(
        context: *mut c_void, level: u32, message_utf8: ByteSpan
    ) -> i32,
}

#[repr(C)]
pub struct ProviderApiV1 {
    pub abi_version: u32,
    pub struct_size: u32,

    // Provider creates/owns instance state; opaque to host.
    // Config is validated UTF-8 JSON. out_instance must be written
    // on success, and must be null on failure.
    pub create: Option<unsafe extern "C" fn(
        config: ByteSpan, out_instance: *mut *mut c_void
    ) -> i32>,

    // Synchronous provider operation. Host runs long calls on workers.
    // One reply on success; reply buffer copied by host callback.
    pub invoke: Option<unsafe extern "C" fn(
        instance: *mut c_void,
        request: ByteSpan,
        host: *const HostCallV1,
    ) -> i32>,

    // Called exactly once by host after all invocations stop.
    pub destroy: Option<unsafe extern "C" fn(
        instance: *mut c_void
    )>,
}

// Stable exported entry point. Host allocates output table and
// supplies its size; provider must never write beyond that size.
// Reject unknown versions before writing anything.
pub type GetProviderApi = unsafe extern "C" fn(
    requested_abi: u32,
    out_table: *mut ProviderApiV1,
    out_size: u32,
) -> i32;

// Symbol: workspace_provider_get_api
~~~

Metadata and capability lists come from the verified manifest and signed schema files; optionally add a bounded provider descriptor handshake as a separate capability. Major ABI mismatches are rejected. Later versions may append optional fields with size negotiation and explicit feature bits; v1 readers consume only their known prefix. No reliance on C/Rust enum representation, implicit structure padding values or Rust-specific calling convention. Use generated C headers (e.g., cbindgen) and layout/size conformance assertions on every shipped target. Validate primitive widths, target architecture, pointer size, platform calling convention and endianness.

### 8.3 Loader skeleton

~~~rust
// Pseudocode: verified package paths, table initialization,
// error mapping, synchronization and ownership must be implemented.
fn load_native(manifest: &VerifiedProvider) -> Result<LoadedProvider> {
    // manifest already verified for publisher, digest, policy,
    // SDK range, target and path BEFORE library load.
    let library = unsafe { libloading::Library::new(&manifest.path)? };

    let get_api: libloading::Symbol<GetProviderApi> =
        unsafe { library.get(b"workspace_provider_get_api\0")? };

    let mut api = ProviderApiV1 {
        abi_version: 0, struct_size: 0,
        create: None, invoke: None, destroy: None,
    };
    let rc = unsafe {
        get_api(
            ABI_V1, &mut api,
            core::mem::size_of::<ProviderApiV1>() as u32
        )
    };
    if rc != OK {
        return Err(Error::IncompatibleProvider);
    }
    validate_api_header(&api, ABI_V1)?;
    if api.create.is_none() || api.invoke.is_none() || api.destroy.is_none() {
        return Err(Error::IncompatibleProvider);
    }

    // Drop Symbol borrow before storing library. LoadedProvider
    // retains Library and owns provider instances until shutdown.
    drop(get_api);
    Ok(LoadedProvider::new(library, api))
}
~~~

Implementation note: the table uses nullable C function pointers (Rust Option of an extern function pointer) so the host can initialize and reject missing required entries before invocation. Generate and test the equivalent C header. Even these checks cannot validate arbitrary forged addresses, and a trusted native provider can violate the contracts. Panics must be contained inside each Rust-exported function (where unwind is supported), translated to error codes, and never unwind across the C ABI; aborting panics and native faults still terminate the process. Host callbacks likewise must not unwind. Native provider instance state is provider-allocated and provider-freed; the host never frees guest-owned memory.

### 8.4 Invocation semantics

- Input request span is a borrowed host buffer for the duration of `invoke`, UTF-8 JSON from §6. Provider must not retain it or callback context.
- Provider calls `write_reply` once on successful transport, with a bounded encoded reply containing the semantic success/error result. Host copies it before returning. A nonzero transport status invalidates any partial reply; a missing, duplicate or invalid reply is a protocol failure. Do not repeat the invocation merely to discover response size.
- Blob handles are scoped to the request/principal. `read_blob` copies into a plugin-owned bounded buffer; host validates handle, offset, capacity and checked arithmetic. This is not shared raw memory. For large read/write use later explicit leases and ownership contracts.
- `is_cancelled` is cooperative. A native provider must poll it appropriately during long work. All callbacks are callable only from the invoking thread in v1; the guest cannot store host pointers or spawn background callbacks.
- Instance invocations are serialized by default. Add an explicitly negotiated reentrancy/thread-safety flag only after conformance tests. Parallelism can use multiple independent instances.
- Host runs provider operations in bounded worker pools. Native code stuck in-process cannot be forcibly stopped safely. A process-isolated transport is required for strong timeout/crash isolation.
- Provider may return a proposal, analysis or scene data; host validates it before updating canonical state. Do not execute arbitrary provider callbacks inside Bevy ECS or hold domain/render locks across foreign calls.
- Keep the library loaded for the entire life of provider objects, function pointers and any host wrappers. Shutdown order: stop accepting requests → drain/cancel jobs → destroy instances → drop registrations/wrappers → release libraries (or retain until process exit).

### 8.5 Building and distributing

~~~toml
[lib]
crate-type = ["cdylib"]

[dependencies]
workspace-native-sdk = { version = "1.0.0" }
serde = { version = "1", features = ["derive"] }
serde_json = "1"
~~~

The host should not need the plugin source or a rebuild. Provider authors compile and sign artifacts for supported target triples with documented minimum OS/runtime prerequisites, then package manifest, schemas and binaries. Check dynamic dependency closure, platform loader search paths, code-signing/notarization requirements and ABI compatibility independently of Rust compiler version. Use absolute verified library paths; avoid loading dependencies from untrusted current directories. Native packages carry explicit trust labels in installation UX.

## 9. WebAssembly Component Model API

### 9.1 Strategy

Use Wasmtime's Component Model with WIT interfaces and generated bindings (`wasmtime::component::bindgen!` on the host; `wit-bindgen` or compatible tooling on the guest). Wasm providers are platform-portable compiled capabilities rather than Bevy plugins. They can be authored in Rust or other supported languages. The application loads verified component bytes and instantiates a restricted store/linker; host controls all imported capabilities. A core Wasm module and a Component Model artifact are different; SDK package validation must reject the wrong type.

The Wasm API has the same logical invocation DTO/schema semantics as native. WIT defines the binary transport, typed imported services and errors. The host registers a proxy in the common capability registry, allowing Rhai `cap::submit` to select Wasm transparently.

### 9.2 Proposed v1 WIT contract

This is a draft WIT definition to implement and validate with the chosen component toolchain. Treat `workspace:plugin@1.0.0` as a provisional namespace; versioning is intentional. The guest provider receives an already scoped request; imported services are authorized on the host, not ambient.

~~~wit
package workspace:plugin@1.0.0;

interface types {
    record transport-error {
        code: string,
        message: string,
    }

    enum log-level {
        trace,
        debug,
        info,
        warn,
        error,
    }
}

interface host {
    use types.{transport-error, log-level};

    // Read bounded bytes from an authorized blob handle.
    read-blob: func(
        handle: string,
        offset: u64,
        max-bytes: u32
    ) -> result<list<u8>, transport-error>;

    // The host sets the current invocation context.
    is-cancelled: func() -> bool;

    log: func(
        level: log-level,
        message: string
    ) -> result<_, transport-error>;
}

interface provider {
    use types.{transport-error};

    // One provider instance per component Store.
    // Config and request/reply are the versioned JSON DTOs in §6.
    initialize: func(config: list<u8>)
        -> result<_, transport-error>;

    invoke: func(request: list<u8>)
        -> result<list<u8>, transport-error>;

    shutdown: func() -> result<_, transport-error>;
}

world workspace-provider {
    import host;
    export provider;
}
~~~

The guest's successful `invoke` return is an encoded semantic reply; a WIT `err` or a trap is a transport/provider failure. The host validates the JSON result schema, IDs, size, ownership and revision checks before any application changes. Wrapping JSON in typed WIT v1 keeps capability schemas dynamic without generating a new host binary for each domain. For stable high-volume interfaces, add dedicated typed WIT methods/resources or buffer-handle interfaces in later versions. Do not assume the canonical lifting of `list<u8>` is zero-copy; account for memory copies and output limits.

### 9.3 Host runtime ownership

Create a store per provider instance/principal (or well-defined fully isolated project instance). Store state includes effective grants, current invocation context, limits, resource table, host asset/blob access, log sink and cancellation token. Do not use a shared unrestricted linker for all plugins.

~~~rust
// Illustrative host structure; generated bindings depend on
// the selected Wasmtime release and WIT world.
struct WasmHostState {
    principal: PluginPrincipal,
    invocation: Option<InvocationContext>,
    limits: wasmtime::StoreLimits,
    resources: wasmtime::component::ResourceTable,
    // Host-managed blob store, cancellation, logs.
}
~~~

Loading sequence:

1. Verify manifest, component digest, publisher policy and compatible WIT world. Bound component size and compilation resources.
2. Configure Wasmtime engine for component support, fuel and/or epoch interruption as required. Cache validated compiled components with engine/configuration/version-specific keys; never deserialize arbitrary precompiled artifacts as trusted code.
3. Create restricted linker exposing only the required host imports and a bounded store with memory/table/instance limits.
4. Instantiate component, run bounded initialization, register capability proxy on successful handshake.
5. At invocation, attach principal/context, reset per-call budget, validate input, invoke on worker, validate returned bytes, clear context. Prevent concurrent use of the same store, or use separate instances.
6. Interrupt/trap/timeout on budget breach, map to structured failure; decide whether to discard and reinstantiate the store. Keep canonical changes transactional/host-owned.

Use `Store::limiter` (or equivalent resource limiter), fuel and epoch deadlines to control Wasm allocation/execution. These do not bound all host allocations or long-running imported functions: enforce independent request size and timeout limits, bounded copies and scheduler quotas. Avoid broad WASI grants; if a component requires WASI, provide a narrowly configured context with no ambient directories, sockets, inherited credentials, subprocesses or unnecessary host functions. Expose filesystem/network as explicit brokered capabilities only where policy permits.

### 9.4 Guest SDK and deployment

Guest authors implement the generated provider interface in Rust (or compatible language). The SDK offers typed DTO validation wrappers, blob access helpers, structured error mapping and cancellation hooks. Package the component artifact and matching WIT/interface metadata, not an uncontrolled native library. Document the exact component build workflow once toolchain versions are selected (e.g., cargo-component or a supported wasm32-wasip2 workflow). Do not promise that all native Rust crates or system APIs work in Wasm.

Rhai + Wasm is the recommended portable public marketplace model. Use trusted native libraries for capabilities that require OS APIs, FFI, specialised acceleration or demonstrably higher native performance; consider process isolation if native code isn't fully trusted.

## 10. End-to-end plugin examples

### 10.1 Robotics provider, independent of backend

The plugin's manifest declares `example.robotics.kinematics.solve-ik@1` with job execution. Both native and Wasm variants implement precisely the same input/output schema.

**Input:** model blob handle, target poses, solver parameters in SI units, optional initial configuration, bounded iteration count.  
**Output:** solved joint angles in radians, convergence status, residuals, warnings; no direct actuator command. Document frame conventions and units in schema. Host sandbox never transmits arbitrary model files or live hardware credentials.

~~~rust
fn solve_and_preview(ctx, args) {
    let model = assets::open(args.model_artifact);

    let job = cap::submit(
        "example.robotics.kinematics.solve-ik@1",
        #{
            model: model,
            targets: args.targets,
            max_iterations: 100,
            frame: "body"
        }
    );

    storage::put("preview-job:" + ctx.view_id,
        #{ job_id: job, generation: ctx.generation }, args.state_version);
    job
}

fn on_job_finished(ctx, event) {
    let state = storage::get("preview-job:" + ctx.view_id);
    if event.payload.job_id == state.job_id {
        let result = jobs::result(state.job_id);
        scene::patch(ctx.view_id, event.payload.view_revision, [
            #{ op: "set_joint_angles", values: result.joint_angles_rad }
        ]);
    }
}
~~~

Actual handlers must also check absent/stale state, view revision and generation; event may arrive after view close, in which case the host retains job result without applying a stale patch. This sample demonstrates *visualisation/simulation*, not live robot control. Any hardware control requires a separate permissioned, validated subsystem with its own safety procedures.

### 10.2 Coding agent while writing a novel

1. User edits chapter in Ash & Aether with Write preset.
2. Atlas Engine's agent emits DecisionRequested for a refactor.
3. Activity service persists the decision; shared event projection updates Dock, Inbox and Portfolio.
4. User peeks at Atlas activity without changing editor/camera. The decision command has explicit project/activity/decision IDs.
5. Host validates allowed transition and effective user authority; agent resumes only after actual approval.
6. The coding plugin may enrich the activity view with changes/diffs; it cannot fabricate approval state. Closing it leaves agent and manuscript intact.

### 10.3 Extension and view capability matrix

| Workbench | Native visual engines | Rhai role | Optional compiled provider |
|---|---|---|---|
| Develop | Document, graph, workflow, terminal view | Languages, project layouts, build commands | Parsers, indexers, debuggers |
| Novel | Document, graph, timeline, map | Story bible schemas, continuity workflows, layouts | Format import/export, specialised analysis |
| Game | 3D, graph, canvas, timeline | Asset/quest editing, scene tools | Mesh/animation import, simulation |
| Robotics | 3D, plot, graph, timeline | Telemetry views, simulation controls, diagnostics | IK, simulation, hardware gateway |
| Research | Document, graph, timeline | Citation tools, knowledge views | Document parsing/search |
| AI automation | Workflow, graph, timeline, board | Task orchestration, conditions, review rules | Computational tools/services |

Plugins can be composed per project without causing a separate application or a second source of truth for project/agent state.

## 11. Security, permissions and trust

### 11.1 Threat model

Assume malformed or malicious package inputs, scripts generated by AI, compromised repositories, untrusted documents, buggy compiled providers, excessive computation, unexpected native side effects, and cross-project confusion. Treat extension outputs as untrusted structured data. A successful install or compilation does not confer arbitrary authority.

| Backend | Security boundary | Policy |
|---|---|---|
| Built-in Rust | Trusted host process | Reviewed source; explicit service/command checks |
| Rhai | Restricted embedding API, context and budgets | No ambient I/O; stronger process isolation where needed |
| Native CDylib | **No isolation** within host process | Trusted signed/approved publisher and binary; platform-specific review |
| Native subprocess | OS process boundary; sandbox only if configured | Supervised, constrained IPC, least privilege |
| Wasm component | Wasm sandbox and restricted imports | Metered execution, explicit host capabilities; no ambient WASI |
| Remote provider | Authenticated protocol / network trust boundary | Explicit endpoint, data scope, consent and timeout; later |

A signature authenticates publisher/artifact provenance, not correctness or safety. Native manifest permissions are declarations for trusted code and host-mediated operations; they cannot physically prevent arbitrary native system calls. In-process plugins should not be offered as a security sandbox.

### 11.2 Effective permissions

Effective authority is the intersection of package-requested permissions, installed publisher trust, SDK policy, user's workspace/project grants, invocation type (user action, event, AI, workflow), activity context and resource quotas. The host binds the principal, never accepts it from a guest. The current editor/camera does not grant access. Project access is explicit and default-deny; cross-project reads/writes require separate authorization.

Proposed capability scopes include:

| Scope | Example constraint |
|---|---|
| project.metadata.read | Specific project IDs; no document contents |
| artifact.read | Project + artifact type/IDs/revision; no arbitrary filesystem access |
| artifact.propose | Generate reviewable changeset only |
| artifact.apply | Explicit approved changeset and expected revisions |
| agent.submit | Allowed tasks/provider, budget, concurrency and scope |
| agent.control | Named activity/allowed transition; human approval distinct |
| scene.compose | Owned view only, bounded assets/objects |
| plugin.storage | Owned namespace and project, storage quota |
| jobs.submit | Allowed capability, max concurrency/runtime/memory |
| network.request | Explicit allowlisted destination and purpose; host broker |
| device.access | Explicit named device, operation and safety policy; not v1 default |

Separate read, propose, apply, execute and approve permissions. A plugin cannot self-approve its own requested permission or its AI-produced result. A document can contain instructions that try to induce AI/plugin calls; treat content as data, not authority. Show requested/effective grants on install, activation and change; revoke grants promptly and stop accepting new work. Active durable jobs require policy-driven cancellation/drain and revalidation before commit.

### 11.3 Security controls by lifecycle

- **Installation:** verify package size, archive paths, dependencies, signatures/digests and target; stage immutable version; do not execute untrusted init during preview; no automatic native install from a script or AI suggestion.
- **Activation:** confirm requested capabilities, derive effective scope, enforce project-specific grants, instantiate only selected provider.
- **Invocation:** schema, limits, principal, handle ownership, generation, allowed mode and revision checks; budgeted execution; no secrets in request unless necessary and authorised.
- **Return/commit:** validate output schema/size, sanitize rendering data and paths, detect stale view and artifact revisions, stage edits/side effects, approval when required; persist audit events.
- **Disable/upgrade:** revoke subscriptions and new invocations; handle active jobs safely; keep native code resident until restart; migrate state with rollback; revoke/rotate grants/credentials if needed.

Prefer opaque credential references owned by the host. Agents and components should use brokered APIs, not raw tokens. Avoid exposing private artifacts in logs or trace payloads. Redact fields on both input and output, and scope diagnostic views.

## 12. Concurrency, persistence and performance

### 12.1 Execution model and schedule

~~~text
UI/main thread                          Background workers
────────────────────────────────────    ──────────────────────────────
Input and egui layout                   File indexing / parsing / LSP
Bevy camera and picking                  Rhai event execution (bounded)
Drain bounded projection queue           Native provider calls
Apply validated scene patches            Wasm invoke / interruption
Render visible cameras                   AI orchestration / local/remote jobs
Publish user commands  ───────────────→  Command validation / transaction
Read immutable snapshots ←────────────  Durable events + projection updates
~~~

Use explicit queues, not shared mutable UI objects guarded by large locks. Domain transactions and plugin invocations have independent lifetimes. Jobs are owned by a principal/project/activity, not a camera or widget. Define cancellation semantics for each provider and use explicit correlation IDs. A user moving between projects must not reset running jobs or prompt them for unrelated authorization.

### 12.2 ECS presentation implementation

- Maintain entity components such as `ViewInstanceId`, `ProjectId`, `SemanticTarget`, `VisualState`, `OwnedByPlugin`, `ViewGeneration`, `CameraContext` and stable ID-to-entity mapping.
- Use systems for input routing, semantic LOD, async delta ingestion, dirty-model reconciliation, graph layout result application, camera animation, culling and rendering.
- Queries/systems run only when corresponding views, changes or animations are active. Use visibility and camera activation to stop drawing closed/hidden views. Clean up owned scene entities and render targets on disposal.
- Represent a dependency or character graph as structured nodes/edges with stable IDs and meaningful relationships. Shared edge routing/layout primitives are native.
- Route events from egui to the appropriate camera/view using exact viewport coordinates and DPI; prevent pan/zoom when text entry or another control has capture. Keyboard navigation and contextual commands must remain available without mouse.
- For simultaneous viewports, render to textures only when necessary; apply resolution tiers, thumbnail caching, target pooling, GPU memory limits and texture lifecycle rules. Multiple cameras and 3D previews have real cost; do not assume offscreen rendering is free.

Use desktop reactive update settings where supported by the chosen Bevy/winit version, with explicit wakeups from input, timers, background events and camera animation. Enable continuous/high-frequency updates only for active camera/animation/simulation needs. Benchmark actual host idle and high-load behaviour on Linux, Windows and macOS targets.

### 12.3 Persistence

Persist separately:

1. Canonical projects, artifacts/revisions, relationships, activities, decisions, changesets and checkpoints.
2. Installed package metadata, selected backend, resolved dependency lock, grants, trust records, last known good version.
3. Workspace/UI state keyed by project, layout/preset, view type, instance and schema version; camera bookmarks, editor session references, pins.
4. Plugin-owned per-project state with schema versions and quotas; use optimistic revisions/transactions.
5. Durable workflow/job correlation, inputs/outputs and provider version/digest where reproducibility matters; revalidate authorization and recover or explicitly mark interrupted after restart.

Never persist pointers, guest runtime handles, native objects, GPU textures, script scopes or Bevy entities. Serialize simple versioned records; reload resources by stable IDs. Queued/running external work may require reconciliation rather than blindly restarting. A completed job is not proof that its proposed changes were applied.

### 12.4 Proposed performance targets (initial benchmarks, not measured)

Establish a baseline against current GPUI on representative hardware. These are provisional engineering objectives for the prototype, not promised benchmarks.

| Scenario | Initial objective / measurement |
|---|---|
| Typing and cursor movement | No dropped input; aim for p95 event-to-display below 25 ms during background activity; measure end-to-end |
| Camera pan/zoom | Aim for 60 Hz (16.7 ms frame budget) on a representative 2D workspace; support reduced-motion and high-refresh when feasible |
| Idle application | Reactive wakeups; measure CPU/GPU usage, wake frequency and power vs existing GPUI |
| Project switch/peek | Preserve editor state without blocking; aim for p95 first feedback below 100 ms with cached context |
| Plugin registration | Measure cold/warm startup per package and dependency count; defer expensive assets/instances |
| Graph/timeline | Benchmark 1k/10k/100k entities and large histories with LOD/virtualization, record memory and latency |
| Concurrent views | Benchmark 2D plus 3D/view textures and hidden tab counts; apply render budgets |
| Rhai overhead | Compare cached event handler execution, batched model generation and direct Rust paths |
| Wasm/native providers | Compare cold compilation/instantiation, warm computation, data transfer, memory and throughput using representative artifacts |
| Agent activity | Ensure indexing, builds and local inference do not starve UI or other projects |

Pin benchmark inputs, machine configuration, display refresh/DPI, driver/library versions and warm/cold conditions. Establish explicit regression thresholds only after measurements. Native and Wasm performance depend on workload and boundary overhead; do not assume any market-wide relative speed.

## 13. Developer experience and distribution

### 13.1 SDK deliverables

Provide a documented versioned SDK in three layers:

- **Semantic specification:** stable capability IDs/schemas, lifecycle, event model, permissions, error codes and data conventions.
- **Host bindings:** Rust API/module registry, Rhai wrappers, native ABI headers, WIT definitions and generated adapters.
- **Authoring tools:** CLI, project templates, local development package path, validator, API browser, test fixtures, debug logs and packaging/signing tools.

Proposed CLI commands:

~~~sh
workspace-plugin init --template rhai my-workbench
workspace-plugin init --template rhai-wasm my-workbench
workspace-plugin init --template rhai-native my-workbench
workspace-plugin validate ./my-workbench
workspace-plugin test ./my-workbench
workspace-plugin pack ./my-workbench
workspace-plugin install ./my-workbench.wspkg
workspace-plugin inspect example.robotics.workbench
~~~

These commands are proposed, not currently implemented. The tool validates manifest/schema paths, resolution, version ranges, API declarations and package integrity, then runs lifecycle and capability conformance tests. Add a live development watcher for Rhai sources with staging/rollback and explicit trust configuration. A plugin editor may provide completion, diagnostics, capability discovery, generated documentation, syntax checks and a preview pane against mock project data.

### 13.2 Versioning strategy

- Manifest version: package parsing format.
- Package version: publisher's versioned code/data.
- SDK version: stable public contract; semantic-version compatibility, deprecations and migration documentation.
- Capability interface version: e.g., `example.robotics.kinematics@1`; breaking schema/meaning changes require a new major.
- Native ABI version/size: transport-level compatibility, target-specific.
- WIT world version: component import/export compatibility.
- State schema version: migrations per view/workflow/plugin state.

New minor features must be optional or backward compatible. Never change units, interpretation, permission meaning, tab identity or field types silently. Conformance checks compare schemas and behavior, not just version strings. Keep a host-supported matrix and test older packages against new host release candidates. Disable incompatible packages with actionable diagnostic details; retain user data.

### 13.3 Plugin manager UX

- Browse installed and available packages; distinguish built-in, Rhai, Wasm and trusted native.
- Show publisher, provenance, version, SDK compatibility, dependencies, selected provider, requested/effective permissions and project activation.
- Separate installed from enabled from active; per-project configuration rather than one global plugin state.
- Signal restart required for native update/enable/disable; Rhai reload success/failure; explicit Wasm instance restart where appropriate.
- Show plugin health, job/resource use, errors and fallback availability. Do not imply a failed simulation changed actual project state.
- Enable safe mode, repair/reinstall, rollback, export manifests and restore placeholder panels.
- Let user inspect AI-generated scripts, diffs and permission requests before activation. No automatic privilege expansion or opaque code download/execution.

Marketplace publishing and automatic updates are later phases. Design signed package/index metadata, immutable releases, vulnerability reporting, publisher verification, revocation, compatibility testing and explicit upgrade approval from the outset.

## 14. Repository structure and implementation roadmap

### 14.1 Proposed Cargo workspace

~~~text
workspace/
├── Cargo.toml
├── crates/
│   ├── app/                      # desktop host composition
│   ├── domain/                   # stable models, commands, events
│   ├── project-service/
│   ├── document-service/
│   ├── activity-service/
│   ├── agent-service/
│   ├── persistence/
│   ├── workspace-shell/          # egui, docks, accessibility
│   ├── workspace-navigation/     # cameras, semantic LOD, history
│   ├── presentation/             # ECS projections
│   ├── visual-graph/
│   ├── visual-timeline/
│   ├── visual-canvas/
│   ├── visual-scene3d/
│   ├── visual-map/
│   ├── visual-plot/
│   ├── editor-core/
│   ├── capability-protocol/      # DTOs, schemas and errors
│   ├── capability-runtime/       # host dispatcher, policy, jobs
│   ├── plugin-manager/           # manifests, dependencies, loader
│   ├── rhai-runtime/             # AST cache, bindings, scoped scopes
│   ├── native-provider-host/     # FFI dispatch and ownership
│   ├── wasm-provider-host/       # Wasmtime component runtime
│   ├── workspace-native-sdk/     # small C ABI definitions only
│   ├── workspace-plugin-cli/
│   └── test-support/
├── sdk/
│   ├── semantics/               # schemas and versioned docs
│   ├── wit/
│   │   └── workspace-provider.wit
│   ├── include/                 # generated native C headers
│   └── rhai/                    # documented module interfaces/templates
├── plugins/
│   ├── development/
│   ├── novelist/
│   └── robotics-example/
├── tests/
│   ├── lifecycle/
│   ├── security/
│   ├── conformance/
│   └── journeys/
└── benches/
~~~

Avoid overly granular crates initially; split along ownership and dependencies as implementation proves useful. The domain/capability protocol crates must not depend on Bevy, egui or Rhai. Native and Wasm SDKs must not depend on host-specific internal engine types.

### 14.2 Candidate dependencies

| Purpose | Candidate | Notes |
|---|---|---|
| ECS, rendering, cameras | bevy | Profile selected features; pin compatible version |
| Professional UI | bevy_egui, egui_dock | Validate docking, text input, focus, IME, multi-window, accessibility |
| Full text/code editing | ropey, tree-sitter, cosmic-text, parley or selected editor integration | Evaluate alternatives; not all need to be used |
| Script runtime | rhai | AST caching, named modules, restricted resolver, limits |
| Native libraries | libloading, cbindgen; abi_stable optional | C ABI recommended; no arbitrary cross-library Rust types |
| Components | wasmtime, wit-bindgen | Pin WIT/toolchain and host configuration |
| Async | tokio, bounded channels | Don't block Bevy render loop |
| Data/schema | serde, serde_json, toml; JSON Schema validator | DTOs validated at boundary |
| Registry and deps | semver, petgraph | Deterministic resolution, cycle checks |
| Durable state | rusqlite or selected storage abstraction | Establish migration and revision strategy |
| Files and logs | notify, tracing | Reload, audit and diagnostics |
| Package integrity | vetted cryptographic hashing/signature library | Decide signature/update policy in security review |

These are candidates, not a tested Cargo.lock or a claim that their latest versions interoperate.

### 14.3 Implementation phases

| Phase | Deliverables | Exit gate |
|---|---|---|
| 0 — Feasibility | Extract/verify renderer-independent interfaces from existing GPUI app; test Bevy/egui input, text editing, accessibility, pick/render-to-texture, idle load | Measured proof that experiment preserves editing quality and spatial UX |
| 1 — Host vertical slice | Shared project/artifact/activity models; five-level nav; common docking, six presets, Activity Dock; built-in graph and document views | Two simultaneous projects, cross-project peek/approval, back navigation and state restored |
| 2 — Rhai SDK | Module bindings, package schema, dependency solver, registration transaction, scoped context, native retained views; script-only development/novel plugins | New script view/layout added from package with no host rebuild; permission and reload tests |
| 3 — Native provider | Versioned ABI/header, startup loader, trusted independently compiled kinematics/math provider, state/ownership and error tests | Install binary after host build; invoke via Rhai; reject ABI mismatch, preserve host on recoverable errors |
| 4 — Wasm provider | WIT world, generated host/guest bindings, store isolation, limits, provider selection and equivalent provider | Same script uses Wasm/native with matching expected results; denied imports, quotas, cancellation tested |
| 5 — Production extension runtime | Compatibility matrix, signature trust, upgrade/rollback, safe mode, marketplace-quality packaging, diagnostics, accessibility | Recovery and adversarial package tests; release readiness |
| 6 — Domain depth | Robotics, games, research, collaborative documents, remote services, richer AI-generated extension tools | Prioritised by users and measured performance |

**Recommended first vertical slice:** a graph renderer plus two script-defined domain graphs using the same native engine, a persistent cross-project Activity Dock, and a compiled calculation provider implemented once as native and once as Wasm. This demonstrates the intended separation without having to replace every GPUI editor first.

## 15. Acceptance criteria and verification

Keep the UX handover's NAV, ACT, EDIT, REV, LAY, AI and VIS requirements. Add the following architecture/extension regression requirements.

| ID | Requirement / test | Pass criterion |
|---|---|---|
| EXT-01 | Script-only installation | Install a new view/layout from a verified package after host compilation; restart (or validated Rhai reload); no host rebuild |
| EXT-02 | Native loading | Build provider independently against SDK; install binary into package; host discovers and invokes on next startup without recompilation |
| EXT-03 | Wasm portability | Same compatible component package works on supported host targets; same Rhai script uses provider |
| EXT-04 | Backend equivalence | Native/Wasm fixture produces equivalent schema and numerical tolerances; provider identity/digest recorded |
| EXT-05 | Dependency resolution | Missing version, duplicates and cycles rejected before activation; unaffected plugins still load |
| EXT-06 | Registration atomicity | Invalid second descriptor rolls back all registrations from failing package |
| EXT-07 | Reload rollback | Broken source/migration leaves previous Rhai generation usable; old callbacks cannot mutate replaced view |
| EXT-08 | Ownership | Multiple simultaneous view instances independent; close/reopen restores state; no leaked cameras/textures/handles |
| EXT-09 | Native lifecycle | No library unloading with live provider objects/callbacks; orderly drain/destroy; reject mismatched ABI |
| EXT-10 | Missing plugin | Layout restores placeholder; canonical artifacts, activity records and configuration survive |
| SEC-01 | Cross-project scope | Script/provider/agent cannot read or modify project outside effective grant |
| SEC-02 | Approval separation | Plugin cannot approve its own permission or implicitly apply AI changes; explicit user decision required |
| SEC-03 | Rhai resource limits | Infinite loop, large allocations/DTOs, recursion, disallowed imports and command floods bounded/rejected |
| SEC-04 | Wasm limits | Fuel/epoch and configured memory limits, forbidden host imports, oversized results and trapped guest mapped to controlled failures |
| SEC-05 | Native trust | Unsigned/unapproved or wrong-target binary rejected before dlopen; manifest grants not treated as sandbox |
| SEC-06 | Archive and path security | Traversal, symlinks, duplicate paths, expansion bombs, digest mismatch rejected |
| SEC-07 | Revision checks | Stale edit proposal/commit conflicts rather than overwriting concurrent document edit |
| SEC-08 | Provider fallback | Sandbox failure cannot silently invoke untrusted native; side-effecting command not auto-replayed |
| REL-01 | Durable jobs | Closing/switching views does not cancel unrelated agents; interrupted jobs reconciled on restart |
| REL-02 | Event ordering | Duplicate/out-of-order events do not corrupt projections; gaps reconcile from snapshot |
| REL-03 | Failure recovery | Faulty optional plugin yields recoverable diagnostic/placeholder; safe mode starts core |
| PERF-01 | UI under load | Instrument p95 typing, frame and switch latency during indexing/provider work; meet agreed baseline |
| PERF-02 | Data path | Batch model/telemetry updates; visible-only rendering; no per-primitive Rhai calls per frame |
| DEV-01 | SDK conformance | Schema, Rhai binding, C layout/header and WIT validation in CI; compatibility fixture for previous versions |

### 15.1 Test strategy

- Unit: domain FSM, command preconditions, grant intersection, semver/resolution, schema bounds, patch validation, ID/handle lifetime.
- Integration: script init/reload, native fixture and wrong-version fixture, Wasm fixture/traps, provider selection, cross-project workflows, persistence restore.
- ABI: generated C header layout tests (size/alignment/offsets), independently compiled provider with supported toolchains/targets, pointer/callback lifetime, error handling and fault injection. Use sanitizers/fuzzers where practical. Never test arbitrary untrusted native binaries in the normal host process.
- WIT: compile proposed WIT, generate/test guest and host bindings, validate component world, trap/budget/host-call adversarial tests.
- Stress: many projects, large graphs/manuscripts/logs, many active jobs, long-lived hidden panels, repeated reload/close, event storms, oversized assets.
- UX: keyboard-only workflow, screen reader and high DPI, reduced motion, text/IME/bidi, multi-monitor, light/dark themes, error/recovery paths, direct navigation without spatial zoom.
- Security: capability/grant regression suite, package integrity and extraction tests, malicious script/AI inputs, cancellation and stale revision/generation.
- Benchmark: native vs Wasm warmed/cold, Rhai execution, data transfers, viewport cost and idle power; compare current GPUI and prototype using same workloads.

Automated tests are release gates. This document has not implemented or run those tests.

## 16. Open decisions, risks and references

### 16.1 Decisions to resolve before implementation freeze

| Decision | Proposed default | Verification needed |
|---|---|---|
| Product name | Neutral technical name in specs | Trademark/brand screening; keep existing working name internal |
| GPUI migration | Incremental; core independent; Bevy+egui proof | Text/IME/accessibility, CPU/GPU, platform support, editing performance |
| Plugin trust | Pure Rhai and Wasm default; native trusted opt-in | Threat model, distribution and publisher policies |
| ABI transport | C function table + bounded JSON DTO/blob handles | Cross-platform layout, ownership, cancellation and load behavior |
| WIT transport | Component Model, matched logical JSON v1 | Compile WIT, supported Wasmtime/toolchain, copy/limit behavior |
| Large data format | Capability-specific typed buffers/blob references | Profile graph/mesh/telemetry/solver workloads |
| Rhai bindings | Typed DTO + generic dispatcher with generated convenience bindings | Validate syntax, module resolver, context, execution limits |
| State/persistence | Canonical core store + separate plugin/view versioned stores | Migration, offline/recovery, concurrent edits |
| Custom rendering | Host-owned semantic primitives and engines | Determine safe extensibility limits for specialist renderers |
| Native process isolation | Subprocess option after baseline; required for untrusted native | IPC/security design, hardware access, performance |
| Licensing/distribution | Evaluate each dependency and plugin publisher terms | Audit chosen versions/licenses, OS signing requirements |
| Accessibility/web | Desktop first, keyboard equivalent, UI-independent core | Product requirements, real-device/browser feasibility |

### 16.2 Major risks and mitigations

- **Rebuilding editor quality from scratch:** validate GPUI/egui/editor integration first; retain existing editor until replacement demonstrably meets needs.
- **Over-generalising SDK:** begin with graph + timeline + document and two domains, then grow capabilities based on actual plugin requirements.
- **Unstable binary types:** restrict native boundary to explicit C ABI; avoid direct Bevy/Rhai Rust object sharing; keep SDK small; test separate toolchains.
- **Plugin-induced UI latency:** route work to bounded workers, batch model updates, reactive rendering and native interaction; benchmark event storms.
- **False sense of sandboxing:** document native trust boundary, restrict Rhai host APIs, limit Wasm imports/resources, use process isolation for hard limits.
- **Data/permission leaks across projects:** explicit identities/scopes, no ambient active-project authority, review and revision checks.
- **Uncontrolled AI self-extension:** generated scripts treated as proposals, reviewed and tested; cannot grant themselves permissions or silently install native code.
- **Compatibility debt:** version semantic APIs independently of engine releases; lock dependencies, use conformance fixtures, migrate persisted state non-destructively.

### 16.3 Technical references

The links below are primary documentation or project references inspected or identified during the design discussion. Verify exact behavior against the pinned implementation versions. The proposed workspace APIs, manifest, DTOs, FFI table and WIT world in this document are original architecture sketches, not built-in functions offered by these libraries.

- [Bevy Plugin trait](https://docs.rs/bevy/latest/bevy/app/trait.Plugin.html) — lifecycle and host composition.
- [Bevy PluginGroup](https://docs.rs/bevy/latest/bevy/app/trait.PluginGroup.html) — composing related built-in plugins.
- [Bevy 0.13 → 0.14 migration guide](https://bevy.org/learn/migration-guides/0-13-to-0-14/) — deprecation of old dynamic plugin loading; [deprecated crate](https://docs.rs/bevy_dynamic_plugin/latest/bevy_dynamic_plugin/).
- [Bevy dynamic-linking crate](https://docs.rs/bevy_dylib/latest/bevy_dylib/) — compile/link iteration support, not a stable plugin ABI.
- [Bevy RenderLayers](https://docs.rs/bevy/latest/bevy/camera/visibility/struct.RenderLayers.html), [RenderTarget](https://docs.rs/bevy/latest/bevy/camera/enum.RenderTarget.html), [render-to-texture example](https://bevy.org/examples/3d-rendering/render-to-texture/).
- [bevy_egui integration](https://crates.io/crates/bevy_egui), [render-to-image-widget example](https://github.com/mvlabat/bevy_egui/blob/main/examples/render_to_image_widget.rs).
- [Rhai modules](https://rhai.rs/book/rust/modules/index.html), [custom Rust types](https://rhai.rs/book/rust/custom-types.html), [compile to AST](https://rhai.rs/book/engine/compile.html).
- [Rhai operation limits](https://rhai.rs/book/safety/max-operations.html), [array limits](https://rhai.rs/book/safety/max-array-size.html), [map limits](https://rhai.rs/book/safety/max-map-size.html), [custom module resolvers](https://rhai.rs/book/rust/modules/resolvers/custom.html).
- [bevy_mod_scripting Rhai integration](https://docs.rs/bevy_mod_scripting_rhai/latest/bevy_mod_scripting_rhai/) — reference implementation to investigate, not a requirement or authority for application permission decisions.
- [Rust Reference: external blocks/ABIs](https://doc.rust-lang.org/stable/reference/items/external-blocks.html) — lack of stable Rust ABI guarantees.
- [libloading Library](https://docs.rs/libloading/latest/libloading/struct.Library.html) — dynamic loading, initialization and safety.
- [abi_stable](https://docs.rs/abi_stable/latest/abi_stable/) — optional version-aware FFI approach.
- [Wasmtime component bindings](https://docs.rs/wasmtime/latest/wasmtime/component/bindgen_examples/index.html), [ResourceTable](https://docs.rs/wasmtime/latest/wasmtime/component/struct.ResourceTable.html), [resource limits](https://docs.rs/wasmtime/latest/src/wasmtime/runtime/limits.rs.html).
- [WIT design documentation](https://component-model.bytecodealliance.org/design/wit.html) — component interface definition language.

---

## Handover summary

The core design is **one native workspace engine, one stable capability protocol and three composable plugin models**. Bevy handles spatial visualization, egui handles precise professional interface tooling, Rhai defines layouts, domain behaviour and workflow composition, and independently installed native/Wasm providers add computational capabilities through a versioned host interface.

The highest priority is to prove the shared primitives, context separation and capability API with two genuinely different domains and interchangeable compiled providers. Preserve the existing semantic zoom, cross-project awareness, editing quality and human approval model. Do not equate dynamic extension loading with unrestricted engine access.

This is a detailed handover proposal. Platform integration, exact SDK versions, WIT/ABI conformance, security testing and performance benchmarks remain implementation work.
