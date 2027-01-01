# Folio Space — Design and Development Handover

**Document status:** Proposed product and UX specification  
**Revision:** 1.0  
**Date:** 28 December 2026  
**Intended audience:** Product designers, UI developers, platform engineers, and AI/agent-runtime developers  
**Working product name:** Folio Space (placeholder; branding is not final)

---

## 1. Executive summary

Folio Space is an AI-native integrated creative and development environment for working on multiple projects at the same time. It combines the precision of an IDE, the project and knowledge management of a workflow application, the authoring capabilities of a novel-writing environment, and the spatial navigation of a strategy or simulation game.

Its defining feature is **semantic zoom**: the user navigates a persistent workspace at several meaningful scales. Zooming changes the representation, information density, and available actions rather than merely magnifying pixels. At a distance the user sees the state of an entire portfolio; closer in they see a project's workstreams and dependencies; then an individual autonomous activity; then its artifacts; finally a specific selection, entity, function, or problem.

Autonomous activities are first-class objects, independent of which project is actively being edited. Agents can continue working on code, manuscripts, research, tests, or creative assets while the user navigates elsewhere. A persistent cross-project Activity Dock and an attention-oriented decision system surface relevant events without forcing an editor switch.

The intended result is a calm, powerful professional tool that feels like exploring and orchestrating a creative world, not a collection of disjointed dashboards or a chatbot attached to a file editor.

### Core outcomes

- Work naturally across code, prose, structured knowledge, diagrams, media, and planning materials.
- Understand the state of several concurrent projects at a glance.
- Monitor and control autonomous work without interrupting the current editing context.
- Move fluidly between strategic, operational, and detailed creative work.
- Maintain clear human ownership, review, permissions, provenance, and reversibility of AI-generated changes.
- Support local-first use and explicit local/cloud AI provider choices.

## 2. Product scope and design principles

### 2.1 Target workflows

The environment must support software development and novel writing equally well, including mixed projects such as games, interactive fiction, simulations, worldbuilding, and research-heavy applications.

Example projects used throughout the prototype:

| Project | Domain | Example autonomous activity |
|---|---|---|
| Ash & Aether | Novel and worldbuilding | Manuscript continuity scan |
| Atlas Engine | Rust software development | Transition API refactor and regression checks |
| Emberfall | Game design and development | Quest graph review and asset indexing |

These are illustrative sample projects, not a requirement for specific project templates or content.

### 2.2 Guiding principles

1. **One workspace, multiple creative disciplines.** Code and prose are specialized representations of the same underlying project model, not separate applications.
2. **Spatial orientation over repeated navigation.** Preserve meaningful locations, selection, document state, and camera history. Users should be able to form spatial memory of their work.
3. **Attention, not interruption.** Surface decisions, blocked work, failures, and ready-to-review results when relevant. Routine background progress must remain unobtrusive.
4. **Activities and editing are independent.** The current editor, current project, viewed activity, and pinned activity are separate pieces of state.
5. **Progressive disclosure.** Every zoom level provides the appropriate amount of detail and its own context-specific tools.
6. **Human control and safe execution.** AI changes must be inspectable, explicitly scoped, auditable, and reversible wherever practical.
7. **Professional first, game-inspired second.** Borrow camera movement, spatial navigation, level-of-detail, persistent overlays, and mission-oriented interaction. Do not add points, artificial achievements, resource currencies, or forced gamification.
8. **Flexible, not rigid.** Users must be able to customize docking, themes, layout presets, and shortcuts without losing the benefits of the semantic navigation model.

## 3. The semantic zoom model

### 3.1 Five scales

The primary navigation model is a hierarchy of five semantic scales. The views are connected, but they are not a forced wizard: users can jump directly to a known activity or artifact from anywhere.

| Scale | Name | Analogy | Main representation | Primary actions |
|---|---|---|---|---|
| 0 | Portfolio | World map | Project regions, aggregated status, activity signals | Select, inspect, group, enter project, find attention item |
| 1 | Project | Regional map | Workstreams, agents, artifacts, knowledge, dependency relationships | Plan work, inspect relationships, open activity or artifact |
| 2 | Activity | Mission view | Agent objective, execution pipeline, working context, event trace, decisions | Approve, pause, resume, review, inspect output |
| 3 | Artifact | Traditional IDE/editor | Code, manuscript, graph, timeline, reference, or other specialized editor | Edit, navigate, save, compare, search, collaborate with AI |
| 4 | Focus | Precision view | Selected text, function, entity, issue, or a subgraph | Refine, explain, debug, rewrite, apply suggestion, return to artifact |

```
PORTFOLIO
  └─ PROJECT
       ├─ ACTIVITY / WORKSTREAM
       │    └─ ARTIFACT
       │         └─ FOCUSED SELECTION
       └─ ARTIFACT (direct navigation is also supported)

Cross-project Activity Dock and attention signals remain accessible
throughout the hierarchy.
```

### 3.2 Portfolio / World map

At the outermost scale, activities are aggregated into project regions rather than displayed as an exhaustive list of files or events.

Each project region should expose:

- Persistent name, identity icon, and spatial position.
- Project type or user-defined category.
- Count of active autonomous activities and actionable attention items.
- A compact representation of important running, blocked, or ready activities.
- Progress or phase information only when meaningful.
- A one-click inspect/peek action and an explicit enter/zoom action.

The selected project is outlined, and an inspector presents its summary and useful next actions without moving the camera. The user can enter it, open a particular activity, or jump to a recent artifact.

**Production direction:** a pannable canvas with project regions or groups that can be arranged, renamed, collapsed, and bookmarked. Region positions persist across sessions. The first prototype uses a responsive spatial arrangement rather than a true infinite canvas.

