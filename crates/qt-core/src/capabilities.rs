//! Host-owned capability registration and invocation checks.
//!
//! This is deliberately a policy layer, not a provider runtime.  Providers
//! receive a [`DispatchPermit`] only after the host has bound their identity,
//! scope, generation and effective grants.  The same facts are checked again
//! before accepting a reply and before committing its effects.

use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    fmt,
};

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CapabilityId(pub String);

impl From<&str> for CapabilityId {
    fn from(value: &str) -> Self {
        Self(value.to_owned())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CapabilityKind {
    Query,
    Command,
    Job,
    Stream,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Grant {
    Read,
    Propose,
    Apply,
    Execute,
    Approve,
}

pub type Grants = BTreeSet<Grant>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SchemaBounds {
    pub max_input_bytes: usize,
    pub max_output_bytes: usize,
    pub max_json_depth: usize,
    pub max_json_fields: usize,
}

impl Default for SchemaBounds {
    fn default() -> Self {
        Self {
            max_input_bytes: 64 * 1024,
            max_output_bytes: 64 * 1024,
            max_json_depth: 32,
            max_json_fields: 1_024,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapabilitySpec {
    pub id: CapabilityId,
    /// Breaking capability changes require a different major version.
    pub major_version: u16,
    pub kind: CapabilityKind,
    pub required_grants: Grants,
    pub bounds: SchemaBounds,
}

/// Host-verified facts about a provider. Do not derive these from a guest
/// envelope or a package manifest; construct them only after trust validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostBinding {
    project_id: String,
    owner_id: String,
    provider_id: String,
    generation: u64,
    publisher_grants: Grants,
    sdk_policy_grants: Grants,
    project_grants: Grants,
}

impl HostBinding {
    #[must_use]
    pub fn trusted(
        project_id: impl Into<String>,
        owner_id: impl Into<String>,
        provider_id: impl Into<String>,
        generation: u64,
        publisher_grants: Grants,
        sdk_policy_grants: Grants,
        project_grants: Grants,
    ) -> Self {
        Self {
            project_id: project_id.into(),
            owner_id: owner_id.into(),
            provider_id: provider_id.into(),
            generation,
            publisher_grants,
            sdk_policy_grants,
            project_grants,
        }
    }

    #[must_use]
    pub fn generation(&self) -> u64 {
        self.generation
    }
    #[must_use]
    pub fn provider_id(&self) -> &str {
        &self.provider_id
    }
}

/// Per-call facts derived by the host, never accepted as guest proof.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostInvocation {
    pub project_id: String,
    pub owner_id: String,
    pub generation: u64,
    pub current_revision: String,
    pub invocation_grants: Grants,
    /// Host-derived owner of the proposal being approved, if applicable.
    pub proposal_owner_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DispatchRequest {
    pub request_id: String,
    pub correlation_id: String,
    pub capability: CapabilityId,
    pub major_version: u16,
    pub expected_revision: String,
    pub requested_grants: Grants,
    pub arguments: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReturnEnvelope {
    pub request_id: String,
    pub correlation_id: String,
    pub result: Value,
}

/// An unforgeable-within-the-protocol receipt for an accepted dispatch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DispatchPermit {
    registry_id: u128,
    dispatch_nonce: u128,
    request_id: String,
    correlation_id: String,
    capability: CapabilityId,
    project_id: String,
    owner_id: String,
    generation: u64,
    expected_revision: String,
    requested_grants: Grants,
    proposal_owner_id: Option<String>,
}

impl DispatchPermit {
    #[must_use]
    pub fn request_id(&self) -> &str {
        &self.request_id
    }
    #[must_use]
    pub fn correlation_id(&self) -> &str {
        &self.correlation_id
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum CapabilityErrorCode {
    InvalidArgument,
    NotFound,
    Denied,
    RevisionConflict,
    Cancelled,
    ProtocolError,
    StaleGeneration,
    UnsupportedVersion,
    ResourceExhausted,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapabilityError {
    pub code: CapabilityErrorCode,
    pub message: String,
    pub request_id: String,
    pub correlation_id: String,
    pub retryable: bool,
}

impl fmt::Display for CapabilityError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{:?}: {}", self.code, self.message)
    }
}

impl std::error::Error for CapabilityError {}

impl CapabilityError {
    fn for_request(
        request: &DispatchRequest,
        code: CapabilityErrorCode,
        message: impl Into<String>,
    ) -> Self {
        Self {
            code,
            message: message.into(),
            request_id: request.request_id.clone(),
            correlation_id: request.correlation_id.clone(),
            retryable: false,
        }
    }
    fn for_permit(
        permit: &DispatchPermit,
        code: CapabilityErrorCode,
        message: impl Into<String>,
    ) -> Self {
        Self {
            code,
            message: message.into(),
            request_id: permit.request_id.clone(),
            correlation_id: permit.correlation_id.clone(),
            retryable: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitReceipt {
    pub request_id: String,
    pub correlation_id: String,
}

#[derive(Debug)]
pub struct CapabilityRegistry {
    registry_id: u128,
    entries: BTreeMap<CapabilityId, Entry>,
    active: BTreeMap<String, Active>,
    cancelled: BTreeSet<String>,
    cancelled_order: VecDeque<String>,
}

#[derive(Debug, Clone)]
struct Entry {
    spec: CapabilitySpec,
    binding: HostBinding,
}

/// Opaque and usable only with the original, still-live dispatch.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct BlobHandle(String);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Progress {
    pub request_id: String,
    pub correlation_id: String,
    pub sequence: u64,
    pub percent: u8,
}

#[derive(Debug)]
struct Active {
    nonce: u128,
    owner: String,
    capability: CapabilityId,
    progress: Option<Progress>,
    blobs: BTreeMap<BlobHandle, Vec<u8>>,
}
const MAX_ACTIVE: usize = 128;
const MAX_OWNER_ACTIVE: usize = 16;
const MAX_BLOB_BYTES: usize = 4 * 1024 * 1024;
const MAX_POOL_BYTES: usize = 32 * 1024 * 1024;
const CANCELLED_REQUEST_LIMIT: usize = 1_024;

impl Default for CapabilityRegistry {
    fn default() -> Self {
        Self {
            registry_id: rand::random(),
            entries: BTreeMap::new(),
            active: BTreeMap::new(),
            cancelled: BTreeSet::new(),
            cancelled_order: VecDeque::new(),
        }
    }
}

impl CapabilityRegistry {
    /// Replacing a provider is only valid with a strictly newer generation.
    pub fn register(
        &mut self,
        spec: CapabilitySpec,
        binding: HostBinding,
    ) -> Result<(), CapabilityError> {
        if spec.id.0.is_empty() || spec.major_version == 0 {
            return Err(CapabilityError {
                code: CapabilityErrorCode::InvalidArgument,
                message: "capability id and major version are required".into(),
                request_id: String::new(),
                correlation_id: String::new(),
                retryable: false,
            });
        }
        if let Some(previous) = self.entries.get(&spec.id)
            && binding.generation <= previous.binding.generation
        {
            return Err(CapabilityError {
                code: CapabilityErrorCode::StaleGeneration,
                message: "provider generation must increase".into(),
                request_id: String::new(),
                correlation_id: String::new(),
                retryable: false,
            });
        }
        self.active.retain(|_, active| active.capability != spec.id);
        self.entries
            .insert(spec.id.clone(), Entry { spec, binding });
        Ok(())
    }

    /// Cancelling an inactive request is intentionally a no-op.  Retained
    /// cancellation tombstones are bounded so a hostile caller cannot retain
    /// request ids forever.
    pub fn cancel(&mut self, request_id: &str) {
        if self.active.remove(request_id).is_none() {
            return;
        }
        if self.cancelled.insert(request_id.to_owned()) {
            self.cancelled_order.push_back(request_id.to_owned());
        }
        while self.cancelled_order.len() > CANCELLED_REQUEST_LIMIT {
            if let Some(expired) = self.cancelled_order.pop_front() {
                self.cancelled.remove(&expired);
            }
        }
    }

    pub fn dispatch(
        &mut self,
        request: &DispatchRequest,
        host: &HostInvocation,
    ) -> Result<DispatchPermit, CapabilityError> {
        if [
            &request.request_id,
            &request.correlation_id,
            &request.expected_revision,
            &request.capability.0,
        ]
        .iter()
        .any(|v| v.is_empty() || v.len() > 256)
        {
            return Err(CapabilityError::for_request(
                request,
                CapabilityErrorCode::InvalidArgument,
                "request fields must be nonempty and at most 256 bytes",
            ));
        }
        if self.active.contains_key(&request.request_id)
            || self.cancelled.contains(&request.request_id)
        {
            return Err(CapabilityError::for_request(
                request,
                CapabilityErrorCode::ProtocolError,
                "request id has already been used",
            ));
        }
        let entry = self.entries.get(&request.capability).ok_or_else(|| {
            CapabilityError::for_request(
                request,
                CapabilityErrorCode::NotFound,
                "capability is not registered",
            )
        })?;
        self.validate_host(request, host, entry)?;
        validate_json(
            &request.arguments,
            entry.spec.bounds.max_input_bytes,
            &entry.spec.bounds,
        )
        .map_err(|message| {
            CapabilityError::for_request(request, CapabilityErrorCode::InvalidArgument, message)
        })?;
        let effective = intersect([
            &entry.binding.publisher_grants,
            &entry.binding.sdk_policy_grants,
            &entry.binding.project_grants,
            &host.invocation_grants,
        ]);
        if !entry
            .spec
            .required_grants
            .is_subset(&request.requested_grants)
            || !request.requested_grants.is_subset(&effective)
        {
            return Err(CapabilityError::for_request(
                request,
                CapabilityErrorCode::Denied,
                "capability grant is not effective in this invocation",
            ));
        }
        if self.active.len() >= MAX_ACTIVE
            || self
                .active
                .values()
                .filter(|a| a.owner == host.owner_id)
                .count()
                >= MAX_OWNER_ACTIVE
        {
            let mut error = CapabilityError::for_request(
                request,
                CapabilityErrorCode::ResourceExhausted,
                "too many active requests",
            );
            error.retryable = true;
            return Err(error);
        }
        let dispatch_nonce = rand::random();
        self.active.insert(
            request.request_id.clone(),
            Active {
                nonce: dispatch_nonce,
                owner: host.owner_id.clone(),
                capability: request.capability.clone(),
                progress: None,
                blobs: BTreeMap::new(),
            },
        );
        Ok(DispatchPermit {
            registry_id: self.registry_id,
            dispatch_nonce,
            request_id: request.request_id.clone(),
            correlation_id: request.correlation_id.clone(),
            capability: request.capability.clone(),
            project_id: host.project_id.clone(),
            owner_id: host.owner_id.clone(),
            generation: host.generation,
            expected_revision: request.expected_revision.clone(),
            requested_grants: request.requested_grants.clone(),
            proposal_owner_id: host.proposal_owner_id.clone(),
        })
    }

    pub fn progress(
        &mut self,
        permit: &DispatchPermit,
        host: &HostInvocation,
        percent: u8,
    ) -> Result<Progress, CapabilityError> {
        self.validate_permit(permit, host)?;
        let active = self
            .active
            .get_mut(&permit.request_id)
            .expect("validated dispatch");
        if percent > 100
            || active
                .progress
                .as_ref()
                .is_some_and(|p| p.percent >= percent)
        {
            return Err(CapabilityError::for_permit(
                permit,
                CapabilityErrorCode::InvalidArgument,
                "progress must advance and cannot exceed 100",
            ));
        }
        let progress = Progress {
            request_id: permit.request_id.clone(),
            correlation_id: permit.correlation_id.clone(),
            sequence: active.progress.as_ref().map_or(1, |p| p.sequence + 1),
            percent,
        };
        active.progress = Some(progress.clone());
        Ok(progress)
    }

    pub fn store_blob(
        &mut self,
        permit: &DispatchPermit,
        host: &HostInvocation,
        data: Vec<u8>,
    ) -> Result<BlobHandle, CapabilityError> {
        self.validate_permit(permit, host)?;
        let total = self
            .active
            .values()
            .flat_map(|a| a.blobs.values())
            .map(Vec::len)
            .sum::<usize>();
        let active = self
            .active
            .get_mut(&permit.request_id)
            .expect("validated dispatch");
        if data.capacity() > MAX_BLOB_BYTES
            || active.blobs.len() >= 4
            || total.saturating_add(data.len()) > MAX_POOL_BYTES
        {
            return Err(CapabilityError::for_permit(
                permit,
                CapabilityErrorCode::ResourceExhausted,
                "blob budget exhausted",
            ));
        }
        let handle = BlobHandle(format!("{:032x}", rand::random::<u128>()));
        active
            .blobs
            .insert(handle.clone(), data.into_boxed_slice().into_vec());
        Ok(handle)
    }

    pub fn blob(
        &self,
        permit: &DispatchPermit,
        host: &HostInvocation,
        handle: &BlobHandle,
    ) -> Result<&[u8], CapabilityError> {
        self.validate_permit(permit, host)?;
        self.active[&permit.request_id]
            .blobs
            .get(handle)
            .map(Vec::as_slice)
            .ok_or_else(|| {
                CapabilityError::for_permit(
                    permit,
                    CapabilityErrorCode::NotFound,
                    "blob unavailable in this dispatch",
                )
            })
    }

    pub fn validate_return(
        &self,
        permit: &DispatchPermit,
        reply: &ReturnEnvelope,
        host: &HostInvocation,
    ) -> Result<(), CapabilityError> {
        self.validate_permit(permit, host)?;
        if reply.request_id != permit.request_id || reply.correlation_id != permit.correlation_id {
            return Err(CapabilityError::for_permit(
                permit,
                CapabilityErrorCode::ProtocolError,
                "reply correlation does not match dispatch",
            ));
        }
        let entry = self
            .entries
            .get(&permit.capability)
            .expect("validated permit has registered capability");
        validate_json(
            &reply.result,
            entry.spec.bounds.max_output_bytes,
            &entry.spec.bounds,
        )
        .map_err(|message| {
            CapabilityError::for_permit(permit, CapabilityErrorCode::InvalidArgument, message)
        })
    }

    pub fn commit(
        &mut self,
        permit: &DispatchPermit,
        host: &HostInvocation,
    ) -> Result<CommitReceipt, CapabilityError> {
        self.finish(permit, host)
    }

    /// Completes a read-only query or a request whose reply has been fully
    /// handled without a state-changing commit.
    pub fn finish(
        &mut self,
        permit: &DispatchPermit,
        host: &HostInvocation,
    ) -> Result<CommitReceipt, CapabilityError> {
        self.validate_permit(permit, host)?;
        self.active.remove(&permit.request_id);
        Ok(CommitReceipt {
            request_id: permit.request_id.clone(),
            correlation_id: permit.correlation_id.clone(),
        })
    }

    /// Releases a failed request after the host has recorded its failure.
    /// It deliberately does not accept a provider reply or commit any effect.
    pub fn abandon(&mut self, permit: &DispatchPermit) -> Result<(), CapabilityError> {
        if permit.registry_id != self.registry_id {
            return Err(CapabilityError::for_permit(
                permit,
                CapabilityErrorCode::ProtocolError,
                "dispatch permit belongs to another registry",
            ));
        }
        if self.active.get(&permit.request_id).map(|a| a.nonce) == Some(permit.dispatch_nonce) {
            self.active.remove(&permit.request_id);
        }
        Ok(())
    }

    fn validate_host(
        &self,
        request: &DispatchRequest,
        host: &HostInvocation,
        entry: &Entry,
    ) -> Result<(), CapabilityError> {
        if self.cancelled.contains(&request.request_id) {
            return Err(CapabilityError::for_request(
                request,
                CapabilityErrorCode::Cancelled,
                "request was cancelled",
            ));
        }
        if host.project_id != entry.binding.project_id || host.owner_id != entry.binding.owner_id {
            return Err(CapabilityError::for_request(
                request,
                CapabilityErrorCode::Denied,
                "invocation is outside the provider binding",
            ));
        }
        if host.generation != entry.binding.generation {
            return Err(CapabilityError::for_request(
                request,
                CapabilityErrorCode::StaleGeneration,
                "provider generation is no longer active",
            ));
        }
        if request.major_version != entry.spec.major_version {
            return Err(CapabilityError::for_request(
                request,
                CapabilityErrorCode::UnsupportedVersion,
                "capability major version is not supported",
            ));
        }
        if request.expected_revision != host.current_revision {
            return Err(CapabilityError::for_request(
                request,
                CapabilityErrorCode::RevisionConflict,
                "expected revision is no longer current",
            ));
        }
        if entry.spec.required_grants.contains(&Grant::Approve) {
            match host.proposal_owner_id.as_deref() {
                Some(proposal_owner) if proposal_owner != host.owner_id => {}
                _ => {
                    return Err(CapabilityError::for_request(
                        request,
                        CapabilityErrorCode::Denied,
                        "approval requires a different recorded proposal owner",
                    ));
                }
            }
        }
        Ok(())
    }

    fn validate_permit(
        &self,
        permit: &DispatchPermit,
        host: &HostInvocation,
    ) -> Result<(), CapabilityError> {
        if permit.registry_id != self.registry_id {
            return Err(CapabilityError::for_permit(
                permit,
                CapabilityErrorCode::ProtocolError,
                "dispatch permit belongs to another registry",
            ));
        }
        if self.cancelled.contains(&permit.request_id) {
            return Err(CapabilityError::for_permit(
                permit,
                CapabilityErrorCode::Cancelled,
                "request was cancelled",
            ));
        }
        if self
            .entries
            .get(&permit.capability)
            .is_some_and(|e| e.binding.generation != permit.generation)
        {
            return Err(CapabilityError::for_permit(
                permit,
                CapabilityErrorCode::StaleGeneration,
                "provider generation changed",
            ));
        }
        if self.active.get(&permit.request_id).map(|a| a.nonce) != Some(permit.dispatch_nonce) {
            return Err(CapabilityError::for_permit(
                permit,
                CapabilityErrorCode::ProtocolError,
                "dispatch permit is no longer active",
            ));
        }
        let entry = self.entries.get(&permit.capability).ok_or_else(|| {
            CapabilityError::for_permit(
                permit,
                CapabilityErrorCode::NotFound,
                "capability is not registered",
            )
        })?;
        if host.project_id != permit.project_id
            || host.owner_id != permit.owner_id
            || host.project_id != entry.binding.project_id
            || host.owner_id != entry.binding.owner_id
        {
            return Err(CapabilityError::for_permit(
                permit,
                CapabilityErrorCode::Denied,
                "invocation ownership changed",
            ));
        }
        if host.generation != permit.generation || entry.binding.generation != permit.generation {
            return Err(CapabilityError::for_permit(
                permit,
                CapabilityErrorCode::StaleGeneration,
                "provider generation changed",
            ));
        }
        if host.current_revision != permit.expected_revision {
            return Err(CapabilityError::for_permit(
                permit,
                CapabilityErrorCode::RevisionConflict,
                "expected revision is no longer current",
            ));
        }
        if entry.spec.required_grants.contains(&Grant::Approve) {
            match host.proposal_owner_id.as_deref() {
                Some(proposal_owner)
                    if proposal_owner != host.owner_id
                        && Some(proposal_owner) == permit.proposal_owner_id.as_deref() => {}
                _ => {
                    return Err(CapabilityError::for_permit(
                        permit,
                        CapabilityErrorCode::Denied,
                        "approval ownership is no longer valid",
                    ));
                }
            }
        }
        let effective = intersect([
            &entry.binding.publisher_grants,
            &entry.binding.sdk_policy_grants,
            &entry.binding.project_grants,
            &host.invocation_grants,
        ]);
        if !entry
            .spec
            .required_grants
            .is_subset(&permit.requested_grants)
            || !permit.requested_grants.is_subset(&effective)
        {
            return Err(CapabilityError::for_permit(
                permit,
                CapabilityErrorCode::Denied,
                "capability grant is no longer effective",
            ));
        }
        Ok(())
    }
}

fn intersect<'a>(sets: impl IntoIterator<Item = &'a Grants>) -> Grants {
    let mut sets = sets.into_iter();
    let Some(first) = sets.next() else {
        return Grants::new();
    };
    sets.fold(first.clone(), |grants, next| {
        grants.intersection(next).cloned().collect()
    })
}

fn validate_json(value: &Value, max_bytes: usize, bounds: &SchemaBounds) -> Result<(), String> {
    let mut fields = 0;
    check_json(value, 0, bounds, &mut fields)?;
    if serde_json::to_vec(value)
        .map_err(|_| "value is not JSON")?
        .len()
        > max_bytes
    {
        return Err("payload exceeds schema byte bound".into());
    }
    Ok(())
}

fn check_json(
    value: &Value,
    depth: usize,
    bounds: &SchemaBounds,
    fields: &mut usize,
) -> Result<(), String> {
    if depth > bounds.max_json_depth {
        return Err("payload exceeds schema depth bound".into());
    }
    match value {
        Value::Array(values) => {
            for value in values {
                *fields += 1;
                if *fields > bounds.max_json_fields {
                    return Err("payload exceeds schema field bound".into());
                }
                check_json(value, depth + 1, bounds, fields)?;
            }
        }
        Value::Object(values) => {
            for value in values.values() {
                *fields += 1;
                if *fields > bounds.max_json_fields {
                    return Err("payload exceeds schema field bound".into());
                }
                check_json(value, depth + 1, bounds, fields)?;
            }
        }
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn grants(values: &[Grant]) -> Grants {
        values.iter().cloned().collect()
    }
    fn setup() -> (CapabilityRegistry, DispatchRequest, HostInvocation) {
        let all = grants(&[Grant::Read, Grant::Propose]);
        let mut registry = CapabilityRegistry::default();
        registry
            .register(
                CapabilitySpec {
                    id: "documents.propose-edit".into(),
                    major_version: 1,
                    kind: CapabilityKind::Command,
                    required_grants: grants(&[Grant::Propose]),
                    bounds: SchemaBounds::default(),
                },
                HostBinding::trusted(
                    "north",
                    "alice",
                    "builtin.documents",
                    4,
                    all.clone(),
                    all.clone(),
                    all.clone(),
                ),
            )
            .unwrap();
        let request = DispatchRequest {
            request_id: "req-1".into(),
            correlation_id: "trace-1".into(),
            capability: "documents.propose-edit".into(),
            major_version: 1,
            expected_revision: "rev-1".into(),
            requested_grants: grants(&[Grant::Propose]),
            arguments: json!({"text": "draft"}),
        };
        let host = HostInvocation {
            project_id: "north".into(),
            owner_id: "alice".into(),
            generation: 4,
            current_revision: "rev-1".into(),
            invocation_grants: all,
            proposal_owner_id: None,
        };
        (registry, request, host)
    }

    #[test]
    fn blob_scope_and_progress_end_at_cancellation() {
        let (mut registry, mut request, host) = setup();
        let first = registry.dispatch(&request, &host).unwrap();
        let handle = registry.store_blob(&first, &host, vec![7, 8]).unwrap();
        request.request_id = "another".into();
        let second = registry.dispatch(&request, &host).unwrap();
        assert!(registry.blob(&second, &host, &handle).is_err());
        assert_eq!(registry.blob(&first, &host, &handle).unwrap(), &[7, 8]);
        assert_eq!(registry.progress(&first, &host, 20).unwrap().sequence, 1);
        assert!(registry.progress(&first, &host, 19).is_err());
        assert_eq!(registry.progress(&first, &host, 61).unwrap().sequence, 2);
        registry.cancel(first.request_id());
        assert_eq!(
            registry.blob(&first, &host, &handle).unwrap_err().code,
            CapabilityErrorCode::Cancelled
        );
        assert!(registry.progress(&first, &host, 100).is_err());
    }

    #[test]
    fn active_budget_recovers_when_requests_are_abandoned() {
        let (mut registry, mut request, host) = setup();
        let mut permits = Vec::new();
        for i in 0..MAX_OWNER_ACTIVE {
            request.request_id = i.to_string();
            permits.push(registry.dispatch(&request, &host).unwrap());
        }
        request.request_id = "overflow".into();
        assert!(registry.dispatch(&request, &host).unwrap_err().retryable);
        registry.abandon(&permits[0]).unwrap();
        assert!(registry.dispatch(&request, &host).is_ok());
    }

    #[test]
    fn denies_cross_project_before_provider_dispatch() {
        let (mut registry, request, mut host) = setup();
        host.project_id = "south".into();
        let error = registry.dispatch(&request, &host).unwrap_err();
        assert_eq!(error.code, CapabilityErrorCode::Denied);
        assert_eq!(error.correlation_id, "trace-1");
    }

    #[test]
    fn grant_intersection_cannot_be_escalated_by_request() {
        let (mut registry, mut request, host) = setup();
        request.requested_grants.insert(Grant::Approve);
        assert_eq!(
            registry.dispatch(&request, &host).unwrap_err().code,
            CapabilityErrorCode::Denied
        );
    }

    #[test]
    fn required_grant_must_be_explicitly_requested_and_stays_effective() {
        let (mut registry, mut request, host) = setup();
        request.requested_grants = grants(&[Grant::Read]);
        assert_eq!(
            registry.dispatch(&request, &host).unwrap_err().code,
            CapabilityErrorCode::Denied
        );

        let (mut registry, request, host) = setup();
        let permit = registry.dispatch(&request, &host).unwrap();
        let revoked = HostInvocation {
            invocation_grants: grants(&[Grant::Read]),
            ..host
        };
        let reply = ReturnEnvelope {
            request_id: request.request_id.clone(),
            correlation_id: request.correlation_id.clone(),
            result: json!({}),
        };
        assert_eq!(
            registry
                .validate_return(&permit, &reply, &revoked)
                .unwrap_err()
                .code,
            CapabilityErrorCode::Denied
        );
        registry.abandon(&permit).unwrap();
    }

    #[test]
    fn stale_revision_is_rejected_at_dispatch_return_and_commit() {
        let (mut registry, request, host) = setup();
        assert_eq!(
            registry
                .dispatch(
                    &request,
                    &HostInvocation {
                        current_revision: "rev-2".into(),
                        ..host.clone()
                    }
                )
                .unwrap_err()
                .code,
            CapabilityErrorCode::RevisionConflict
        );
        let permit = registry.dispatch(&request, &host).unwrap();
        let stale = HostInvocation {
            current_revision: "rev-2".into(),
            ..host
        };
        let reply = ReturnEnvelope {
            request_id: "req-1".into(),
            correlation_id: "trace-1".into(),
            result: json!({"proposal": "p"}),
        };
        assert_eq!(
            registry
                .validate_return(&permit, &reply, &stale)
                .unwrap_err()
                .code,
            CapabilityErrorCode::RevisionConflict
        );
        assert_eq!(
            registry.commit(&permit, &stale).unwrap_err().code,
            CapabilityErrorCode::RevisionConflict
        );
        registry.abandon(&permit).unwrap();
    }

    #[test]
    fn self_approval_is_denied_even_with_an_approve_grant() {
        let all = grants(&[Grant::Approve]);
        let mut registry = CapabilityRegistry::default();
        registry
            .register(
                CapabilitySpec {
                    id: "decisions.approve".into(),
                    major_version: 1,
                    kind: CapabilityKind::Command,
                    required_grants: all.clone(),
                    bounds: SchemaBounds::default(),
                },
                HostBinding::trusted(
                    "north",
                    "alice",
                    "builtin.decisions",
                    1,
                    all.clone(),
                    all.clone(),
                    all.clone(),
                ),
            )
            .unwrap();
        let request = DispatchRequest {
            request_id: "req-approve".into(),
            correlation_id: "trace-approve".into(),
            capability: "decisions.approve".into(),
            major_version: 1,
            expected_revision: "rev-1".into(),
            requested_grants: all.clone(),
            arguments: json!({}),
        };
        let host = HostInvocation {
            project_id: "north".into(),
            owner_id: "alice".into(),
            generation: 1,
            current_revision: "rev-1".into(),
            invocation_grants: all,
            proposal_owner_id: Some("alice".into()),
        };
        assert_eq!(
            registry.dispatch(&request, &host).unwrap_err().code,
            CapabilityErrorCode::Denied
        );
    }

    #[test]
    fn permits_are_registry_scoped_and_commits_are_one_shot() {
        let (mut registry, request, host) = setup();
        let permit = registry.dispatch(&request, &host).unwrap();
        assert_eq!(
            CapabilityRegistry::default()
                .finish(&permit, &host)
                .unwrap_err()
                .code,
            CapabilityErrorCode::ProtocolError
        );
        registry.finish(&permit, &host).unwrap();
        let replacement = registry.dispatch(&request, &host).unwrap();
        assert_eq!(
            registry.commit(&permit, &host).unwrap_err().code,
            CapabilityErrorCode::ProtocolError
        );
        registry.abandon(&replacement).unwrap();
    }

    #[test]
    fn cancellation_and_replaced_generation_reject_late_results() {
        let (mut registry, request, host) = setup();
        let permit = registry.dispatch(&request, &host).unwrap();
        registry.cancel("req-1");
        assert_eq!(
            registry.commit(&permit, &host).unwrap_err().code,
            CapabilityErrorCode::Cancelled
        );
        let (mut registry, request, host) = setup();
        let permit = registry.dispatch(&request, &host).unwrap();
        let all = grants(&[Grant::Read, Grant::Propose]);
        registry
            .register(
                CapabilitySpec {
                    id: "documents.propose-edit".into(),
                    major_version: 1,
                    kind: CapabilityKind::Command,
                    required_grants: grants(&[Grant::Propose]),
                    bounds: SchemaBounds::default(),
                },
                HostBinding::trusted(
                    "north",
                    "alice",
                    "builtin.documents",
                    5,
                    all.clone(),
                    all.clone(),
                    all,
                ),
            )
            .unwrap();
        assert_eq!(
            registry.commit(&permit, &host).unwrap_err().code,
            CapabilityErrorCode::StaleGeneration
        );
    }
}
