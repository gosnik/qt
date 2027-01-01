//! Memory management actions (qt addition): show, list, update and supersede
//! single memories in the runtime scope. The model tools, `/memory` and the
//! RPC `memory` command share these so their checks and output agree.
//!
//! Reads cover only the current repository scope (the runtime scope and its
//! branch and repository ancestors, never project or global-user memories)
//! and leave access counts alone. Writes are limited to the exact scope and go through
//! [`crate::service::MemoryService::apply_governed_update`], so each one is
//! atomic, records a revision and an audit event, and fails if the memory
//! changed status in between.

use serde_json::{Value, json};

use crate::error::{MemoryError, Result, invalid};
use crate::model::*;
use crate::runtime::MemoryRuntime;
use crate::scope::{repository_scope_keys, scope_key};
use crate::service::LifecycleRequest;
use crate::text::{normalize_content, redact_secrets};
use crate::tools::memory_json;

/// Default and maximum `list` page sizes.
pub const LIST_DEFAULT_LIMIT: usize = 20;
pub const LIST_MAXIMUM_LIMIT: usize = 100;
/// Default and maximum revisions returned by `show`.
pub const REVISION_DEFAULT_LIMIT: usize = 10;
pub const REVISION_MAXIMUM_LIMIT: usize = 100;

/// Tag prefixes the write policy owns; `update` keeps them in step instead of
/// letting callers add or remove them.
const RESERVED_TAG_PREFIXES: [&str; 3] = ["type:", "source:", "security:"];

pub fn reserved(tag: &str) -> bool {
    RESERVED_TAG_PREFIXES
        .iter()
        .any(|prefix| tag.trim().starts_with(prefix))
}

/// Statuses no management write may touch.
pub fn terminal(status: MemoryStatus) -> bool {
    matches!(
        status,
        MemoryStatus::Rejected
            | MemoryStatus::Expired
            | MemoryStatus::Superseded
            | MemoryStatus::Deprecated
    )
}

/// [`memory_json`] plus lifecycle links and timestamps.
pub fn memory_detail_json(memory: &MemoryEntry) -> Value {
    let mut value = memory_json(memory);
    value["scope_kind"] = json!(memory.scope.kind.as_str());
    value["superseded_by"] = json!(memory.superseded_by);
    value["replacement_id"] = json!(memory.replacement_id);
    value["created_at"] = json!(memory.created_at);
    value["updated_at"] = json!(memory.updated_at);
    value["last_accessed_at"] = json!(memory.last_accessed_at);
    value
}

fn revision_json(revision: &MemoryRevision) -> Value {
    let entry: Value = serde_json::from_str(&revision.entry_json).unwrap_or(Value::Null);
    let field = |key: &str| entry.get(key).cloned().unwrap_or(Value::Null);
    json!({
        "id": revision.id, "kind": revision.kind, "created_at": revision.created_at,
        "status": field("status"), "type": field("type"), "content": field("content"),
        "tags": field("tags"), "confidence": field("confidence"),
    })
}

fn optional_string<'a>(args: &'a Value, key: &str) -> Result<Option<&'a str>> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text)),
        Some(_) => invalid(format!("{key} must be a string")),
    }
}

fn required_string<'a>(args: &'a Value, key: &str) -> Result<&'a str> {
    optional_string(args, key)?
        .filter(|text| !text.trim().is_empty())
        .ok_or_else(|| MemoryError::invalid(format!("{key} is required")))
}

fn string_list(args: &Value, key: &str) -> Result<Vec<String>> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| {
                item.as_str().map(str::to_string).ok_or_else(|| {
                    MemoryError::invalid(format!("{key} must be an array of strings"))
                })
            })
            .collect(),
        Some(_) => invalid(format!("{key} must be an array of strings")),
    }
}

fn bounded(args: &Value, key: &str, default: usize, maximum: usize) -> Result<usize> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(value) => match value.as_u64() {
            Some(number) if (1..=maximum as u64).contains(&number) => Ok(number as usize),
            _ => invalid(format!("{key} must be from 1 to {maximum}")),
        },
    }
}