### 3.3 Project / Regional map

At project scale, the representation changes from project summaries into a topology of workstreams, knowledge areas, and artifacts.

For example:

- A software project may show modules, architecture, source files, tests, dependencies, and running build or coding activities.
- A novel may show acts, chapters, scenes, characters, locations, world rules, timeline, and writing or continuity activities.
- A game may show quests, assets, world regions, mechanics, implementation modules, and playtest tasks.

Selecting an autonomous activity highlights the artifacts within its scope. Selecting an artifact exposes its associated workstreams, references, and relevant status. Edges represent real relationships from the project model, not implied relationships added for decoration.

The project inspector exposes activity objective, progress, status, permissions, next decision, and the option to zoom into an activity. A direct link opens the artifact editor without requiring navigation through an activity.

### 3.4 Activity / Mission view

An activity is a durable unit of autonomous work, not merely a chat conversation. It has its own objective, scope, execution context, checkpoints, log, proposed changes, and decisions.

The activity view includes:

- Objective, agent identity, project, and current lifecycle state.
- A general execution pipeline (for example, Plan → Execute → Verify → Review). Individual task types may supply richer custom stages or skip stages that do not apply.
- Progress where measurable; otherwise, a phase or indeterminate activity indicator.
- An execution trace with meaningful events rather than every low-level token or internal log message.
- Working context: relevant documents, entities, dependencies, tools, permissions, and outputs.
- Current decision or blocker, including consequences and affected materials.
- Controls appropriate to the current state: approve, reject, pause, resume, cancel, retry, or review.
- Direct navigation to affected artifacts and changesets.

Approving a plan is a different action from accepting completed modifications. The UI must distinguish these unambiguously.

### 3.5 Artifact / Editor view

At artifact scale, the environment provides the familiar strengths of a professional IDE or a dedicated creative editor, without losing project and activity context.

Required capabilities:

- Specialized editors for code and manuscripts, with an extensible editor registry.
- Document tabs, split views, breadcrumbs, search, selection, and version history.
- Dockable project explorer, assistant, inspector, terminal, diagnostics, notes, outline, or other relevant panels.
- Inline links to semantic entities, diagnostics, related artifacts, and activities.
- Editing state and selections preserved while navigating to other projects or scales.
- Reviewable AI changes, rather than invisible modification of source or prose.
- Immediate transition to Focus scale using the current selection or a contextual element.

### 3.6 Focus / Precision view

Focus scale isolates a selected fragment or semantic object while retaining the ability to return to its containing artifact.

Examples:

- A source function, error, type, symbol, selected expression, or code diff.
- An individual paragraph, passage, dialogue exchange, scene objective, or continuity issue.
- A character entity, graph node, timeline event, or selected asset property.

Relevant AI actions adapt to the selection type. The user can refine manually, ask the AI to explain or suggest an edit, compare alternatives, apply a proposed modification, undo it, or return without changing the original.

Focus is not a separate copy of the source material. Edits target the corresponding artifact revision and selection; mismatched or stale selections require a conflict/review flow rather than silent application.

## 4. Spatial navigation and camera behavior

### 4.1 Navigation model

The navigation system is responsible for meaning, not just layout. The camera tracks the semantic scale, selected project, selected activity, artifact, focused entity or selection, and spatial viewport transform.

Support the following navigation methods:

- Click an entity to select and inspect it; double-click or explicitly choose Enter/Zoom In to navigate deeper.
- Zoom in and out with persistent controls, configurable shortcuts, and optionally Ctrl+wheel or trackpad gestures.
- Click breadcrumbs or a scale navigator to jump to an ancestor scale.
- Open artifacts, activities, and projects directly through links, search, or the Activity Dock.
- Use a Home action to return to the portfolio overview.
- Use Back/Forward to restore a previous camera and editing context, including cross-project jumps.
- Save and recall user-defined camera bookmarks.
- Provide a minimap or overview navigator on a large canvas where it materially improves spatial orientation.

When a user moves a level deeper, maintain entity identity and orientation through consistent iconography, labels, highlighting, and restrained camera transitions. The user should feel they are approaching the selected object, not launching an unrelated application.

### 4.2 Continuous geometric zoom and semantic thresholds

The production design should combine geometric pan/zoom with semantic transitions at appropriate thresholds, subject to usability testing. The prototype uses five discrete scales and short visual transitions; continuous geometric zoom is a next-step implementation goal.

Recommended implementation considerations:

- A camera transform maps persistent world coordinates to the viewport.
- Semantic views are selected based on scale, selected entity, and context, rather than a raw magnification number alone.
- Apply hysteresis around thresholds to avoid flickering between representations during a small gesture.
- Preserve pointer-centered or selection-centered zoom where possible.
- Keep labels readable at their semantic level; do not simply shrink the entire desktop UI.
- Do not activate document editing merely because a user pans across an artifact region.
- Honor reduced-motion settings and offer an equivalent keyboard-only navigation path.

Exact scale thresholds, coordinate units, region placement, and transition timings remain UX tuning decisions.

### 4.3 Semantic selection versus camera focus

Selection and navigation must be different actions.

Selecting a project or task changes the inspector and highlighting while leaving the camera at its current scale. Entering it changes the semantic scale. Peeking at a background task must change neither the editing target nor the camera position.

This distinction is essential to reducing accidental context switching.

## 5. Cross-project activity management

### 5.1 Separate active contexts

The application must not use a single global `active_project` variable to represent all forms of interaction.

At minimum, track separately:

- Camera-visible project or region.
- Active editor project and artifact.
- Selected entity or activity in the current view.
- Peeked background activity.
- Pinned background activity or activities.
- AI conversation and permission scope.
- Independently running activity sessions.

