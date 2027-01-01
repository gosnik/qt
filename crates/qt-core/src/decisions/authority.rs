//! A click grants one decision, not a general right to mutate the project.
//! The tool rechecks this permit after waiting for the file commit gate.
use super::*;
use crate::{
    Conversation,
    capabilities::{
        CapabilityKind, CapabilityRegistry, CapabilitySpec, DispatchPermit, DispatchRequest, Grant,
        Grants, HostBinding, HostInvocation, ReturnEnvelope, SchemaBounds,
    },
    tools::MutationKind,
};
use serde_json::json;

const HUMAN: &str = "host.local-user";
const FILE: &str = "workspace.approve-file@1";
const COMMAND: &str = "workspace.approve-command@1";

#[derive(Default)]
pub(super) struct Policy {
    registry: CapabilityRegistry,
    project: Option<String>,
}

impl Policy {
    // One policy per engine, with a fixed project incarnation for its lifetime.
    pub(super) fn bind(&mut self, project: String) -> Result<()> {
        if let Some(bound) = &self.project {
            ensure!(bound == &project, "Project changed. Reopen the project.");
            return Ok(());
        }
        for (id, action) in [(FILE, Grant::Apply), (COMMAND, Grant::Execute)] {
            let grants = Grants::from([Grant::Approve, action]);
            self.registry.register(
                CapabilitySpec {
                    id: id.into(),
                    major_version: 1,
                    kind: CapabilityKind::Command,
                    required_grants: grants.clone(),
                    bounds: SchemaBounds::default(),
                },
                HostBinding::trusted(
                    &project,
                    HUMAN,
                    "qt.review",
                    1,
                    grants.clone(),
                    grants.clone(),
                    grants,
                ),
            )?;
        }
        self.project = Some(project);
        Ok(())
    }
}

pub(crate) struct Approval {
    conversation: Conversation,
    permit: DispatchPermit,
    changeset_id: String,
    host: HostInvocation,
}

impl Reviews {
    pub(super) fn bind_project(&self, cwd: &Path) -> Result<()> {
        let project = crate::projects::incarnation_key(cwd);
        self.state.lock().unwrap().policy.bind(project)
    }

    pub(crate) fn authorize(
        &self,
        conversation: &Conversation,
        mutation: &PendingMutation,
    ) -> Result<Option<std::sync::Arc<Approval>>> {
        let queue = conversation.engine().mutation_queue();
        self.validate(conversation, queue, &mutation.id, Some(mutation))?;
        let mut state = self.state.lock().unwrap();
        let Some(review) = state.requests.get(&mutation.id) else {
            ensure!(mutation.call_id.is_none(), "Request has no verified run");
            return Ok(None);
        };
        let (id, action) = match mutation.kind {
            MutationKind::Command => (COMMAND, Grant::Execute),
            _ => (FILE, Grant::Apply),
        };
        let host = HostInvocation {
            project_id: state
                .policy
                .project
                .clone()
                .context("Missing review project")?,
            owner_id: HUMAN.into(),
            generation: 1,
            current_revision: review.owner.version.clone(),
            invocation_grants: Grants::from([Grant::Approve, action]),
            proposal_owner_id: Some(review.owner.run.clone()),
        };
        let changeset_id = review.owner.changeset_id.clone();
        let request = DispatchRequest {
            request_id: mutation.id.clone(),
            correlation_id: review.owner.run.clone(),
            capability: id.into(),
            major_version: 1,
            expected_revision: review.owner.version.clone(),
            requested_grants: host.invocation_grants.clone(),
            arguments: json!({"tool": review.tool, "revision": review.owner.version,"changeset_id": changeset_id}),
        };
        let permit = state.policy.registry.dispatch(&request, &host)?;
        Ok(Some(std::sync::Arc::new(Approval {
            conversation: conversation.clone(),
            permit,
            changeset_id,
            host,
        })))
    }
}

impl Approval {
    pub(crate) fn changeset_id(&self) -> &str {
        &self.changeset_id
    }

    pub(crate) fn recheck(&self) -> Result<()> {
        let engine = self.conversation.engine();
        ensure!(
            crate::projects::incarnation_key(engine.cwd()) == self.host.project_id,
            "Project changed. Reopen the project."
        );
        engine.reviews().validate_thread(
            &self.conversation,
            self.permit.request_id(),
            None,
            super::ReviewPhase::Commit,
        )
    }

    pub(crate) fn commit(&self, id: &str, tool: &str, kind: MutationKind) -> Result<()> {
        let engine = self.conversation.engine();
        let queue = engine.mutation_queue();
        let mutation = queue.approved(id).context("Decision no longer approved")?;
        ensure!(
            id == self.permit.request_id() && mutation.tool_name == tool && mutation.kind == kind,
            "Approved tool or operation changed"
        );
        ensure!(
            crate::projects::incarnation_key(engine.cwd()) == self.host.project_id,
            "Project changed. Reopen the project."
        );
        let reviews = engine.reviews();
        reviews.validate(&self.conversation, queue, id, Some(&mutation))?;
        let mut state = reviews.state.lock().unwrap();
        let review = state.requests.get(id).context("Decision was discarded")?;
        ensure!(
            state.runs.get(&review.owner.session) == Some(&review.owner.run),
            "Requesting run changed"
        );
        ensure!(
            review.owner.changeset_id == self.changeset_id,
            "Changeset changed"
        );
        let current = HostInvocation {
            current_revision: review.owner.version.clone(),
            proposal_owner_id: Some(review.owner.run.clone()),
            ..self.host.clone()
        };
        let reply = ReturnEnvelope {
            request_id: id.into(),
            correlation_id: review.owner.run.clone(),
            result: json!({"approved":true}),
        };
        state
            .policy
            .registry
            .validate_return(&self.permit, &reply, &current)?;
        state.policy.registry.commit(&self.permit, &current)?;
        Ok(())
    }
}

impl Drop for Approval {
    fn drop(&mut self) {
        // Tool resolution, cancellation or a file conflict may end the call
        // without reaching the approval gate. A consumed permit is already gone.
        if let Ok(mut state) = self.conversation.engine().reviews().state.lock() {
            let _ = state.policy.registry.abandon(&self.permit);
        }
    }
}