/// Returns one memory of the current repository scope with its newest
/// `revision_limit` revisions (newest first). A memory outside it gets the
/// same "not found" error as a missing one.
pub fn show(runtime: &MemoryRuntime, id: &str, revision_limit: usize) -> Result<Value> {
    if id.is_empty() {
        return invalid("memory id is required");
    }
    let scope = runtime.scope();
    let memory = runtime.memories().get(&scope, id)?;
    if !repository_scope_keys(&scope)?.contains(&scope_key(&memory.scope)?) {
        return invalid("memory not found in scope");
    }
    let revisions = runtime.memories().revisions(&scope, id)?;
    let total = revisions.len();
    Ok(json!({
        "memory": memory_detail_json(&memory),
        "revisions": revisions.iter().take(revision_limit).map(revision_json).collect::<Vec<_>>(),
        "revision_count": total,
    }))
}

/// `show` from tool/RPC arguments `{id, revision_limit?}`.
pub fn show_from_json(runtime: &MemoryRuntime, args: &Value) -> Result<Value> {
    let id = required_string(args, "id")?;
    let limit = bounded(
        args,
        "revision_limit",
        REVISION_DEFAULT_LIMIT,
        REVISION_MAXIMUM_LIMIT,
    )?;
    show(runtime, id, limit)
}

/// Browsing filter for [`list`].
#[derive(Debug, Clone, PartialEq)]
pub struct ListRequest {
    pub text: String,
    pub memory_type: Option<MemoryType>,
    /// Empty lists every live status (not rejected, expired, superseded,
    /// deprecated or dream artifacts).
    pub statuses: Vec<MemoryStatus>,
    pub tags: Vec<String>,
    pub limit: usize,
    pub offset: usize,
}

impl Default for ListRequest {
    fn default() -> Self {
        Self {
            text: String::new(),
            memory_type: None,
            statuses: Vec::new(),
            tags: Vec::new(),
            limit: LIST_DEFAULT_LIMIT,
            offset: 0,
        }
    }
}

impl ListRequest {
    /// Parses `{query?, type?, statuses?, tags?, limit?, offset?}`.
    pub fn from_json(args: &Value) -> Result<Self> {
        let offset = match args.get("offset") {
            None | Some(Value::Null) => 0,
            Some(value) => value
                .as_u64()
                .ok_or_else(|| MemoryError::invalid("offset must be a non-negative integer"))?
                as usize,
        };
        Ok(Self {
            text: optional_string(args, "query")?.unwrap_or("").to_string(),
            memory_type: optional_string(args, "type")?
                .map(MemoryType::parse)
                .transpose()?,
            statuses: string_list(args, "statuses")?
                .iter()
                .map(|status| MemoryStatus::parse(status))
                .collect::<Result<_>>()?,
            tags: string_list(args, "tags")?,
            limit: bounded(args, "limit", LIST_DEFAULT_LIMIT, LIST_MAXIMUM_LIMIT)?,
            offset,
        })
    }
}

/// Lists memories of the current repository scope, newest first (by relevance
/// first when `text` is set). Reading does not count as recall access.
pub fn list(runtime: &MemoryRuntime, request: &ListRequest) -> Result<Value> {
    if request.limit == 0 || request.limit > LIST_MAXIMUM_LIMIT {
        return invalid(format!("limit must be from 1 to {LIST_MAXIMUM_LIMIT}"));
    }
    let query = MemoryQuery {
        text: request.text.clone(),
        memory_type: request.memory_type,
        statuses: request.statuses.clone(),
        tags: request.tags.clone(),
        repository_only: true,
        // One extra row tells whether another page exists.
        limit: request.limit + 1,
        offset: request.offset,
        ..Default::default()
    };
    let mut memories = runtime.memories().query(&runtime.scope(), &query)?;
    let has_more = memories.len() > request.limit;
    memories.truncate(request.limit);
    Ok(json!({
        "memories": memories.iter().map(memory_detail_json).collect::<Vec<_>>(),
        "count": memories.len(),
        "offset": request.offset,
        "has_more": has_more,
    }))
}

/// Field edits for [`update`].
#[derive(Debug, Clone, PartialEq, Default)]
pub struct UpdateRequest {
    pub id: String,
    pub content: Option<String>,
    pub memory_type: Option<MemoryType>,
    pub confidence: Option<f64>,
    pub add_tags: Vec<String>,
    pub remove_tags: Vec<String>,
    /// Audit reason; required.
    pub reason: String,
    /// Audit actor, e.g. `agent:tool` or `user:rpc`.
    pub actor: String,
}