Switching one context must not silently modify the others. In particular, selecting or approving a task in another project must not change the active editor or expand the AI agent's permissions.

### 5.2 Persistent Activity Dock

The Activity Dock is a central feature and should be available at every semantic scale.

Each dock entry represents an activity and displays:

- Project and activity identity.
- Current state and phase or meaningful progress.
- Attention/review marker, if applicable.
- A clear indication if pinned.

Interaction model:

1. Select an entry to expand a compact **activity peek** without navigating.
2. Inspect the next action and a short summary of what has happened.
3. Execute a scoped control, such as approve a plan or pause a running activity.
4. Alternatively, choose **Jump to activity** to move the camera to Activity scale for that specific run.
5. Pin an activity so the preview can follow the user through project/scale changes.
6. Collapse the preview to reclaim editing space while retaining dock summaries.

Sort or group activities by attention priority, project, user-pinned order, or recency. Avoid reordering a tile while the user is interacting with it. The dock should have a compact mode, an expandable details mode, and a reasonable policy for large numbers of activities (e.g., grouped project summaries and overflow navigation).

### 5.3 Attention Inbox

Provide an application-wide queue of human intervention requests, accessible from the global header, a dock/panel, and a command shortcut.

Typical item categories:

- Agent needs clarification or authorization.
- Execution is blocked or has failed.
- Changes or results are ready for review.
- Resource limits or policy checks require a decision.
- Important activity milestone, where user-configured.

An inbox item must include project, activity, request type, concise explanation, potential impact, and the next safe action. Users should be able to peek, resolve, defer, and restore deferred items without navigating away from their current work. A Next Attention action should traverse the queue efficiently.

Routine progress updates must not compete visually with actual requests requiring a user decision. Deferral suppresses the notification, not the underlying state of the activity.

### 5.4 Project Compass and Mission Atlas

These are supporting representations from the earlier UX exploration, complementing rather than competing with semantic zoom:

- **Project Compass:** an optional dockable live project navigator with activity summaries and peek actions. Useful for users who prefer a list to map navigation or are working deeply in an editor.
- **Mission Atlas:** a portfolio overview optimized for operations across many projects, with project groupings, active runs, decisions, and ready work. This can be a Portfolio-scale overlay or alternate presentation rather than a separate application.
- **Activity Dock:** persistent compact cross-project activities at all scales.
- **Attention Inbox:** global intervention queue.

These surfaces should share the same activity records and event stream. They must not maintain conflicting copies of status or progress.

## 6. Activity lifecycle, review, and execution semantics

### 6.1 Proposed lifecycle

Implement an explicit state machine driven by the agent runtime. The following states are a design recommendation and may be refined alongside the execution engine.

| State | Meaning | Typical user actions |
|---|---|---|
| Queued | Accepted work waiting for execution | Cancel, reorder, inspect |
| Running | Actively executing or processing | Inspect, pause, cancel |
| WaitingForInput | A user response or permission is required | Respond, approve, deny, defer |
| Blocked | Cannot proceed because a dependency or condition is unresolved | Inspect, resolve, retry, cancel |
| Paused | Suspended at a safe checkpoint | Resume, inspect, cancel |
| ReadyForReview | Results or proposed changes await acceptance | Review, accept, reject, request revision, defer |
| Completed | Successful terminal result; accepted where applicable | Inspect artifacts/history, reopen review when supported |
| Failed | Activity ended unsuccessfully | Inspect error, retry from checkpoint |
| Cancelled | User or policy terminated the activity | Inspect history, restart if appropriate |

```
Queued → Running ───────────→ ReadyForReview → Completed
           │  ↑                       │
           │  └─ revision requested ──┘
           │
           ├─→ WaitingForInput ── approval/response ──→ Running
           ├─→ Blocked ────────── resolved/retry ─────→ Running
           ├─→ Paused ─────────── resume ─────────────→ Running
           └─→ Failed / Cancelled
```

Not every transition is valid for every activity type. Runtime validation, not UI presentation, determines allowed commands. Cancellation, pausing, and retries must have documented behavior for each tool and worker.

### 6.2 Progress and event representation

Do not invent percentages when progress cannot be measured reliably. Use actual units (chapters, files, tests, assets, steps), a stage label, or an indeterminate indicator. Display the last meaningful event and timestamp. Reconnection or stale data should be distinguishable from an actually running activity.

Use semantic status colors consistently, alongside icons and text:

- Green/sage: running, healthy, or successful context as appropriate.
- Amber: attention required or blocked by a decision.
- Blue/purple: ready for review.
- Muted purple/gray: paused.
- Neutral: completed, idle, or archived.
- Red: failure or a serious error, never routine user attention.

### 6.3 Change review and approvals

An AI-generated change should be represented as a reviewable changeset, referencing base revisions and affected artifacts. The user must be able to examine the proposed edit, its motivation, scope, dependencies, validation results, and consequences before accepting it.

Expected review behavior:

- Separate approval of actions/permissions from review of resulting changes.
- Provide artifact-level and, where feasible, hunk-level acceptance/rejection.
- Detect conflicts or stale revisions before application.
- Apply accepted changes transactionally where possible.
- Keep a checkpoint, version history, or inverse change so users can recover.
- Route review-ready changes through the Attention Inbox and Activity view.
- Never imply a task's output was applied simply because its execution completed.

## 7. Workspace layouts and dockable panels

Semantic zoom determines **what the user is looking at**. Layout presets determine **which tools are arranged around that view**. These are orthogonal concepts and should not be implemented as six disconnected applications.

### 7.1 Six workspace presets

