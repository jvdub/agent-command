use super::*;
use std::collections::HashSet;

pub(super) const RISKS: [&str; 4] = ["value", "usability", "feasibility", "viability"];
pub(super) const ACTIONS: [(&str, &str); 8] = [
    ("explore.add-problem", "Add problem"),
    ("explore.add-assumption", "Add assumption"),
    ("explore.add-evidence", "Add evidence"),
    ("explore.add-alternative", "Add alternative"),
    ("explore.add-experiment", "Add experiment"),
    ("explore.add-decision", "Add decision"),
    ("explore.record-risk", "Assess risk"),
    ("explore.form-bet", "Form Product Bet"),
];
const PATH: [&str; 6] = ["shape", "spec", "tickets", "implement", "verify", "accept"];

fn required(text: Option<String>, name: &str) -> Result<String, String> {
    let text = text.unwrap_or_default().trim().to_owned();
    if text.is_empty() {
        return Err(format!("{name} is required."));
    }
    Ok(text)
}

impl GraphNode {
    fn new(
        id: String,
        module_id: &str,
        kind: &str,
        capability: &str,
        title: String,
        summary: String,
        now: &str,
    ) -> Self {
        Self {
            id,
            module_id: module_id.into(),
            kind: kind.into(),
            capability: capability.into(),
            title,
            summary,
            state: "active".into(),
            revision: 1,
            created_at: now.into(),
            updated_at: now.into(),
            ..Default::default()
        }
    }
    pub(super) fn touch(&mut self, now: &str) -> Result<(), String> {
        self.updated_at = now.into();
        self.revision = self
            .revision
            .checked_add(1)
            .ok_or("Node revision exhausted.")?;
        Ok(())
    }
}

impl Initiative {
    pub(super) fn validate(&self) -> Result<(), String> {
        let nodes: HashSet<&str> = self.nodes.iter().map(|n| n.id.as_str()).collect();
        let has = |id: &str| nodes.contains(id);
        let v = &self.view_state;
        if !has(&v.selected_node_id)
            || v.expanded_node_ids.iter().any(|id| !has(id))
            || v.zoom <= 0.
            || !v.zoom.is_finite()
            || !v.pan.x.is_finite()
            || !v.pan.y.is_finite()
        {
            return Err("Invalid Work Graph view state.".into());
        }
        if self.revision == 0
            || self.revision as usize != self.events.len()
            || self.modules.len() != 2
            || self
                .modules
                .iter()
                .zip([("explore", "outcome"), ("deliver", "delivery")])
                .any(|(m, k)| {
                    m.region != k.0
                        || !self
                            .nodes
                            .iter()
                            .any(|n| n.id == m.root_node_id && n.kind == k.1 && n.module_id == m.id)
                })
            || nodes.len() != self.nodes.len()
            || nodes.contains("")
            || self.nodes.iter().any(|n| {
                n.revision == 0
                    || !self.modules.iter().any(|m| m.id == n.module_id)
                    || n.parent_id.as_ref().is_some_and(|p| !has(p))
                    || n.data.product_bet_node_id.as_ref().is_some_and(|p| !has(p))
            })
            || self.edges.iter().any(|e| !has(&e.from) || !has(&e.to))
            || self.risks.values().any(|r| !has(&r.node_id))
        {
            return Err("Invalid Work Graph relationships.".into());
        }
        Ok(())
    }
    pub(super) fn create(id: String, input: CreateGraph, now: &str) -> Result<Self, String> {
        let title = required(Some(input.title), "Title")?;
        let desired_outcome = required(Some(input.desired_outcome), "Desired outcome")?;
        let module = |kind: &str, region: &str, root: &str| GraphModule {
            id: format!("{id}-{region}"),
            kind: kind.into(),
            region: region.into(),
            version: 1,
            root_node_id: format!("{id}-{root}"),
        };
        let explore = module("explore", "explore", "outcome");
        let deliver = module("managed-delivery", "deliver", "delivery");
        let mut outcome = GraphNode::new(
            explore.root_node_id.clone(),
            &explore.id,
            "outcome",
            "decide",
            "Desired outcome".into(),
            desired_outcome.clone(),
            now,
        );
        outcome.data.desired_outcome = Some(desired_outcome.clone());
        let mut delivery = GraphNode::new(
            deliver.root_node_id.clone(),
            &deliver.id,
            "delivery",
            "container",
            "Managed Delivery".into(),
            "Choose only the delivery capabilities this outcome needs.".into(),
            now,
        );
        delivery.state = "not_started".into();
        delivery.data.capabilities = Some(vec!["implement".into(), "verify".into()]);
        let view_state = GraphView {
            selected_node_id: outcome.id.clone(),
            zoom: 1.,
            ..Default::default()
        };
        Ok(Self {
            id,
            title,
            desired_outcome,
            status: "active".into(),
            repositories: input.repositories,
            modules: vec![explore, deliver],
            nodes: vec![outcome, delivery],
            created_at: now.into(),
            view_state,
            ..Default::default()
        })
    }