impl UpdateRequest {
    /// Parses `{id, content?, type?, confidence?, add_tags?, remove_tags?, reason}`.
    pub fn from_json(args: &Value, actor: &str) -> Result<Self> {
        let confidence = match args.get("confidence") {
            None | Some(Value::Null) => None,
            Some(value) => match value.as_f64() {
                Some(number) if (0.0..=1.0).contains(&number) => Some(number),
                _ => return invalid("confidence must be a number from 0 to 1"),
            },
        };
        Ok(Self {
            id: required_string(args, "id")?.to_string(),
            content: optional_string(args, "content")?.map(str::to_string),
            memory_type: optional_string(args, "type")?
                .map(MemoryType::parse)
                .transpose()?,
            confidence,
            add_tags: string_list(args, "add_tags")?,
            remove_tags: string_list(args, "remove_tags")?,
            reason: required_string(args, "reason")?.to_string(),
            actor: actor.to_string(),
        })
    }

    fn is_empty(&self) -> bool {
        self.content.is_none()
            && self.memory_type.is_none()
            && self.confidence.is_none()
            && self.add_tags.is_empty()
            && self.remove_tags.is_empty()
    }
}

/// Applies field edits to one exact-scope memory. Content and type may change
/// only while the memory is `candidate` or `hypothesis` (trusted memories are
/// replaced through a new memory and [`supersede`]); terminal memories are
/// read-only. Reserved `type:`, `source:` and `security:` tags follow the
/// write policy rather than the caller.
pub fn update(runtime: &MemoryRuntime, request: &UpdateRequest) -> Result<Value> {
    update_checked(runtime, request, None)
}

pub fn update_reviewed(
    runtime: &MemoryRuntime,
    request: &UpdateRequest,
    expected: &MemoryEntry,
) -> Result<Value> {
    if request.id != expected.id {
        return invalid("reviewed memory id mismatch");
    }
    update_checked(runtime, request, Some(expected))
}

fn update_checked(
    runtime: &MemoryRuntime,
    request: &UpdateRequest,
    expected: Option<&MemoryEntry>,
) -> Result<Value> {
    if request.id.is_empty() {
        return invalid("memory id is required");
    }
    if request.reason.trim().is_empty() {
        return invalid("memory update requires a reason");
    }
    if request.is_empty() {
        return invalid(
            "memory update requires at least one of content, type, confidence, add_tags or remove_tags",
        );
    }
    if let Some(tag) = request
        .add_tags
        .iter()
        .chain(&request.remove_tags)
        .find(|tag| reserved(tag))
    {
        return invalid(format!(
            "tag {tag} is managed by memory policy and cannot be added or removed"
        ));
    }
    let scope = runtime.scope();
    let before = runtime.memories().get(&scope, &request.id)?;
    if expected.is_some_and(|entry| entry != &before) {
        return invalid("reviewed memory changed");
    }
    if terminal(before.status) {
        return invalid(format!(
            "memory is {} and can no longer be edited",
            before.status.as_str()
        ));
    }
    let editable_body = matches!(
        before.status,
        MemoryStatus::Candidate | MemoryStatus::Hypothesis
    );
    if (request.content.is_some() || request.memory_type.is_some()) && !editable_body {
        return invalid(format!(
            "content and type of a {} memory cannot be edited; remember a replacement and supersede it",
            before.status.as_str()
        ));
    }

    let mut patch = MemoryPatch::default();
    let mut tags = before.tags.clone();
    let mut changed = Vec::new();
    if let Some(content) = &request.content {
        let mut content = normalize_content(content);
        if content.is_empty() {
            return invalid("memory content is required");
        }
        if redact_secrets(&mut content) && !tags.iter().any(|tag| tag == "security:redacted") {
            tags.push("security:redacted".into());
        }
        if content != before.content {
            patch.content = Some(content);
            changed.push("content");
        }
    }
    if let Some(memory_type) = request.memory_type.filter(|t| *t != before.memory_type) {
        patch.memory_type = Some(memory_type);
        let old = format!("type:{}", before.memory_type.as_str());
        tags.retain(|tag| *tag != old);
        tags.push(format!("type:{}", memory_type.as_str()));
        changed.push("type");
    }
    if let Some(confidence) = request
        .confidence
        .filter(|c| (*c - before.confidence).abs() > f64::EPSILON)
    {
        patch.confidence = Some(confidence);
        changed.push("confidence");
    }
    tags.retain(|tag| !request.remove_tags.contains(tag));
    for tag in &request.add_tags {
        let tag = tag.trim();
        if !tag.is_empty() && !tags.iter().any(|existing| existing == tag) {
            tags.push(tag.to_string());
        }
    }
    let mut sorted_before = before.tags.clone();
    sorted_before.sort();
    let mut sorted_after = tags.clone();
    sorted_after.sort();
    sorted_after.dedup();
    if sorted_after != sorted_before {
        patch.tags = Some(tags);
        changed.push("tags");
    }
    if changed.is_empty() {
        return Ok(json!({
            "id": before.id, "updated": false, "changed": changed,
            "memory": memory_detail_json(&before),
        }));
    }

    let audit = AuditEventWrite {
        actor: request.actor.clone(),
        action: "memory.update".into(),
        reason: request.reason.clone(),
        before_id: before.id.clone(),
        after_id: before.id.clone(),
        evidence_uri: String::new(),
        metadata_json: json!({"fields": changed}).to_string(),
    };
    let after = if let Some(expected) = expected {
        runtime
            .memories()
            .apply_reviewed_update(&scope, expected, None, patch, None, audit)?
    } else {
        runtime.memories().apply_governed_update(
            &scope,
            &before.id,
            before.status,
            patch,
            None,
            audit,
        )?
    };
    Ok(json!({
        "id": after.id, "updated": true, "changed": changed,
        "memory": memory_detail_json(&after),
    }))
}