| Preset | Main surface | Typical left/side panels | Typical right/bottom panels |
|---|---|---|---|
| Develop | Source editor, architecture, debugger | Explorer, symbols, references | Assistant, inspector, terminal, diagnostics |
| Write | Manuscript or rich-text editor | Manuscript tree, story bible, entities | Assistant, inspector, scene notes, outline |
| Plan | Board, graph, timeline, workflow editor | Milestones, tasks, project knowledge | Properties, assistant, notes |
| Research | Reference reader and knowledge editor | Sources, research library, entities | Assistant, inspector, notes, citations |
| Review | Comparison, diffs, continuity or code diagnostics | Changesets, issues, review queue | Assistant, inspector, review log |
| Focus | Reduced-chrome editor or precision surface | Hidden by default | Hidden/compact, with optional activity access |

**Focus preset versus Focus scale:** the preset is a distraction-free panel arrangement; Focus scale is a semantic drill-down into a specific selection or object. A user can use the Focus preset while editing a complete artifact, or use Focus scale with contextual panels available.

### 7.2 Docking model

Use a common dock manager with panel identifiers and persistent layout state. Support left, right, bottom, and central docks; multiple tabs per dock; resizing; hide/close; reopen from a panel manager; and drag-and-drop or keyboard/menu equivalents for moving panels.

Recommended additional capabilities:

- Save custom layouts and restore a preset without deleting unrelated user settings.
- Remember layout state per project and preset, optionally per semantic scale.
- Detach panels/windows for multi-monitor desktop use when supported by the platform.
- Preserve editor sessions while a panel is hidden.
- Allow the Activity Dock to be compact, expanded, docked, or hidden according to user preference, while ensuring global attention remains discoverable.
- Provide a layout reset that restores a sensible default; avoid destructive reset of all projects.

### 7.3 Multiple project sessions and split editing

Projects can be open and running concurrently. Each project retains its open documents, selected document, draft state, layout, relevant navigation anchors, conversations, agents, task history, and project settings.

Provide an optional split workspace for editing or viewing two projects simultaneously. Each pane clearly identifies its owning project, artifact, and edit context. A shared assistant must require explicit context scope before crossing project boundaries. Global activity controls remain independent of either pane.

## 8. Shared project knowledge and document model

Software development and writing share underlying concepts. Model these semantically so navigation and AI context can work across disciplines.

| General concept | Software development | Novel writing |
|---|---|---|
| Artifact | Source file, architecture document | Chapter, scene, research note |
| Entity | Module, class, function, symbol | Character, location, object, faction |
| Relationship | Dependency, reference, call edge | Relationship, appearance, allegiance, event dependency |
| Knowledge | Architecture, decisions, contracts | Story bible, lore, world rules, style guide |
| Diagnostic | Compiler error, lint, failing test | Continuity issue, timeline conflict, character inconsistency |
| Outline | Symbols, modules, code hierarchy | Acts, chapters, scenes, beats |
| History | Commits, changesets, branches | Drafts, revisions, alternative story paths |
| Validation | Unit/integration tests | Continuity and canonical fact checks |

Artifacts should support references to other artifacts and stable semantic entities. Clicking a character in a manuscript can navigate to its world-bible definition; clicking a code symbol can navigate to its declaration. Both mechanisms use a common concept of contextual navigation, not necessarily the same parser or storage backend.

### 8.1 Extensible editors

Provide a registry of editor types selected by artifact kind, metadata, and user preference.

- Code: language services, syntax highlighting, LSP integration, debugging, diagnostics, completions.
- Manuscript: rich or structured text, scenes, annotations, word counts, editorial review, typography.
- Graph: architecture, code references, entity relationships, narrative flows, quest graphs.
- Timeline: project chronology, narrative time, character arcs, execution traces.
- Board: tasks, plot beats, workstream status.
- Reference reader: Markdown, documents, citations, research and annotation.
- Media/asset viewer: visual materials, metadata, and links to project entities.

Graph, timeline and board views may represent the same objects differently. Do not duplicate the canonical project data simply to support another representation.

## 9. AI interaction and permission model

The intelligence layer should provide multiple levels of interaction rather than only a chat sidebar.

| Interaction | Intended use |
|---|---|
| Inline completion | Predict and assist with the active editing operation |
| Contextual actions | Operate on a selected fragment or entity |
| Conversation | Explore questions, options, designs, and research |
| Scoped agent | Run an explicitly specified multi-step autonomous activity |
| Background analysis | Find issues and prepare non-intrusive diagnostics or suggestions |

### 9.1 Context inspector

The user should be able to see which information an AI operation has access to: current selection, artifact, project knowledge, indexed project materials, linked projects, external research, and configured tools. Context crossing project boundaries must require explicit authorization.

Recommended operating modes:

- **Ask:** read and discuss within approved scope.
- **Suggest:** prepare and explain proposed changes; do not modify project materials.
- **Edit:** apply changes subject to explicitly granted permissions and review policy.
- **Agent:** execute scoped multi-step workflows subject to tool, project, resource, and approval policies.

Granular policies are preferable to one global unrestricted mode. High-impact operations, such as modifying public interfaces, deleting artifacts, running destructive commands, sharing private files, or sending data to remote providers, should have clear permission and approval boundaries. The UI must show the effective scope even when the user is navigating another project.

### 9.2 Model providers

Support local, cloud, and hybrid providers through a provider abstraction. Each activity should record the selected provider and effective execution permissions. Distinguish local model execution from local file access — a cloud model must not be presented as fully local merely because its tools operate on a local workspace.

The particular model vendors, resource limits, authentication, and provider configuration are implementation choices. A production system should avoid exposing credentials or private project content in previews, logs, or cross-project events.

## 10. Visual and interaction design system

### 10.1 Aesthetic direction