    fn connect(&mut self, from: &str, to: &str, relation: &str, sequence: Option<&str>) {
        self.edges.push(GraphEdge {
            id: format!("edge-{from}-{to}"),
            from: from.into(),
            to: to.into(),
            relation: relation.into(),
            data: sequence.map(|id| GraphSequence {
                delivery_sequence_for: id.into(),
            }),
        })
    }

    pub(super) fn apply(
        &mut self,
        source: &str,
        action: &str,
        input: GraphInput,
        now: &str,
    ) -> Result<(String, String), String> {
        let node = self
            .nodes
            .iter()
            .find(|n| n.id == source)
            .ok_or("Node not found.")?;
        if action == "delivery.configure" && source == self.modules[1].root_node_id {
            self.configure(source, input.capabilities.unwrap_or_default(), now)?;
            return Ok((source.into(), "Delivery path configured.".into()));
        }
        if node.module_id != self.modules[0].id || !ACTIONS.iter().any(|(a, _)| *a == action) {
            return Err("Unsupported action for this node.".into());
        }
        if action == "explore.record-risk" {
            let dimension = required(input.dimension, "Risk dimension")?;
            let level = required(input.level, "Risk level")?;
            if !RISKS.contains(&dimension.as_str())
                || !matches!(level.as_str(), "low" | "medium" | "high")
            {
                return Err("Invalid risk dimension or level.".into());
            }
            self.risks.insert(
                dimension.clone(),
                GraphRisk {
                    assessment: required(input.assessment, "Risk assessment")?,
                    level: level.clone(),
                    node_id: source.into(),
                    updated_at: now.into(),
                },
            );
            return Ok((
                source.into(),
                format!("{dimension} risk assessed as {level}."),
            ));
        }
        let kind = action.strip_prefix("explore.add-").unwrap_or("product-bet");
        let capability = match kind {
            "evidence" => "author",
            "decision" | "product-bet" => "decide",
            _ => "discuss",
        };
        let id = format!("{}-node-{}", self.id, self.revision);
        let mut new = GraphNode::new(
            id.clone(),
            &node.module_id,
            kind,
            capability,
            required(input.title, "Title")?,
            input.summary.unwrap_or_default().trim().into(),
            now,
        );
        let message = if kind == "product-bet" {
            let measures: Vec<String> = input
                .success_measures
                .unwrap_or_default()
                .iter()
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
                .collect();
            if measures.is_empty() {
                return Err("At least one success measure is required.".into());
            }
            new.summary = required(input.rationale, "Rationale")?;
            new.state = "ready".into();
            new.data = GraphNodeData {
                target_customer: Some(required(input.target_customer, "Target customer")?),
                rationale: Some(new.summary.clone()),
                success_measures: Some(measures),
                accepted_uncertainty: Some(
                    input.accepted_uncertainty.unwrap_or_default().trim().into(),
                ),
                source_revision: Some(self.revision),
                risk_snapshot: Some(self.risks.clone()),
                ..Default::default()
            };
            let delivery = self.modules[1].root_node_id.clone();
            let root = self
                .nodes
                .iter_mut()
                .find(|n| n.id == delivery)
                .ok_or("Missing delivery root.")?;
            root.data.product_bet_node_id = Some(id.clone());
            root.state = "ready".into();
            root.touch(now)?;
            self.connect(source, &id, "produces", None);
            self.connect(&id, &delivery, "informs", None);
            "Product Bet formed and handed to Managed Delivery.".into()
        } else {
            self.connect(source, &id, "informs", None);
            format!("{} added to Explore.", new.title)
        };
        self.nodes.push(new);
        Ok((id, message))
    }