/// Marks `id` superseded by `replacement_id` through governance (exact scope,
/// audited, `superseded_by` graph edge).
pub fn supersede(
    runtime: &MemoryRuntime,
    id: &str,
    replacement_id: &str,
    reason: &str,
    actor: &str,
) -> Result<Value> {
    if id.is_empty() || replacement_id.is_empty() {
        return invalid("memory supersede requires id and replacement_id");
    }
    if reason.trim().is_empty() {
        return invalid("memory supersede requires a reason");
    }
    let scope = runtime.scope();
    let before = runtime.memories().get(&scope, id)?;
    if terminal(before.status) {
        return invalid(format!(
            "memory is {} and cannot be superseded",
            before.status.as_str()
        ));
    }
    let replacement = runtime.memories().get(&scope, replacement_id)?;
    if terminal(replacement.status) {
        return invalid(format!(
            "replacement memory is {} and cannot replace another memory",
            replacement.status.as_str()
        ));
    }
    let after = runtime
        .governance()
        .supersede(&scope, id, replacement_id, actor, reason)?;
    Ok(json!({
        "id": after.id, "superseded": true, "replacement_id": replacement_id,
        "memory": memory_detail_json(&after),
    }))
}

/// Supersede only if both reviewed entries still match inside the write transaction.
pub fn supersede_reviewed(
    runtime: &MemoryRuntime,
    expected: &MemoryEntry,
    replacement: &MemoryEntry,
    reason: &str,
    actor: &str,
) -> Result<Value> {
    if expected.id.is_empty()
        || replacement.id.is_empty()
        || reason.trim().is_empty()
        || terminal(expected.status)
        || terminal(replacement.status)
    {
        return invalid("invalid reviewed supersede");
    }
    let mut request = LifecycleRequest::new(&expected.id, MemoryStatus::Superseded, actor, reason);
    request.replacement_id = replacement.id.clone();
    let after = runtime.governance().transition_checked(
        &runtime.scope(),
        &request,
        Some((expected, replacement)),
    )?;
    Ok(
        json!({"id": after.id, "superseded": true, "replacement_id": replacement.id,
        "memory": memory_detail_json(&after)}),
    )
}

/// `supersede` from tool/RPC arguments `{id, replacement_id, reason}`.
pub fn supersede_from_json(runtime: &MemoryRuntime, args: &Value, actor: &str) -> Result<Value> {
    supersede(
        runtime,
        required_string(args, "id")?,
        required_string(args, "replacement_id")?,
        required_string(args, "reason")?,
        actor,
    )
}