The application should feel calm, sophisticated, coherent, and precise. Use a restrained palette, subtle borders, purposeful visual hierarchy, and spacious editor canvases. The portfolio and project maps can use an understated grid or topology background, but the deeper editing scales should prioritize readability.

The proposed Folio Space styling uses sage/teal accents, neutral panels, and a warmer manuscript surface. Both dark and light themes are required. The palette below is a design starting point, not a locked branding decision.

| Token | Light | Dark |
|---|---|---|
| Canvas | `#EDF3EE` | `#1B2925` |
| Application chrome | `#F0F3EF` | `#202B28` |
| Panel | `#FAFCF9` | `#263330` |
| Code editor surface | `#FFFFFF` | `#1A2424` |
| Manuscript surface | `#FDFBF4` | `#292D25` |
| Border | `#D5DFD5` | `#374A40` |
| Primary accent | `#2E725B` | `#9EE0BD` |
| Primary text | `#23332E` | `#E2ECE5` |
| Secondary text | `#67776E` | `#A7B8AB` |
| Attention | `#96611A` | `#EFC987` |
| Review | `#596B9C` | `#B5C5EF` |

Typography recommendations:

- Interface: Inter or a comparable modern sans-serif.
- Code: JetBrains Mono or an equivalent readable monospace.
- Manuscript: Source Serif 4, Literata, or another highly legible serif, user-configurable.
- Icons: consistent, recognizable outline icon set such as Lucide, with accessible labels.
- Spacing: a small consistent scale (e.g., 4 px / 8 px), comfortable default density, optional compact/spacious modes.
- Corners: restrained 6–10 px for UI controls; larger radius only where it clarifies project-region or panel boundaries.

Use status color for meaning, not decoration. Provide redundant text/icon signals, appropriate contrast in both themes, keyboard focus states, reduced-motion support, and scalable interface/editor text. Avoid excessive gradients, decorative metrics, competing toolbars, or distracting animation.

### 10.2 Persistent application chrome

| Region | Purpose |
|---|---|
| Global header | Product identity, current workspace/navigation, global activity and attention status, theme/settings |
| Breadcrumbs and zoom controls | Current semantic path, one-level zoom, ancestor navigation |
| Scale navigator | Optional explicit Portfolio / Project / Activity / Artifact / Focus selector |
| Central scene or editor | Primary representation for the current scale |
| Inspector | Selected entity context, relation details, available actions |
| Activity Dock | Cross-project work summaries, peeks, pinning and jump actions |
| Utility docks | Contextual tools configured by workspace preset |
| Status bar | Actual connection/synchronization, current context, permissions, diagnostics when relevant |

Prefer showing only one contextual inspector or action group at a time. The user must never be required to navigate through multiple redundant sidebars to perform a common action.

### 10.3 Input and shortcut design

Provide a configurable command palette for universal search and commands. Suggested defaults, subject to platform and editor conflicts:

| Input | Action |
|---|---|
| Ctrl+K | Search / command palette |
| Ctrl+P | Quick-open artifact |
| Ctrl+wheel / trackpad zoom gesture | Semantic/geometric zoom on the workspace canvas |
| + / − (outside text editing) | Zoom deeper / outward |
| Escape | Close peek or transient interaction; otherwise zoom out when appropriate |
| Alt+Left / Right | Camera/navigation history |
| Home command | Portfolio overview |
| Ctrl+B | Toggle navigator |
| Ctrl+J | Toggle utility dock |
| Ctrl+Shift+A | Contextual AI commands |
| Configurable attention shortcut | Open next actionable attention item |

Text editors retain normal keyboard editing behavior. Avoid intercepting text input or browser/OS shortcuts incorrectly, and provide explicit UI controls for all essential interactions.

## 11. Proposed platform architecture

The following is a recommended architecture, not a binding framework selection.

```text
Application Shell
├── Camera / Semantic Navigation Controller
│   ├── Spatial workspace and view transforms
│   ├── Semantic scale and selection
│   ├── History, deep links and bookmarks
│   └── Surface / level-of-detail registry
├── Workspace Manager
│   ├── Multi-project sessions and split views
│   ├── Dock manager and layout presets
│   ├── Command registry and keybindings
│   └── Theme and accessibility settings
├── Editor Registry
│   ├── Code / manuscript / reference editors
│   └── Graph / timeline / board / asset views
├── Project & Knowledge Service
│   ├── Artifacts and revisions
│   ├── Entities and relationships
│   ├── Search and semantic index
│   └── Project settings and persistence
├── Intelligence & Activity Service
│   ├── Provider abstraction and scoped context
│   ├── Autonomous execution and scheduling
│   ├── Tool registry, permission policies and approvals
│   ├── Activity lifecycle, checkpoints and event stream
│   └── Change management and review
└── Presentation Projections
    ├── Portfolio/project maps
    ├── Activity / mission view
    ├── Activity Dock and Attention Inbox
    └── Project Compass / Mission Atlas
```

### 11.1 Recommended engineering boundaries

- Keep canonical project, artifact, activity, permission, and change management state independent of the UI renderer.
- Use a typed command registry shared by UI controls, keyboard shortcuts, and permitted agent tools. The command service validates project scope, authorization, revision, and command preconditions. Agents do not gain access simply because a UI command exists.
- Maintain an activity event stream as the source for status projections. The dock, inbox, project map, and activity view subscribe to these projections instead of maintaining competing state models.
- Keep agent execution independent of visible projects, panels, editor instances, and camera location.
- Separate UI state from domain state. Camera navigation and panel repositioning must not mutate project materials.
- Store changesets and activity evidence independently of ephemeral messages, allowing users to resume or review a run after a restart.
- Use asynchronous work execution and responsive UI updates; heavy parsing, indexing, model inference, builds, or agent tools must not block the main UI thread.
- Use explicit project identifiers and revision identifiers on all cross-project commands and events.

