//! Extension host per conversation. The desktop app keeps several threads
//! of a project alive at once; an extension call made while a thread's hook
//! runs or a scoped tool executes stays with its owner. Unscoped commands
//! start on the shown thread. A released owner cannot fall back to it.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};

use qt_core::engine::Delivery;
use qt_core::harness::hooks::hook_session;
use qt_core::harness::{CompactionResult, ContextUsage};
use qt_core::message::{AgentMessage, ContentBlock, CustomMessage};
use qt_core::provider::{ThinkingLevel, ToolSpec};
use qt_extensions::host::{ConversationHost, ExtensionHost};
use serde_json::Value;

/// Routes [`ExtensionHost`] calls to the host of the calling conversation.
#[derive(Default)]
pub struct ThreadHosts {
    shown: RwLock<Option<String>>,
    hosts: RwLock<HashMap<String, Arc<ConversationHost>>>,
}

impl ThreadHosts {
    /// Add (or replace) the host of `session_id` and make it the shown one.
    pub fn show(&self, session_id: &str, host: ConversationHost) {
        self.hosts
            .write()
            .expect("hosts lock")
            .insert(session_id.to_string(), Arc::new(host));
        *self.shown.write().expect("hosts lock") = Some(session_id.to_string());
    }

    /// Drop the host of a conversation that ended (the shown one stays).
    pub fn release(&self, session_id: &str) {
        if self.shown.read().expect("hosts lock").as_deref() == Some(session_id) {
            return;
        }
        self.hosts.write().expect("hosts lock").remove(session_id);
    }

    pub fn len(&self) -> usize {
        self.hosts.read().expect("hosts lock").len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The host for the current call: the conversation whose hook is
    /// running, else the shown one.
    fn pick(&self) -> Option<Arc<ConversationHost>> {
        let hosts = self.hosts.read().expect("hosts lock");
        let owner = hook_session().or_else(|| self.shown_session())?;
        hosts.get(&owner).cloned()
    }

    fn with<R>(&self, f: impl FnOnce(&ConversationHost) -> R, none: impl FnOnce() -> R) -> R {
        match self.pick() {
            Some(host) => f(&host),
            None => none(),
        }
    }
}

const NO_SESSION: &str = "No active session";

impl ExtensionHost for ThreadHosts {
    fn accepts_session(&self, id: &str) -> bool {
        self.hosts.read().expect("hosts lock").contains_key(id)
    }
    fn shown_session(&self) -> Option<String> {
        self.shown.read().expect("hosts lock").clone()
    }
    fn cwd(&self) -> PathBuf {
        self.with(|h| h.cwd(), PathBuf::new)
    }
    fn session_name(&self) -> Option<String> {
        self.with(|h| h.session_name(), || None)
    }
    fn set_session_name(&self, name: &str) -> Result<(), String> {
        self.with(|h| h.set_session_name(name), || Err(NO_SESSION.into()))
    }
    fn append_entry(&self, custom_type: &str, data: Value) -> Result<(), String> {
        self.with(
            |h| h.append_entry(custom_type, data),
            || Err(NO_SESSION.into()),
        )
    }
    fn set_label(&self, entry_id: &str, label: Option<&str>) -> Result<(), String> {
        self.with(|h| h.set_label(entry_id, label), || Err(NO_SESSION.into()))
    }
    fn send_message(
        &self,
        message: CustomMessage,
        delivery: Delivery,
        trigger_turn: bool,
    ) -> Result<(), String> {
        self.with(
            |h| h.send_message(message, delivery, trigger_turn),
            || Err(NO_SESSION.into()),
        )
    }
    fn send_user_message(
        &self,
        content: Vec<ContentBlock>,
        delivery: Delivery,
    ) -> Result<(), String> {
        self.with(
            |h| h.send_user_message(content, delivery),
            || Err(NO_SESSION.into()),
        )
    }
    fn active_tools(&self) -> Vec<String> {
        self.with(|h| h.active_tools(), Vec::new)
    }
    fn all_tools(&self) -> Vec<ToolSpec> {
        self.with(|h| h.all_tools(), Vec::new)
    }
    fn set_active_tools(&self, names: &[String]) -> Result<(), String> {
        self.with(|h| h.set_active_tools(names), || Err(NO_SESSION.into()))
    }
    fn thinking_level(&self) -> String {
        self.with(|h| h.thinking_level(), String::new)
    }
    fn set_thinking_level(&self, level: ThinkingLevel) -> Result<(), String> {
        self.with(|h| h.set_thinking_level(level), || Err(NO_SESSION.into()))
    }
    fn set_model(&self, provider: &str, id: &str) -> Result<bool, String> {
        self.with(|h| h.set_model(provider, id), || Err(NO_SESSION.into()))
    }
    fn model(&self) -> Option<Value> {
        self.with(|h| h.model(), || None)
    }
    fn find_model(&self, provider: &str, id: &str) -> Option<Value> {
        self.with(|h| h.find_model(provider, id), || None)
    }
    fn model_catalog(&self) -> Value {
        self.with(|h| h.model_catalog(), || Value::Null)
    }
    fn system_prompt(&self) -> String {
        self.with(|h| h.system_prompt(), String::new)
    }
    fn context_usage(&self) -> Option<ContextUsage> {
        self.with(|h| h.context_usage(), || None)
    }
    fn context_messages(&self) -> Vec<AgentMessage> {
        self.with(|h| h.context_messages(), Vec::new)
    }
    fn compact(&self, custom_instructions: Option<&str>) -> Result<CompactionResult, String> {
        self.with(
            |h| h.compact(custom_instructions),
            || Err(NO_SESSION.into()),
        )
    }
    fn is_idle(&self) -> bool {
        self.with(|h| h.is_idle(), || true)
    }
    fn has_pending_messages(&self) -> bool {
        self.with(|h| h.has_pending_messages(), || false)
    }
    fn abort(&self) {
        self.with(|h| h.abort(), || ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use qt_core::harness::SessionEvent;
    use qt_core::{AgentHome, Engine};
    use std::sync::Mutex;

    #[test]
    fn calls_from_a_threads_hooks_go_to_that_thread() {
        let dir = tempfile::tempdir().unwrap();
        let engine = Engine::new(AgentHome::new(dir.path().join("home")), dir.path()).unwrap();
        let a = engine.new_conversation(None);
        let b = engine.new_conversation(None);
        a.set_name("thread a").unwrap();
        b.set_name("thread b").unwrap();
        let hosts = Arc::new(ThreadHosts::default());
        hosts.show(&a.session_id(), ConversationHost::new(a.clone()));
        hosts.show(&b.session_id(), ConversationHost::new(b.clone()));
        // Outside hooks: the shown thread (b).
        assert_eq!(hosts.session_name().as_deref(), Some("thread b"));
        let seen = Arc::new(Mutex::new(None));
        let (router, log) = (hosts.clone(), seen.clone());
        engine
            .hooks()
            .add_session_listener(Arc::new(move |e: &SessionEvent| {
                if matches!(e, SessionEvent::Shutdown { .. }) {
                    *log.lock().unwrap() = router.session_name();
                }
            }));
        a.shutdown();
        assert_eq!(seen.lock().unwrap().as_deref(), Some("thread a"));
        // The shown host stays; another one can be released.
        hosts.release(&b.session_id());
        hosts.release(&a.session_id());
        assert_eq!(hosts.len(), 1);
        assert_eq!(hosts.session_name().as_deref(), Some("thread b"));
    }
}