    fn configure(&mut self, source: &str, requested: Vec<String>, now: &str) -> Result<(), String> {
        if requested.iter().any(|cap| !PATH.contains(&cap.as_str()))
            || ["implement", "verify"]
                .iter()
                .any(|cap| !requested.iter().any(|v| v == cap))
        {
            return Err("Choose known capabilities including implement and verify.".into());
        }
        let selected: Vec<String> = PATH
            .iter()
            .filter(|cap| requested.iter().any(|v| v == **cap))
            .map(|cap| cap.to_string())
            .collect();
        let root = self
            .nodes
            .iter_mut()
            .find(|n| n.id == source)
            .ok_or("Missing delivery root.")?;
        root.data.capabilities = Some(selected.clone());
        root.touch(now)?;
        let mut removed = HashSet::new();
        self.nodes.retain(|n| {
            let drop_child = n.parent_id.as_deref() == Some(source) && !selected.contains(&n.kind);
            if drop_child {
                removed.insert(n.id.clone());
            }
            !drop_child
        });
        self.edges.retain(|e| {
            !removed.contains(&e.from)
                && !removed.contains(&e.to)
                && !e
                    .data
                    .as_ref()
                    .is_some_and(|d| d.delivery_sequence_for == source)
        });
        if removed.contains(&self.view_state.selected_node_id) {
            self.view_state.selected_node_id = source.into()
        }
        self.view_state
            .expanded_node_ids
            .retain(|id| !removed.contains(id));
        let mut previous: Option<String> = None;
        let mut ready = true;
        for cap in selected {
            let state = if ready { "ready" } else { "blocked" };
            let id = if let Some(n) = self
                .nodes
                .iter_mut()
                .find(|n| n.parent_id.as_deref() == Some(source) && n.kind == cap)
            {
                if n.state != "completed" && n.state != state {
                    n.state = state.into();
                    n.touch(now)?;
                }
                ready = n.state == "completed";
                n.id.clone()
            } else {
                let id = format!("{source}-{}-{cap}", self.revision);
                let capability = match cap.as_str() {
                    "implement" => "execute",
                    "verify" => "verify",
                    "accept" => "decide",
                    _ => "author",
                };
                let title = cap[..1].to_uppercase() + &cap[1..];
                let mut child = GraphNode::new(
                    id.clone(),
                    &self.modules[1].id,
                    &cap,
                    capability,
                    title,
                    format!("{cap} work for {}.", self.title),
                    now,
                );
                child.data.delivery_capability = Some(cap);
                child.state = state.into();
                child.parent_id = Some(source.into());
                self.nodes.push(child);
                ready = false;
                id
            };
            if let Some(from) = previous {
                self.connect(&from, &id, "requires", Some(source));
            }
            previous = Some(id);
        }
        self.nodes.sort_by_key(|n| {
            if n.parent_id.as_deref() == Some(source) {
                1 + PATH
                    .iter()
                    .position(|cap| *cap == n.kind)
                    .unwrap_or(PATH.len())
            } else {
                0
            }
        });
        Ok(())
    }
}
