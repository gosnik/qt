use std::collections::{BTreeMap, BTreeSet};

use super::{
    Endpoint, Link, Mismatch, Node, NodeId, Operation, Position, Prompt, TextBinding, Workflow,
};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BindingIssue {
    #[error("source output is unavailable")]
    MissingOutput,
    #[error("destination input is unavailable")]
    MissingInput,
    #[error(transparent)]
    Type(#[from] Mismatch),
    #[error("input has reached its maximum number of sources")]
    Capacity,
    #[error("binding would create a cycle")]
    Cycle,
    #[error("output must supply plain text")]
    ExpectedText,
    #[error("template contains an invalid placeholder")]
    InvalidTemplate,
    #[error("template has no binding for {0}")]
    MissingToken(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkState {
    Active,
    Parked,
    Repair(BindingIssue),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConnectError {
    #[error("link already exists")]
    Duplicate,
    #[error("the link being replaced is no longer present")]
    MissingReplacement,
    #[error("input uses a literal or template prompt")]
    LocalPrompt,
    #[error(transparent)]
    Invalid(#[from] BindingIssue),
    #[error("the new link would make another active link invalid")]
    DisplacesLink,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PlanIssue {
    #[error("workflow node {0} is missing")]
    UnknownNode(NodeId),
    #[error("link {0:?}: {1}")]
    Link(Link, BindingIssue),
    #[error("prompt {0:?}: {1}")]
    Prompt(Endpoint, BindingIssue),
    #[error("input {port:?} requires {min} source(s), has {actual}")]
    Required {
        port: Endpoint,
        min: u32,
        actual: u32,
    },
    #[error("invalid parameter {name} on node {node}")]
    Parameter { node: NodeId, name: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunPlan {
    /// Producers precede their consumers.
    pub order: Vec<NodeId>,
    /// Active links for this target, in authored order.
    pub links: Vec<Link>,
}

type Parents<'a> = BTreeMap<&'a str, BTreeSet<&'a str>>;

struct Reconciled<'a> {
    parents: Parents<'a>,
    links: Vec<LinkState>,
    prompt_issues: Vec<PlanIssue>,
    counts: BTreeMap<&'a Endpoint, u32>,
}

impl Reconciled<'_> {
    fn depends_on(&self, child: &str, ancestor: &str) -> bool {
        let mut pending = vec![child];
        let mut visited = BTreeSet::new();
        while let Some(node) = pending.pop() {
            if node == ancestor {
                return true;
            }
            if visited.insert(node)
                && let Some(parents) = self.parents.get(node)
            {
                pending.extend(parents.iter().copied());
            }
        }
        false
    }
}

impl Workflow {
    /// Add a link or explicitly replace one. Replacements within an ordered
    /// input keep its position. A rejected edit retains every original link.
    pub fn connect(&mut self, link: Link, replace: Option<&Link>) -> Result<(), ConnectError> {
        let mut candidate = self.clone();
        let old_index = replace
            .map(|old| {
                candidate
                    .links
                    .iter()
                    .position(|existing| existing == old)
                    .ok_or(ConnectError::MissingReplacement)
            })
            .transpose()?;
        if let Some(index) = old_index {
            candidate.links.remove(index);
        }
        if candidate.links.contains(&link) {
            return Err(ConnectError::Duplicate);
        }
        let index = if replace.is_some_and(|old| old.to == link.to) {
            old_index.unwrap_or(candidate.links.len())
        } else {
            candidate.links.len()
        };
        candidate.links.insert(index, link);
        let states = candidate.link_states();
        match &states[index] {
            LinkState::Active => {}
            LinkState::Parked => return Err(ConnectError::LocalPrompt),
            LinkState::Repair(issue) => return Err(issue.clone().into()),
        }
        let candidate_states = candidate
            .links
            .iter()
            .zip(states)
            .collect::<BTreeMap<_, _>>();
        if self
            .links
            .iter()
            .zip(self.link_states())
            .any(|(old, state)| {
                state == LinkState::Active
                    && Some(old) != replace
                    && candidate_states.get(old) != Some(&LinkState::Active)
            })
        {
            return Err(ConnectError::DisplacesLink);
        }
        self.links = candidate.links;
        Ok(())
    }

    /// Preview inserting a single-input, single-output adapter on a new or
    /// retained link. Its output takes the original position in the
    /// destination's source order. Apply the returned graph as one edit.
    pub fn preview_adapter_on_link(
        &self,
        link: &Link,
        id: NodeId,
        adapter: Node,
        position: Position,
    ) -> anyhow::Result<Self> {
        let (Some((input, _)), Some((output, _))) = (
            adapter.schema.inputs.first_key_value(),
            adapter.schema.outputs.first_key_value(),
        ) else {
            anyhow::bail!("The adapter must have an input and an output");
        };
        anyhow::ensure!(
            matches!(adapter.operation, Operation::Adapter { .. })
                && adapter.schema.inputs.len() == 1
                && adapter.schema.outputs.len() == 1,
            "Only a single-input, single-output adapter can be inserted on a link"
        );
        anyhow::ensure!(
            !self.nodes.contains_key(&id),
            "Adapter ID is already in use"
        );
        let mut document = self.clone();
        let from = Endpoint {
            node: id.clone(),
            port: output.clone(),
        };
        let to = Endpoint {
            node: id.clone(),
            port: input.clone(),
        };
        document.nodes.insert(id.clone(), adapter);
        document.positions.insert(id, position);
        document.connect(
            Link {
                from: link.from.clone(),
                to,
            },
            None,
        )?;
        document.connect(
            Link {
                from,
                to: link.to.clone(),
            },
            self.links.contains(link).then_some(link),
        )?;
        document.validate_document()?;
        Ok(document)
    }

    /// Includes inactive edges so changing operation never discards a binding.
    pub fn link_states(&self) -> Vec<LinkState> {
        self.reconcile().links
    }

    /// Nodes whose execution can differ from a recorded run after graph edits.
    /// Canvas layout, labels and parked links do not change execution.
    pub fn stale_nodes_since(&self, recorded: &Self) -> BTreeSet<NodeId> {
        let current = self.reconcile();
        let previous = recorded.reconcile();
        let inputs = result_links(self, current.links);
        let previous_inputs = result_links(recorded, previous.links);
        let mut pending = Vec::new();
        let mut children = BTreeMap::<&str, Vec<&str>>::new();
        for (id, node) in &self.nodes {
            let id = id.as_str();
            let parents = current.parents.get(id);
            if recorded
                .nodes
                .get(id)
                .is_none_or(|old| execution_changed(node, old))
                || inputs.get(id) != previous_inputs.get(id)
                || parents != previous.parents.get(id)
            {
                pending.push(id);
            }
            for parent in parents.into_iter().flatten() {
                children.entry(parent).or_default().push(id);
            }
        }
        let mut stale = BTreeSet::new();
        while let Some(id) = pending.pop() {
            if stale.insert(id.to_owned())
                && let Some(consumers) = children.get(id)
            {
                pending.extend(consumers.iter().copied());
            }
        }
        stale
    }

    /// Build a deterministic plan for one selected node and its dependencies.
    /// A broken sibling branch is independent of the selected target.
    pub fn plan(&self, target: &str) -> Result<RunPlan, Vec<PlanIssue>> {
        if !self.nodes.contains_key(target) {
            return Err(vec![PlanIssue::UnknownNode(target.into())]);
        }
        let graph = self.reconcile();
        let mut scope = BTreeSet::new();
        let mut pending = vec![target];
        while let Some(node) = pending.pop() {
            if scope.insert(node)
                && let Some(parents) = graph.parents.get(node)
            {
                pending.extend(parents.iter().copied());
            }
        }
        let mut issues = graph.prompt_issues.into_iter().filter(|issue| {
            matches!(issue, PlanIssue::Prompt(port, _) if scope.contains(port.node.as_str()))
        }).collect::<Vec<_>>();
        let mut links = Vec::new();
        for (link, state) in self.links.iter().zip(graph.links) {
            if !scope.contains(link.to.node.as_str()) {
                continue;
            }
            match state {
                LinkState::Active => links.push(link.clone()),
                LinkState::Repair(issue) => issues.push(PlanIssue::Link(link.clone(), issue)),
                LinkState::Parked => {}
            }
        }
        for id in &scope {
            let node = &self.nodes[*id];
            for (port, input) in &node.schema.inputs {
                let endpoint = Endpoint {
                    node: (*id).into(),
                    port: port.clone(),
                };
                let actual = if node.prompts.contains_key(port) {
                    1
                } else {
                    graph.counts.get(&endpoint).copied().unwrap_or(0)
                };
                if actual < input.sources.min {
                    issues.push(PlanIssue::Required {
                        port: endpoint,
                        min: input.sources.min,
                        actual,
                    });
                }
            }
            for (name, value) in &node.parameters {
                if !node
                    .schema
                    .parameters
                    .get(name)
                    .is_some_and(|spec| spec.accepts(value))
                {
                    issues.push(PlanIssue::Parameter {
                        node: (*id).into(),
                        name: name.clone(),
                    });
                }
            }
        }
        if !issues.is_empty() {
            return Err(issues);
        }

        let mut order = Vec::with_capacity(scope.len());
        let mut children = BTreeMap::<&str, Vec<&str>>::new();
        let mut indegree = BTreeMap::new();
        for node in scope {
            let parents = graph.parents.get(node);
            indegree.insert(node, parents.map_or(0, BTreeSet::len));
            for parent in parents.into_iter().flatten() {
                children.entry(parent).or_default().push(node);
            }
        }
        let mut ready = indegree
            .iter()
            .filter(|(_, count)| **count == 0)
            .map(|(node, _)| *node)
            .collect::<BTreeSet<_>>();
        while let Some(node) = ready.pop_first() {
            order.push(node.into());
            for child in children.get(node).into_iter().flatten() {
                if let Some(degree) = indegree.get_mut(child) {
                    *degree -= 1;
                    if *degree == 0 {
                        ready.insert(child);
                    }
                }
            }
        }
        Ok(RunPlan { order, links })
    }

    fn reconcile(&self) -> Reconciled<'_> {
        let mut graph = Reconciled {
            parents: BTreeMap::new(),
            links: Vec::with_capacity(self.links.len()),
            prompt_issues: Vec::new(),
            counts: BTreeMap::new(),
        };
        // Template token bindings have their own authoring path. They are
        // resolved first so an ordinary link cannot silently change context.
        for (id, node) in &self.nodes {
            for (port, prompt) in &node.prompts {
                if let Err(issue) = self.bind_prompt(&mut graph, id, port, prompt) {
                    graph.prompt_issues.push(PlanIssue::Prompt(
                        Endpoint {
                            node: id.clone(),
                            port: port.clone(),
                        },
                        issue,
                    ));
                }
            }
        }
        for link in &self.links {
            let state = self
                .bind_link(&mut graph, link)
                .unwrap_or_else(LinkState::Repair);
            graph.links.push(state);
        }
        graph
    }

    fn bind_prompt<'a>(
        &'a self,
        graph: &mut Reconciled<'a>,
        id: &'a str,
        port: &str,
        prompt: &'a Prompt,
    ) -> Result<(), BindingIssue> {
        let input = self.nodes[id]
            .schema
            .inputs
            .get(port)
            .ok_or(BindingIssue::MissingInput)?;
        if input.value.kind != "text" {
            return Err(BindingIssue::ExpectedText);
        }
        let mut sources = BTreeSet::new();
        for (token, binding) in prompt.tokens()? {
            if let TextBinding::Output { endpoint } = binding {
                let output = self
                    .nodes
                    .get(&endpoint.node)
                    .and_then(|node| node.schema.outputs.get(&endpoint.port))
                    .ok_or(BindingIssue::MissingToken(token.into()))?;
                if output.value.kind != "text" {
                    return Err(BindingIssue::ExpectedText);
                }
                if graph.depends_on(&endpoint.node, id) {
                    return Err(BindingIssue::Cycle);
                }
                sources.insert(endpoint.node.as_str());
            }
        }
        if !sources.is_empty() {
            graph.parents.entry(id).or_default().extend(sources);
        }
        Ok(())
    }

    fn bind_link<'a>(
        &'a self,
        graph: &mut Reconciled<'a>,
        link: &'a Link,
    ) -> Result<LinkState, BindingIssue> {
        let dest = self
            .nodes
            .get(&link.to.node)
            .ok_or(BindingIssue::MissingInput)?;
        let input = dest
            .schema
            .inputs
            .get(&link.to.port)
            .ok_or(BindingIssue::MissingInput)?;
        if dest.prompts.contains_key(&link.to.port) {
            return Ok(LinkState::Parked);
        }
        let output = self
            .nodes
            .get(&link.from.node)
            .and_then(|node| node.schema.outputs.get(&link.from.port))
            .ok_or(BindingIssue::MissingOutput)?;
        input.value.accepts(&output.value)?;
        let count = graph.counts.get(&link.to).copied().unwrap_or(0);
        if input.sources.max.is_some_and(|max| count >= max) {
            return Err(BindingIssue::Capacity);
        }
        if graph.depends_on(&link.from.node, &link.to.node) {
            return Err(BindingIssue::Cycle);
        }
        graph
            .parents
            .entry(&link.to.node)
            .or_default()
            .insert(&link.from.node);
        graph.counts.insert(&link.to, count + 1);
        Ok(LinkState::Active)
    }
}

fn execution_changed(current: &Node, recorded: &Node) -> bool {
    current.operation != recorded.operation
        || current.schema != recorded.schema
        || current.parameters != recorded.parameters
        || current.prompts != recorded.prompts
        || current.input_values != recorded.input_values
}

type ResultLinks<'a> = BTreeMap<&'a str, BTreeMap<&'a str, Vec<(&'a Endpoint, LinkState)>>>;

fn result_links(workflow: &Workflow, states: Vec<LinkState>) -> ResultLinks<'_> {
    let mut inputs = ResultLinks::new();
    for (link, state) in workflow.links.iter().zip(states) {
        if state != LinkState::Parked {
            inputs
                .entry(&link.to.node)
                .or_default()
                .entry(&link.to.port)
                .or_default()
                .push((&link.from, state));
        }
    }
    inputs
}

impl Prompt {
    /// The output ports actually referenced by this template's placeholders.
    pub fn output_bindings(&self) -> Result<impl Iterator<Item = &Endpoint>, BindingIssue> {
        Ok(self
            .tokens()?
            .into_iter()
            .filter_map(|(_, binding)| match binding {
                TextBinding::Output { endpoint } => Some(endpoint),
                TextBinding::Literal { .. } => None,
            }))
    }

    fn tokens(&self) -> Result<Vec<(&str, &TextBinding)>, BindingIssue> {
        let Self::Template { body, tokens, .. } = self else {
            return Ok(Vec::new());
        };
        let mut bindings = Vec::new();
        visit_template(body, |_, name| {
            if let Some(name) = name {
                let binding = tokens
                    .get(name)
                    .ok_or_else(|| BindingIssue::MissingToken(name.into()))?;
                bindings.push((name, binding));
            }
            Ok(())
        })?;
        Ok(bindings)
    }

    /// Substitute once. Inserted text is never interpreted as a template.
    pub fn resolve(
        &self,
        mut output: impl FnMut(&Endpoint) -> Option<String>,
    ) -> Result<String, BindingIssue> {
        match self {
            Self::Literal { text } => Ok(text.clone()),
            Self::Template { body, tokens, .. } => {
                let mut resolved = String::new();
                visit_template(body, |literal, name| {
                    resolved.push_str(literal);
                    if let Some(name) = name {
                        match tokens.get(name) {
                            Some(TextBinding::Literal { text }) => resolved.push_str(text),
                            Some(TextBinding::Output { endpoint }) => {
                                let text = output(endpoint)
                                    .ok_or_else(|| BindingIssue::MissingToken(name.into()))?;
                                resolved.push_str(&text);
                            }
                            None => return Err(BindingIssue::MissingToken(name.into())),
                        }
                    }
                    Ok(())
                })?;
                Ok(resolved)
            }
        }
    }
}

pub(super) fn visit_template<'a>(
    mut text: &'a str,
    mut visit: impl FnMut(&'a str, Option<&'a str>) -> Result<(), BindingIssue>,
) -> Result<(), BindingIssue> {
    while let Some((literal, rest)) = text.split_once("{{") {
        let (name, tail) = rest.split_once("}}").ok_or(BindingIssue::InvalidTemplate)?;
        let name = name.trim();
        if name.is_empty()
            || !name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_'))
        {
            return Err(BindingIssue::InvalidTemplate);
        }
        visit(literal, Some(name))?;
        text = tail;
    }
    visit(text, None)
}
