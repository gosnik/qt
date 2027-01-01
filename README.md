# qt

A desktop coding agent written in Rust with a [Bevy](https://bevy.org) and egui interface. It
reads and edits files and runs commands in your project, streaming the model's answers
and tool calls into a native window.

qt follows the [Pi](https://github.com/earendil-works/pi-mono) coding-agent architecture
(tools, prompts, session format). The previous C++17 terminal implementation is kept for
reference under [`archived/`](archived/README.md).

## Features

- **Writing in existing projects**. Right-click a Markdown file in Explorer and choose **Add as scene**. Switch to **Write** to assign chapters and reorder them.
- **Dockable desktop** built with Bevy, bevy_egui and egui_dock. Drag tabs between groups, split a pane or float it inside the window. **Panels** restores a closed tool or resets the current layout. Each project remembers six independent arrangements.
- **Providers:** Anthropic, OpenAI, OpenRouter, and any number of Ollama instances. Models are
  discovered from each provider and chosen from a searchable picker.
- **Pi tool set:** `read`, `bash`, `edit`, `write`, `grep`, `find`, `ls`. It uses Pi's schemas,
  2000-line / 50 KB output limits and `.gitignore`-aware search.
- **Sessions** are saved as Pi v3 JSONL in `~/.qt/sessions`. You can resume them from the
  sidebar, including sessions written by the archived C++ qt.
- **Project instructions:** `AGENTS.md` / `CLAUDE.md` files from the project's ancestor
  directories, plus `~/.qt/AGENTS.md`, are added to the system prompt.
- **Headless mode:** `qt-cli` runs one prompt and streams the answer to stdout.

## Build

You need a current stable Rust toolchain from [rustup](https://rustup.rs) (developed with 1.98). On Linux, Bevy also needs the
development packages for its windowing and font stack:

```sh
sudo apt-get install build-essential pkg-config libxkbcommon-dev libxkbcommon-x11-dev \
  libwayland-dev libxcb1-dev libvulkan-dev libfontconfig-dev libfreetype-dev libssl-dev
```

macOS needs the Xcode command-line tools. Windows needs the MSVC toolchain.

```sh
cargo run --release -p qt-app            # desktop app for the current directory
cargo run --release -p qt-app -- ~/code/myproject
cargo run --release -p qt-cli -- "summarise this repository"
```

The binaries are `target/release/qt` and `target/release/qt-cli`. Both are built by the
`qt-runtime` composition root, so they share the llama.cpp provider, project index, MCP
servers, governed memory, extensions and subagents. Subagent workers, the memory
pre-handler and Dreaming run `qt-cli` children, so keep `qt-cli` next to `qt` (or set
`QT_SUBAGENT_EXECUTABLE`). In-process llama.cpp is built when its source is present
(`git submodule update --init third_party/llama.cpp` or `QT_LLAMA_CPP_DIR`).

To install, `packaging/scripts/package.sh` builds both binaries and packages them for
the host: a `.tar.gz` (with `install.sh` for `~/.local`), AppImage and `.deb` on Linux,
an unsigned `qt.app` (zipped) on macOS, and a `.zip` plus `.msi` on Windows, all in
`target/dist/`. It uses [cargo-packager](https://crates.io/crates/cargo-packager)
(`cargo install cargo-packager --version 0.11.8 --locked`); see
[`packaging/README.md`](packaging/README.md). CI (`.github/workflows/ci.yml`) runs fmt,
clippy and tests on Linux, macOS and Windows, and `.github/workflows/release.yml` builds
the same packages as workflow artifacts.

For a portable Windows ZIP built remotely on `dell`, run
`python3 packaging/scripts/build-windows.py`. See the
[Windows release instructions](packaging/README.md#portable-windows-release-from-dell).

## First run

1. Open **Panels → Settings → Accounts** and add a key for Anthropic, OpenAI or OpenRouter. Keys are
   stored in `~/.qt/auth.json` with owner-only permissions. qt also reads
   `ANTHROPIC_API_KEY`, `OPENAI_API_KEY` and `OPENROUTER_API_KEY`. A local
   [Ollama](https://ollama.com) server at `http://127.0.0.1:11434` is detected automatically.
2. Choose a provider and model under **Settings → Model**.
3. Type a request:
   - **Enter** sends.
   - **Shift+Enter** inserts a newline.
   - **Esc** stops the agent.
   - **Ctrl/Cmd+N** starts a new session.
   - **Ctrl/Cmd+O** opens a project folder.

qt can modify files and execute commands in the project directory. Use version control and
review its changes.

### Project graphs

Open **Panels → Graph** or press **Ctrl/Cmd+Shift+G**. Choose **Code calls** for indexed functions or **Story relationships** for the current project's saved `story/notes.json`. Refresh after indexing or saving notebook edits. Drag to pan, scroll to zoom and use **Fit** or **Home** to reset. Select a node and press **Enter** to open its source when available.

**Ctrl/Cmd+1** focuses the Explorer filter and **Ctrl/Cmd+2** returns to the editor. **Panels → Reduce motion** turns off animated transitions and scrolling for this project.

Use **Panels → View instances** to open a second Graph, Timeline or Canvas. Drag the tab to dock it beside another view. Each copy saves its own selection and camera. Timeline groups scenes by chapter and day. Moving a card on Canvas changes only its placement. Double-click a scene to open its Markdown source.

Press **F6** for Portfolio, **F7** for Project, **F8** for Activity, **F9** for the open artifact and **F10** for focused editing. Use **Alt+Left** and **Alt+Right** for history. These levels work independently of the selected layout.

In Portfolio, choose **Fit** to see all matching projects. At a distance each region becomes a status marker. Hover for its name and activity, or double-click to zoom in. Use **Tab** to focus a project or one of its activity and file cards. **Shift+Arrow** moves that card. Choose **List** for direct keyboard navigation, or press **Ctrl+F** (**⌘F** on macOS) and **Enter** to open a single match.

Zoom into a project to browse up to twelve cards at a time. Use the arrows beside the page number or focus one with **Tab** and press **Enter**. Each project remembers a separate page for each lens until QT closes. **Activity** includes files from loaded Explorer folders and open tabs. **Knowledge** and **Dependencies** draw links between cards on the same page. Choose **Open graph** to follow links across pages.

Use **Bookmarks → Save this view** to return to a map region, project, activity or document. Save in **Artifact** or **Focus** to remember a passage. If an edit moves a uniquely identifiable passage, QT follows it. If QT cannot verify the passage, it opens the full document with a warning. Older bookmarks still use character offsets.

[Workspace packages and SDK examples](docs/workbench-sdk.md) explain how to enable the Development and Novelist layouts for an existing project.

### SSH projects

Use **Panels → Project settings** to configure SSH and browse remote folders. Switch projects from the project menu. The remote host needs
a POSIX shell and the SFTP subsystem. Qt uses one persistent SSH connection per
open remote workspace, with separate channels for file operations and commands.
The agent's coding tools and composer `!command` run on that host. Thread history,
model connections and app settings stay on your computer. If the host has a
compatible `qt-cli`, qt starts a workspace worker automatically and uses it for
native tools and a remote index that refreshes while the project is open. Hosts
without the worker use SSH and SFTP for the coding tools. The integrated editor
is available for local projects.

### Command line

`qt-cli` runs prompts without the window and exits (`qt-cli --help` lists everything). The
desktop app is the interactive interface; `qt` takes a project directory plus the session
flags `-c`, `-r` (resume picker), `--session`, `--fork`, `--no-session` and `--session-dir`.

```sh
qt-cli -p "summarise this repository"            # print the final answer
git diff | qt-cli -p "review this diff"           # stdin becomes the prompt
qt-cli @notes.md @screenshot.png "what is wrong?" # attach files and images
qt-cli --mode json "fix the failing test"         # Pi JSON event lines (session header first)
qt-cli -c "and now the docs"                      # continue the latest session
qt-cli --model anthropic/claude-sonnet-4-5:high "plan the refactor"
qt-cli --tools read,grep,find,ls -p "review src/"  # read-only run
qt-cli --list-models sonnet                       # model table, optional fuzzy search
qt-cli --export session.jsonl out.html            # session to HTML
qt-cli install npm:@scope/pkg | remove | update | list | config
qt-cli memory status                              # governed memory commands
qt-cli serve --host 0.0.0.0 --port 4000           # headless web server (also `qt serve`)
```

`qt-cli serve` (or `qt serve` / `qt --headless`, which open no window) runs qt as a web
server: an OpenAI-compatible gateway for local inference workers (Strata, llama.cpp's
`llama-server`, image and speech servers) with exclusive GPU switching, and an agent
task API (`/run`, `/stream`, `/sessions`, `/usage`). See
[docs/headless-server.md](docs/headless-server.md).

| Flag | Meaning |
| --- | --- |
| `-p`, `--print`; `--mode text\|json` | Print the final answer, or stream Pi JSON events (exit code 1 when a run fails). JSON mode waits for persistent subagent workers and prints `subagent_event` frames |
| `--provider`, `--model <id\|provider/id[:thinking]>`, `--thinking`, `--api-key`, `--models` | Model selection (`--api-key` is used for this run only), thinking level and model scope |
| `-c`/`--continue`, `-r`/`--resume`, `--session <path\|id>`, `--fork <path\|id>`, `--no-session`, `--session-dir` | Session selection and storage |
| `-t`/`--tools a,b`, `-nt`/`--no-tools`, `-nbt`/`--no-builtin-tools`, `--no-memory` | Tool allowlist (built-in, index, memory, subagent, MCP and extension tools) and memory |
| `--system-prompt`, `--append-system-prompt`, `--skill`, `-ns`, `--prompt-template`, `-np`, `--theme`, `--no-themes`, `-nc`/`--no-context-files` | Prompt resources |
| `-e`/`--extension <file>`, `-ne`/`--no-extensions`, `--<flag>` | Extensions and the flags they register |
| `--discover-local-models <dir>`, `--offline`, `--log-file`, `--log-stderr`, `--log-level`, `-v`, `-h` | Local GGUF discovery, no network, logging (`QT_LOG_FILE`, `QT_LOG_STDERR`, `QT_LOG_LEVEL`) |

## Configuration

The agent home is `~/.qt`. Set `QT_CODING_AGENT_DIR` to use a different directory.
`settings.json` keys used by this version:

| Key | Meaning |
| --- | --- |
| `defaultProvider`, `defaultModel` | Model selected at startup |
| `maxOutputTokens` | Output budget per response (default 16384) |
| `ollama.instances[]` | `{ "id", "kind", "baseUrl", "enabled", "models" }` Ollama servers and generic OpenAI-compatible endpoints (`kind: "openai-compatible"`) |
| `providers.<id>.baseUrl` | Override the endpoint for `anthropic`, `openai` or `openrouter` |
| `gui.theme` | `"light"` or `"dark"`; unset follows the system |
| `theme` | Pi theme name (built-in `dark`/`light` or a theme file) |
| `workspaceRoot`, `allowExternalFilesystemAccess` | Workspace confinement of path tools (a project file may only narrow it) |
| `sessionDir` | Session directory (`--session-dir` and `PI_CODING_AGENT_SESSION_DIR` win) |
| `enabledModels` | Model scope for the picker (`--models` for one run) |
| `compaction.*`, `retry.*`, `steeringMode`, `followUpMode` | Auto-compaction, auto-retry and queue modes |
| `llama.*` | In-process llama.cpp: backend, context, generation, KV cache, grammar, embeddings, `models[]` |
| `mcpServers` | MCP servers (also read from `mcp.json` files) |
| `memory.*` | Governed memory (`memory.enabled`, recall, capture, pre-handler, Dreaming, retrieval) |
| `localModels.workers[]` | Supervised local inference servers (Strata, llama-server, processes, systemd units); their text models appear as `local/<id>` |
| `server.*` | `qt-cli serve`: listen address, API key, upstream proxy, agent model and routes |
| `packages` | Extension packages managed by `qt-cli install/remove/update/config` |

Other keys, for example those written by the archived C++ qt, are kept unchanged when
qt rewrites the file.

## Layout

```text
crates/qt-core        UI-agnostic runtime: config, providers, tools, agent loop, sessions,
                      slash commands, prompt resources, hooks
crates/qt-runtime     composition root: builds the engine with every subsystem, the
                      /index, /mcp, /llama, /subagent commands and package resources
crates/qt-app         Bevy + egui desktop application (binary: qt): transcript, composer,
                      panels (/index, /mcp, /llama, /subagent, /ollama, /tools, ...)
                      and the extension UI
crates/qt-cli         headless print / JSON modes and subcommands (binary: qt-cli)
crates/qt-server      headless web server: local model gateway and agent task API
crates/qt-llama       in-process llama.cpp provider: settings, GGUF discovery,
                      offload planning, sampling, runtime
crates/qt-llama-sys   llama.cpp build and bindings (third_party/llama.cpp)
crates/qt-novel       manuscript storage, story index, revisions and publishing
crates/qt-index       project index: scanner, build metadata, C/C++, Rust and
                      TypeScript/JavaScript code index, SQLite/FTS5 store, index tools
crates/qt-mcp         MCP client: config discovery, stdio/HTTP/SSE transports,
                      proxy and resource tools, sampling
crates/qt-memory      governed memory: store, recall, capture, review, Dreaming
crates/qt-extensions  extensions: discovery, Rhai runtime, JSON-RPC subprocesses,
                      packages, ctx.ui API
crates/qt-subagents   subagent definitions, the subagent tool and persistent workers
archived/             previous C++17 TUI implementation (reference only)
reference/            Pi source used as the behavioural reference (not tracked)
```

See [PLAN.md](PLAN.md) for status and remaining work, and
[docs/upstream-compatibility.md](docs/upstream-compatibility.md) for differences from Pi and
the archived qt.