### 11.2 Rust-oriented implementation direction

Given the intended technical audience and interest in Rust, a sensible approach is to implement the project domain model, agent service interfaces, command registry, and event handling as reusable Rust components. Keep desktop and web frontends as presentation adapters where practical.

Potential approaches include a native or Rust/WASM application with a GPU-backed spatial canvas, a retained or immediate-mode GUI for application chrome, and specialized text/editor components. A dedicated rendering layer for the zoomable canvas and a mature text editing layer may be preferable to forcing every experience through one rendering abstraction.

The choice of egui, a DOM-based WASM UI, WebGPU/wgpu, text shaping, docking library, LSP client, storage engine, and async runtime is an open implementation decision. Evaluate actual text editing quality, accessibility, multi-window support, graph performance, native/web portability, and extensibility before selecting them.

## 12. Suggested domain objects

The following illustrative pseudo-Rust model defines responsibilities and relationships, not final API names or database schemas.

```rust
struct Workspace {
    id: WorkspaceId,
    projects: Vec<ProjectId>,
    spatial_layout: SpatialLayout,
    camera_bookmarks: Vec<CameraBookmark>,
}

struct Project {
    id: ProjectId,
    name: String,
    kind: ProjectKind,
    roots: Vec<ProjectRoot>,
    settings: ProjectSettings,
    knowledge_index: KnowledgeIndexId,
}

struct Artifact {
    id: ArtifactId,
    project_id: ProjectId,
    kind: ArtifactKind,
    locator: ArtifactLocator,
    revision: RevisionId,
    metadata: ArtifactMetadata,
}

struct SemanticEntity {
    id: EntityId,
    project_id: ProjectId,
    kind: EntityKind,
    name: String,
    definitions: Vec<ArtifactReference>,
}

struct Relationship {
    from: EntityId,
    to: EntityId,
    kind: RelationshipKind,
    provenance: EvidenceReference,
}

struct Activity {
    id: ActivityId,
    project_id: ProjectId,
    objective: String,
    agent_id: AgentId,
    scope: ContextScope,
    state: ActivityState,
    phase: PhaseId,
    progress: Option<MeasuredProgress>,
    checkpoint: Option<CheckpointId>,
    pending_decisions: Vec<DecisionId>,
    artifact_refs: Vec<ArtifactReference>,
    changesets: Vec<ChangeSetId>,
}

struct Decision {
    id: DecisionId,
    project_id: ProjectId,
    activity_id: ActivityId,
    kind: DecisionKind,
    request: String,
    impact: ImpactSummary,
    allowed_actions: Vec<DecisionAction>,
    status: DecisionStatus,
}

struct ChangeSet {
    id: ChangeSetId,
    project_id: ProjectId,
    activity_id: Option<ActivityId>,
    base_revisions: Vec<ArtifactRevision>,
    proposed_changes: Vec<ArtifactChange>,
    validation: Vec<ValidationResult>,
    review_state: ReviewState,
}

struct CameraState {
    scale: SemanticScale,
    project_id: Option<ProjectId>,
    activity_id: Option<ActivityId>,
    artifact_id: Option<ArtifactId>,
    focused_target: Option<SelectionOrEntity>,
    viewport: CameraTransform,
}

struct UiSession {
    camera: CameraState,
    camera_history: NavigationHistory,
    editor_sessions: Vec<EditorSession>,
    layout_state: DockLayoutState,
    peeked_activity: Option<ActivityId>,
    pinned_activities: Vec<ActivityId>,
}
```

Important model requirements:

- Stable persistent IDs, not display names or transient list indexes.
- Explicit ownership and visibility boundaries.
- Version-aware artifact references and focused selections.
- Deterministic and serializable camera/layout state.
- Activities and decisions addressable independently of the active project.
- Typed events for lifecycle, progress, decision, changeset, and checkpoint changes.
- Clear distinction between runtime-derived state, persisted settings, and ephemeral presentation state.

### 12.1 Event and command flow

Example: a coding agent needs approval while the user is writing a novel.

```text
Engineering agent (Atlas Engine)
  → emits DecisionRequested(project=Atlas, activity=Refactor)
  → Activity service validates/persists state and publishes event
  → Portfolio region, Activity Dock, Attention Inbox update

User (currently editing Ash & Aether)
  → opens Atlas activity peek
  → views request and proposed impact
  → invokes ApproveDecision with explicit activity/decision IDs
  → command service checks scope, permission and current state
  → runtime receives approval, resumes or moves to next stage
  → event stream updates all projections
  → user's manuscript, cursor, open tabs and camera remain unchanged
```

The same event-driven pattern should work for a ready manuscript review, paused asset indexing, failed build, or research task awaiting clarification.

## 13. Persistence, concurrency, and resilience

Design for long-running projects and agents rather than assuming activities are finished within an interactive session.

Required persistence areas:

- Project membership, artifact locations and revisions.
- Spatial project arrangement, camera bookmarks, and useful navigation history.
- Workspace presets, docking configurations, and open editor sessions.
- Activity objectives, effective permission/context scope, lifecycle state, events, decisions, checkpoints, changesets, and outputs.
- User settings, provider configuration references, theme, and keybindings.

Concurrency requirements:

- Support multiple independent activities per project and across projects.
- Schedule background work independently of frontend rendering and project switches.
- Handle local and remote workers, interruptions, offline/reconnecting states, and cancellation according to defined runtime capabilities.
- Use optimistic concurrency or comparable revision checks for changes; do not silently overwrite a user's concurrent edit.
- Make duplicate commands safe where possible, using command/decision IDs and runtime state checks.
- Preserve pending decisions and review-ready results across application restart or reconnection.
- Restrict cross-project context sharing and writes unless the user specifically authorizes them.

