//! A desktop save is an explicit local edit. Its binding carries Apply only.
//! The registry sees revision evidence, never the document or a guest path.
use crate::{
    artifacts::ContentRevision,
    capabilities::{
        CapabilityError, CapabilityKind, CapabilityRegistry, CapabilitySpec, DispatchPermit,
        DispatchRequest, Grant, Grants, HostBinding, HostInvocation, ReturnEnvelope, SchemaBounds,
    },
    projects::incarnation_key,
};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    path::Path,
    sync::{Mutex, MutexGuard},
};

const SAVE: &str = "workspace.save-document@1";
const HUMAN: &str = "host.local-user";

#[derive(Debug)]
pub(super) struct Policy(Mutex<CapabilityRegistry>);

impl Policy {
    pub(super) fn new(root: &Path) -> Result<Self, CapabilityError> {
        let mut registry = CapabilityRegistry::default();
        let grants = Grants::from([Grant::Apply]);
        registry.register(
            CapabilitySpec {
                id: SAVE.into(),
                major_version: 1,
                kind: CapabilityKind::Command,
                required_grants: grants.clone(),
                bounds: SchemaBounds::default(),
            },
            HostBinding::trusted(
                incarnation_key(root),
                HUMAN,
                "qt.editor",
                1,
                grants.clone(),
                grants.clone(),
                grants,
            ),
        )?;
        Ok(Self(Mutex::new(registry)))
    }

    fn lock(&self) -> MutexGuard<'_, CapabilityRegistry> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(super) fn begin(
        &self,
        root: &Path,
        path: &Path,
        expected: &str,
        current: &str,
    ) -> Result<SavePermit<'_>, CapabilityError> {
        let invocation = context(root, current);
        let request = DispatchRequest {
            request_id: format!("save-{:032x}", rand::random::<u128>()),
            correlation_id: format!("{:x}", Sha256::digest(path.as_os_str().as_encoded_bytes())),
            capability: SAVE.into(),
            major_version: 1,
            expected_revision: ContentRevision::from_contents(expected).to_string(),
            requested_grants: invocation.invocation_grants.clone(),
            arguments: json!({}),
        };
        let permit = self.lock().dispatch(&request, &invocation)?;
        Ok(SavePermit {
            policy: self,
            permit,
        })
    }
}

fn context(root: &Path, current: &str) -> HostInvocation {
    HostInvocation {
        project_id: incarnation_key(root),
        owner_id: HUMAN.into(),
        generation: 1,
        current_revision: ContentRevision::from_contents(current).to_string(),
        invocation_grants: Grants::from([Grant::Apply]),
        proposal_owner_id: None,
    }
}

pub(super) struct SavePermit<'a> {
    policy: &'a Policy,
    permit: DispatchPermit,
}

impl SavePermit<'_> {
    pub(super) fn commit(
        self,
        root: &Path,
        current: &str,
        proposed: &str,
    ) -> Result<(), CapabilityError> {
        let reply = ReturnEnvelope {
            request_id: self.permit.request_id().into(),
            correlation_id: self.permit.correlation_id().into(),
            result: json!({"revision":ContentRevision::from_contents(proposed)}),
        };
        let host = context(root, current);
        let mut registry = self.policy.lock();
        registry.validate_return(&self.permit, &reply, &host)?;
        registry.commit(&self.permit, &host)?;
        Ok(())
    }
}

impl Drop for SavePermit<'_> {
    fn drop(&mut self) {
        // Covers every staging error, including I/O failures. A committed
        // permit is already absent and abandon then has no effect.
        let _ = self.policy.lock().abandon(&self.permit);
    }
}
