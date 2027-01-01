//! Composition-root checks that do not need a model server.

use std::path::Path;
use std::time::Duration;

use qt_core::slash::SlashCommandSource;
use qt_runtime::{AttachOptions, RunMode, Runtime, RuntimeOptions};
use serde_json::json;

fn setup(
    settings: serde_json::Value,
) -> (tempfile::TempDir, std::path::PathBuf, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let work = dir.path().join("work");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&work).unwrap();
    std::fs::write(home.join("settings.json"), settings.to_string()).unwrap();
    (dir, home, work)
}

fn options(home: &Path, work: &Path, mode: RunMode) -> RuntimeOptions {
    RuntimeOptions {
        agent_home: Some(home.to_path_buf()),
        mode,
        child_executable: Some("/nonexistent/qt-cli".into()),
        ..RuntimeOptions::new(work)
    }
}

const SCRIPT: &str = r#"
fn activate() {
    registerCommand("hello", "Hello", "Say hello");
    registerTool(#{ name: "echo_ext", description: "Echo" });
    registerFlag("plan", "boolean", false, "Plan mode");
}
fn command_hello(args) { #{ text: "hello " + args.args } }
fn tool_echo_ext(args) { "ok" }
"#;

#[test]
fn extension_tool_names_its_own_session_even_when_another_is_shown() {
    let (_dir, home, work) = setup(json!({}));
    let script = work.join("session.rhai");
    std::fs::write(
        &script,
        r#"
        fn activate() {
            registerTool(#{ name: "name_thread", description: "Name the thread",
                parameters: #{ type: "object", properties: #{} } });
        }
        fn tool_name_thread(args) {
            pi::setSessionName(#{ name: "renamed by tool" });
            "named"
        }
    "#,
    )
    .unwrap();
    let mut opts = options(&home, &work, RunMode::Interactive);
    opts.extensions = vec![script.to_string_lossy().into_owned()];
    let runtime = Runtime::build(opts).unwrap();
    let a = runtime.engine().new_conversation(None);
    let b = runtime.engine().new_conversation(None);
    a.set_name("A").unwrap();
    b.set_name("B").unwrap();
    runtime.attach(&a, AttachOptions::default());
    runtime.attach(&b, AttachOptions::default());
    let session = a.session_id();
    let execute = || {
        let engine = runtime.engine();
        let ctx = engine
            .tool_environment(None)
            .context(&work)
            .with_session(Some(&session));
        engine.block_on(engine.tools().execute("name_thread", json!({}), ctx))
    };
    let result = execute();
    assert!(!result.is_error, "{}", result.text_content());
    assert_eq!(a.name().as_deref(), Some("renamed by tool"));
    assert_eq!(b.name().as_deref(), Some("B"));
    a.shutdown();
    let result = execute();
    assert!(result.is_error, "released session unexpectedly succeeded");
    assert_eq!(b.name().as_deref(), Some("B"));
    runtime.shutdown(Duration::from_secs(2));
}

#[test]
fn forwarded_rhai_call_restores_the_session_of_the_waiting_command() {
    use qt_core::harness::hooks::with_hook_session;
    use qt_extensions::{Extensions, script::pump_while, ui::ExtensionUi};
    use std::sync::Arc;

    struct Forward(Extensions, String);
    impl ExtensionUi for Forward {
        fn confirm(&self, _: &str, _: &str, _: Option<Duration>) -> bool {
            // A owns the busy interpreter. B submits a call from another
            // thread, which the interpreter must execute on A's thread.
            pump_while(|| {
                with_hook_session(Some(&self.1), || {
                    self.0.run_command("rename", "nested").unwrap();
                })
            });
            true
        }
    }
    let (_dir, home, work) = setup(json!({}));
    let script = work.join("forward.rhai");
    std::fs::write(
        &script,
        r#"
        fn activate() {
            registerCommand("waiter", "Wait", "Wait for nested command");
            registerCommand("rename", "Rename", "Rename the session");
        }
        fn command_waiter(args) {
            ctx::ui::confirm(#{title: "Wait", message: "Proceed?"});
            pi::setSessionName(#{ name: "outer" });
        }
        fn command_rename(args) { pi::setSessionName(#{ name: args.args }); }
    "#,
    )
    .unwrap();
    let mut opts = options(&home, &work, RunMode::Interactive);
    opts.extensions = vec![script.to_string_lossy().into_owned()];
    let runtime = Runtime::build(opts).unwrap();
    let a = runtime.engine().new_conversation(None);
    let b = runtime.engine().new_conversation(None);
    let ext = runtime.extensions();
    ext.set_ui(Arc::new(Forward(ext.clone(), b.session_id())));
    with_hook_session(Some(&a.session_id()), || ext.run_command("waiter", "")).unwrap();
    ext.set_ui(Arc::new(qt_extensions::ui::HeadlessUi));
    assert_eq!(b.name().as_deref(), Some("nested"));
    assert_eq!(a.name().as_deref(), Some("outer"));
    ext.run_command("rename", "shown").unwrap();
    assert_eq!(b.name().as_deref(), Some("shown"));
    runtime.shutdown(Duration::from_secs(2));
}

#[test]
fn shutting_down_a_project_releases_its_engine() {
    let (_dir, home, work) = setup(json!({"memory": {"enabled": true}}));
    let runtime = Runtime::build(options(&home, &work, RunMode::Interactive)).unwrap();
    let weak_engine = runtime.engine().downgrade();
    let previous = runtime.engine().new_conversation(None);
    let thread = runtime.engine().new_conversation(None);
    assert!(runtime.active_conversation().is_some());
    runtime.start_background_services();
    previous.shutdown();
    drop(previous);
    drop(thread);

    runtime.shutdown(Duration::from_secs(1));
    drop(runtime);
    assert!(weak_engine.upgrade().is_none());
}

#[test]
fn builds_every_subsystem_and_binds_conversations() {
    let (_dir, home, work) = setup(json!({
        "memory": {"enabled": true},
        "ollama": {"instances": [{"id": "mock", "baseUrl": "http://127.0.0.1:1", "models": [{"name": "m"}]}]},
    }));
    std::fs::write(work.join("ext.rhai"), SCRIPT).unwrap();
    let mut opts = options(&home, &work, RunMode::Print);
    opts.extensions = vec![work.join("ext.rhai").to_string_lossy().into_owned()];
    opts.extension_flags = vec!["--plan".into(), "message".into()];
    opts.model = Some("ollama:mock/m:high".into());
    let runtime = Runtime::build(opts).unwrap();
    assert_eq!(runtime.extra_messages(), ["message"]);
    assert_eq!(runtime.extensions().flag_value("plan"), json!(true));

    let names = runtime.tool_names();
    for expected in [
        "read",
        "index",
        "symbol",
        "subagent",
        "memory_recall",
        "echo_ext",
    ] {
        assert!(
            names.iter().any(|n| n == expected),
            "missing {expected}: {names:?}"
        );
    }
    let registry = runtime.engine().slash_commands();
    let hello = registry
        .find("hello")
        .expect("extension command registered");
    assert_eq!(hello.source, SlashCommandSource::Extension);
    assert_eq!(
        runtime.run_extension_command("hello", "you").unwrap(),
        ["hello you"]
    );
    assert_eq!(runtime.engine().extensions_info().len(), 1);

    let (model, thinking) = runtime.selected_model().unwrap();
    assert_eq!(model.to_string(), "ollama:mock/m");
    assert_eq!(thinking, Some(qt_core::provider::ThinkingLevel::High));

    let conversation = runtime
        .engine()
        .new_ephemeral_conversation(runtime.startup_model());
    runtime.apply_startup_selection(&conversation);
    runtime.attach(&conversation, AttachOptions::default());
    assert!(runtime.subagents().coordinator().is_some());
    assert_eq!(
        runtime.active_conversation().unwrap().session_id(),
        conversation.session_id()
    );
    // /context memory comes from the memory runtime.
    let lines = runtime.engine().memory_context_lines().unwrap();
    assert_eq!(
        lines,
        ["- no augmentation has been prepared in this projection"]
    );
    runtime.shutdown(Duration::from_secs(5));
}

#[test]
fn reviewed_delegation_requires_the_original_session_and_live_permission() {
    let (_dir, home, work) = setup(json!({}));
    let runtime = Runtime::build(options(&home, &work, RunMode::Interactive)).unwrap();
    let original = runtime.engine().new_ephemeral_conversation(None);
    let session = original.session_id();
    let bound = || runtime.subagents().reviewed_tool(&original, &session);
    assert!(bound().is_some());
    let other = runtime.engine().new_ephemeral_conversation(None);
    assert!(
        runtime
            .subagents()
            .reviewed_tool(&other, &session)
            .is_none()
    );
    original.set_active_tools(&["read".into()]).unwrap();
    assert!(bound().is_none());
    original.set_active_tools(&["subagent".into()]).unwrap();
    assert!(bound().is_some());
    runtime.subagents().release(runtime.engine(), &session);
    assert!(bound().is_none());
    runtime.shutdown(Duration::from_secs(5));
}

#[test]
fn interactive_runtimes_bind_new_conversations_and_respect_flags() {
    let (_dir, home, work) = setup(json!({}));
    let mut opts = options(&home, &work, RunMode::Interactive);
    opts.no_builtin_tools = true;
    opts.no_memory = true;
    let runtime = Runtime::build(opts).unwrap();
    assert!(runtime.memory().is_none());
    assert!(
        runtime.tool_names().is_empty(),
        "{:?}",
        runtime.tool_names()
    );
    let conversation = runtime.engine().new_ephemeral_conversation(None);
    assert_eq!(
        runtime.active_conversation().unwrap().session_id(),
        conversation.session_id(),
        "the conversation listener attached it"
    );
    runtime.start_background_services();
    runtime.start_background_services();
    assert!(runtime.index_service().status().running);
    runtime.shutdown(Duration::from_secs(5));

    let mut bad = options(&home, &work, RunMode::Print);
    bad.extension_flags = vec!["--nope".into()];
    assert_eq!(
        Runtime::build(bad).unwrap_err().to_string(),
        "Unknown option: --nope"
    );
    let mut bad = options(&home, &work, RunMode::Print);
    bad.model = Some("nothing-like-this".into());
    assert!(
        Runtime::build(bad)
            .unwrap_err()
            .to_string()
            .starts_with("unknown model selection: nothing-like-this")
    );
}

#[test]
fn package_skills_load_toggle_and_reload() {
    use qt_runtime::qt_extensions::packages::ResourceKind;
    let dir = tempfile::tempdir().unwrap();
    let pkg = dir.path().join("pkg");
    std::fs::create_dir_all(pkg.join("skills/review")).unwrap();
    std::fs::write(
        pkg.join("skills/review/SKILL.md"),
        "---\nname: pkg-review\ndescription: Review from a package\n---\nbody",
    )
    .unwrap();
    let (_root, home, work) = setup(json!({"packages": [pkg.to_string_lossy()]}));
    let mut opts = options(&home, &work, RunMode::Print);
    opts.no_memory = true;
    let runtime = Runtime::build(opts).unwrap();
    let has_skill = |runtime: &Runtime| {
        runtime
            .engine()
            .resources()
            .skills
            .skills
            .iter()
            .any(|s| s.name == "pkg-review")
    };
    assert!(has_skill(&runtime), "package skills are discovered");
    let items = runtime
        .package_resource_items(ResourceKind::Skills)
        .unwrap();
    assert_eq!(items.len(), 1);
    assert!(items[0].enabled && items[0].can_toggle);
    assert_eq!(
        runtime.toggle_package_resource(&items[0], false).unwrap(),
        "Disabled skills pkg-review."
    );
    runtime.reload();
    assert!(!has_skill(&runtime), "disabled after reload");
    let items = runtime
        .package_resource_items(ResourceKind::Skills)
        .unwrap();
    assert!(!items[0].enabled);

    // A run sink can be installed and re-binds the active conversation.
    let conversation = runtime.engine().new_ephemeral_conversation(None);
    runtime.attach(&conversation, AttachOptions::default());
    runtime.set_run_sink(Some(std::sync::Arc::new(|_events| {})));
    assert_eq!(
        runtime.active_conversation().unwrap().session_id(),
        conversation.session_id()
    );
    runtime.shutdown(Duration::from_secs(5));
}

#[test]
fn subsystem_commands_answer_without_panels() {
    let (_dir, home, work) = setup(json!({}));
    let mut opts = options(&home, &work, RunMode::Print);
    opts.no_memory = true;
    let runtime = Runtime::build(opts).unwrap();
    let conversation = runtime.engine().new_ephemeral_conversation(None);
    let run = |command: &str, args: &str| {
        let inner = runtime.clone();
        let conversation = conversation.clone();
        let (command, args) = (command.to_string(), args.to_string());
        runtime
            .engine()
            .block_on(async move {
                inner
                    .run_subsystem_command(&conversation, &command, &args)
                    .await
            })
            .lines
    };
    assert_eq!(run("mcp", "status")[2], "No MCP servers configured");
    assert_eq!(run("mcp", "setup")[0], "MCP config paths:");
    assert_eq!(run("llama", "models"), ["No llama models are configured."]);
    assert_eq!(run("llama", "select nope"), ["llama model not found: nope"]);
    assert_eq!(run("index", "bogus")[0], "unknown index command: bogus");
    assert_eq!(run("index", "status")[0], "index status");
    runtime.shutdown(Duration::from_secs(5));
}

/// A one-instance Ollama stand-in answering `/api/tags` and `/api/show`.
fn mock_ollama(models: &'static [&'static str]) -> String {
    use std::io::{BufRead as _, BufReader, Read as _, Write as _};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut request_line = String::new();
            if reader.read_line(&mut request_line).is_err() {
                continue;
            }
            let mut length = 0usize;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                    break;
                }
                if let Some((name, value)) = line.split_once(':')
                    && name.eq_ignore_ascii_case("content-length")
                {
                    length = value.trim().parse().unwrap_or(0);
                }
            }
            let mut body = vec![0u8; length];
            let _ = reader.read_exact(&mut body);
            let response = if request_line.contains("/api/tags") {
                let listed: Vec<serde_json::Value> = models
                    .iter()
                    .map(|m| json!({"name": m, "model": m}))
                    .collect();
                json!({ "models": listed })
            } else {
                json!({"capabilities": ["completion", "tools"], "model_info": {}})
            }
            .to_string();
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",
                response.len()
            );
        }
    });
    format!("http://{address}")
}

#[test]
fn bare_model_ids_resolve_against_live_local_models() {
    let base = mock_ollama(&["tiny:1b"]);
    let (_dir, home, work) = setup(json!({
        "ollama": {"instances": [{"id": "mock", "baseUrl": base}]},
    }));
    let build = |model: &str, offline: bool| {
        let mut opts = options(&home, &work, RunMode::Print);
        opts.no_memory = true;
        opts.offline = offline;
        opts.model = Some(model.into());
        Runtime::build(opts)
    };
    // `tiny:1b` is a model id with a colon, not `tiny` at thinking `1b`.
    let runtime = build("tiny:1b", false).unwrap();
    let (model, thinking) = runtime.selected_model().unwrap();
    assert_eq!(model.to_string(), "ollama:mock/tiny:1b");
    assert_eq!(thinking, None);
    runtime.shutdown(Duration::from_secs(5));

    let runtime = build("tiny:1b:high", false).unwrap();
    let (model, thinking) = runtime.selected_model().unwrap();
    assert_eq!(model.to_string(), "ollama:mock/tiny:1b");
    assert_eq!(thinking, Some(qt_core::provider::ThinkingLevel::High));
    runtime.shutdown(Duration::from_secs(5));

    // Offline runs never query the instance.
    let error = build("tiny:1b", true).unwrap_err().to_string();
    assert!(
        error.starts_with("unknown model selection: tiny"),
        "{error}"
    );
}

#[test]
fn first_codex_selection_and_scope_use_discovery() {
    use std::io::{BufRead, BufReader, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (_dir, home, work) = setup(json!({"providers":{"openai-codex":{"baseUrl":base}}}));
    std::fs::write(
        home.join("auth.json"),
        json!({"openai-codex":{
            "type":"oauth","accountId":"acct","access":"mock","refresh":"refresh","expires":i64::MAX
        }})
        .to_string(),
    )
    .unwrap();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = BufReader::new(&stream).lines();
        assert!(
            request
                .next()
                .unwrap()
                .unwrap()
                .starts_with("GET /codex/models?")
        );
        for line in request {
            if line.unwrap().is_empty() {
                break;
            }
        }
        let body = r#"{"models":[{"slug":"future-model","visibility":"list"}]}"#;
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
    });
    let mut opts = options(&home, &work, RunMode::Print);
    opts.no_memory = true;
    opts.provider = Some("openai-codex".into());
    opts.models = vec!["openai-codex/*".into()];
    let runtime = Runtime::build(opts).unwrap();
    server.join().unwrap();
    let selected = runtime.selected_model().unwrap().0;
    assert_eq!(selected.to_string(), "openai-codex/future-model");
    assert_eq!(runtime.model_scope()[0].model, selected);
    runtime.shutdown(Duration::from_secs(5));
}