Resource scheduling and limits should be visible when they affect the user — for example, queued work waiting for a local model or a configured concurrency limit. Avoid turning the default UI into a resource telemetry dashboard.

## 14. Representative user journeys

### Journey A — Work on a novel while a coding agent runs

1. The user enters Ash & Aether and opens a chapter at Artifact scale with the Write preset.
2. Atlas Engine's autonomous refactor reaches an approval boundary.
3. The Activity Dock shows an attention marker on the Atlas run. The manuscript remains active.
4. The user peeks at the run, examines the proposed API change and affected callers, and approves or defers it.
5. The agent updates its state. The user resumes writing at the same cursor location without changing projects.

### Journey B — Navigate to an activity and return to exactly where you were

1. From the manuscript, the user chooses Jump to Activity on Atlas Engine's refactor.
2. The camera moves to the activity's mission view. The user inspects the execution trace and affected files.
3. The user opens `engine.rs`, drills down to a selected expression, and reviews a suggestion.
4. Using camera history or a saved bookmark, the user returns to the manuscript and its prior editor context.

### Journey C — Review an autonomous design proposal

1. Emberfall's quest review becomes ReadyForReview while asset indexing continues.
2. The Attention Inbox exposes a review item separate from the running indexing task.
3. The user inspects the graph changes in a peek or enters the activity, checks affected artifacts, and accepts or rejects the changeset.
4. Accepted edits are applied against their expected revisions, and the review decision is recorded. A stale or conflicting change is routed to review rather than overwritten.

### Journey D — Strategic management of many projects

1. The user zooms out to Portfolio scale.
2. Project regions expose aggregated running and attention states. The user opens the Mission Atlas overlay for a concise operational view.
3. The user selects a stalled project, enters the mission view, resolves a blocker, then returns to the portfolio.
4. The user's previously open project and document sessions remain retained.

## 15. Requirements and acceptance criteria

Use these as the initial implementation checklist and regression scenarios. Requirement IDs are suggested tracking identifiers for backlog creation.

| ID | Requirement | Acceptance criterion |
|---|---|---|
| NAV-01 | Five semantic scales | All five views can be reached, with appropriate representation and commands at each scale. |
| NAV-02 | Direct navigation | An artifact or activity can be opened directly from any valid cross-reference, dock entry, or search result. |
| NAV-03 | Camera history | A cross-project jump followed by Back restores the prior scale, project, artifact, selection, and viewport where supported. |
| NAV-04 | Inspect without navigation | Selecting a region/activity or opening a peek does not change the current camera or editor. |
| NAV-05 | Spatial persistence | Saved project locations and camera bookmarks are restored after restart. |
| NAV-06 | Accessible controls | Essential navigation is possible without a mouse or zoom gesture. Reduced motion is honored. |
| ACT-01 | Concurrent tasks | Independent runs in at least two projects continue while the user changes projects and views. |
| ACT-02 | Persistent dock | Background status is visible or immediately discoverable at every scale. A peek does not switch editor context. |
| ACT-03 | Pinning | A pinned activity remains accessible across scale/project changes until explicitly unpinned. |
| ACT-04 | State consistency | A lifecycle/decision event updates the portfolio, project, inbox, dock, and mission views consistently. |
| ACT-05 | Attention queue | Pending decisions and review items are prioritized; deferral/restore changes notification state without incorrectly resuming execution. |
| ACT-06 | Scoped controls | Approval, pause, resume, and review commands operate on the explicitly identified run, not the active editor's project. |
| ACT-07 | Restart recovery | Pending activities/decisions and their recoverable execution context are restored or accurately marked interrupted after restart. |
| REV-01 | Reviewable changes | Proposed changes expose affected artifacts, base revisions, and impact before application. |
| REV-02 | Conflict handling | Accepting a changeset against a conflicting revision cannot silently overwrite user changes. |
| REV-03 | Reversibility | Accepted supported edits can be reversed or recovered through retained version history/checkpoints. |
| EDIT-01 | Multi-modal editors | Working code and manuscript editing are available with appropriate typography and contextual tools. |
| EDIT-02 | Focus editing | Focus scale can open a real selection, apply a manual edit or reviewed suggestion to the correct artifact, and return to the editor. |
| EDIT-03 | Session isolation | Switching projects preserves draft contents, relevant cursor/selection, and open documents. |
| EDIT-04 | Split workspaces | Two artifacts from different projects can be viewed or edited with clear independent ownership context. |
| LAY-01 | Six presets | Develop, Write, Plan, Research, Review, and Focus presets are available through the common dock manager. |
| LAY-02 | Dock manipulation | Panels can be moved, resized, tabbed, hidden, restored, and reset with equivalent accessible actions. |
| LAY-03 | Per-project layout | A customized layout persists for its project/preset independently of other projects. |
| AI-01 | Context transparency | AI operations make effective artifact/project/provider scope visible and do not silently include unrelated projects. |
| AI-02 | Execution permissions | Tool execution and changes are validated against effective permissions and approval policy. |
| AI-03 | Provider abstraction | Local and cloud providers can be configured without coupling project/domain state to a particular model vendor. |
| VIS-01 | Theme support | Both light and dark themes cover all scales, editors, docks, and status states with readable contrast. |
| VIS-02 | Performance | UI navigation remains responsive during indexing, execution, and event processing; choose measurable latency targets during implementation. |

### Suggested non-functional test areas

- Keyboard navigation, focus management, contrast, screen-reader labels, zoom and text scaling.
- Narrow windows and high-DPI displays; multi-monitor docking if supported.
- Large portfolios, large codebases/manuscripts, many events, and large graph/topology views.
- Simultaneous user/agent edits, activity state transitions arriving out of order, disconnect and restart behavior.
- Permission boundary tests, unauthorized cross-project commands, stale approvals and revision conflicts.
- Memory/resource profiling for long-lived sessions and hidden/off-screen views.
- Navigation performance, editor input latency, camera stability, and appropriate use of caching or virtualization.

## 16. Implementation roadmap

Prioritize the product's distinctive interaction model before attempting a full replacement for mature general-purpose IDEs or writing applications.

### Phase 1 — Core vertical slice

- Implement canonical project, artifact, activity, decision and change models.
- Implement multiple project sessions, discrete five-level navigation, breadcrumb and history behavior.
- Provide basic Portfolio, Project, Activity, Artifact, and Focus surfaces.
- Implement usable code and manuscript editors and simple document persistence.
- Add the persistent Activity Dock, cross-project peeking, and global attention queue.
- Implement the six named layout presets at an initial level and common theme tokens.
- Connect a scoped activity runtime or test provider and demonstrate end-to-end planning, decision, and review behavior.
- Validate the principal journeys with actual runtime data, not only mock state.

### Phase 2 — Spatial and workflow depth

- Introduce a genuinely pannable spatial canvas, persistent region placement, continuous geometric navigation, tuned semantic thresholds, and bookmarks.
- Expand the graph/topology representation to reflect real project relationships and activity scopes.
- Implement richer docking, panel persistence, multi-project split editing, search, and editor extensions.
- Strengthen revision-aware changesets, checkpoint/recovery, and operational attention controls.
- Add richer Plan/Research/Review editors, story-bible integrations, semantic diagnostics, and provider management.

### Phase 3 — Production orchestration and extensibility

- Add robust long-running local/remote worker scheduling, reconnection, permission policies, and execution isolation.
- Expand semantic index, graph relationships, project health and activity/resource overlays.
- Improve large-project performance through view virtualization, incremental indexing and event projections.
- Support a well-defined extension API and custom editor/activity surfaces.
- Refine platform-specific features, accessibility, multi-window operation, testing, migration, and operational reliability.

The roadmap is a proposal for sequencing. Exact effort, dependencies, scope cutoffs, and release milestones must be determined from implementation constraints and user testing.

## 17. Current prototype status and handover boundaries

The design evolved through three interactive prototypes:

1. **Folio Workbench:** six workspace layouts, project switching, dockable/resizable panels, light and dark themes, project split view, example editing and review interactions.
2. **Autonomous Workflows:** four alternative designs — Project Compass, Attention Inbox, Mission Atlas, and Activity Dock. Demonstrated cross-project inspection, simulated decisions, pausing/resuming, deferral, and pinning.
3. **Folio Space:** five connected semantic zoom levels, project regions, activity and artifact navigation, editable sample documents, focused selection editing, camera history, persistent cross-project Activity Dock, and pinnable previews.

The resulting direction combines the strongest elements of all three. The latest prototype is intentionally centered on the semantic zoom concept; it does not reimplement every workspace/docking capability of the earlier Workbench prototype within the same surface.

### What has been demonstrated

- Discrete semantic zoom and direct navigation between all five scales.
- Sample projects, activity states, and artifact relationships.
- Project/scale selection, camera history, and return paths.
- Cross-project activity preview, simulated approval/pause/resume, status updates, and pinning.
- Sample code and manuscript editing with focus-level suggestion apply/undo and manual changes.
- Theme switching and session-local retention of example state.

The state logic of the prototypes was exercised programmatically, including navigation across the sample projects, lifecycle changes, docking in the earlier Workbench, and focused edits. Full browser-based visual verification was not available in the authoring environment.

### What is not yet implemented as production behavior

- Live AI model integrations, autonomous task execution or real terminal/backend operations.
- Real project file-system synchronization, durable database persistence, worker recovery, permissions enforcement, and production-grade revision conflict management.
- A continuous freely pannable infinite spatial canvas and true geometric zoom with semantic level-of-detail thresholds.
- A unified production implementation of all earlier panels, six presets, rich editors, and the latest semantic zoom system.
- Complete accessibility testing, real-device interaction testing, performance profiling, or multi-monitor implementation.

The sample progress values, events and suggestions in the prototypes are illustrative. They must be replaced by real activity service data and verified changesets in production.

## 18. Open decisions for the implementation team

- Final product name, branding, iconography and detailed information architecture.
- Desktop-first scope versus equivalent browser/WASM support, including requirements for offline/local-first access.
- Native versus web/hybrid rendering technology, text editor strategy, docking library, and spatial canvas implementation.
- Project storage model (file-based, structured database, or hybrid), external folder/repository integration, and indexing strategy.
- Agent execution model, provider configuration, process isolation, tools, review and permission policies.
- Exact semantics of continuous zoom, zoom thresholds, project-region positioning, grouping, and minimap behavior.
- How much of the portfolio and project topology is user-arranged versus automatically laid out.
- How project layouts interact with semantic scales, multiple windows, project splits, and custom extensions.
- Initial set of supported editor types, language integrations, manuscript formats, and semantic entity schemas.
- Performance budgets, resource/concurrency defaults, accessibility targets, and real-world usability test criteria.

## 19. Success definition

The design succeeds when a user can confidently move between strategic project management, autonomous task supervision, code development, creative writing, and precision editing without losing spatial orientation or editing context.

In particular, the system should make this workflow feel effortless: **keep creating in one project, notice a significant event in another, inspect or resolve it in place, drill into it only when needed, and return instantly to the original work.**

That experience — semantic zoom plus persistent, independently managed autonomous activity — is the core differentiator to preserve throughout implementation.
