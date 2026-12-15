use super::{
    mutation::{ACTIONS, RISKS},
    *,
};

impl Initiative {
    fn attention(&self) -> Vec<GraphAttention> {
        RISKS
            .iter()
            .filter_map(|dimension| {
                let id = format!("risk:{dimension}");
                match self.risks.get(*dimension) {
                    None => Some(GraphAttention {
                        id,
                        kind: "unassessed-risk".into(),
                        priority: "learning".into(),
                        label: format!("Assess {dimension} risk"),
                        node_id: None,
                    }),
                    Some(risk) if risk.level == "high" => Some(GraphAttention {
                        id,
                        kind: "high-risk".into(),
                        priority: "action".into(),
                        label: format!("High {dimension} risk"),
                        node_id: Some(risk.node_id.clone()),
                    }),
                    _ => None,
                }
            })
            .collect()
    }
    pub(super) fn summary(&self) -> GraphSummary {
        GraphSummary {
            id: self.id.clone(),
            title: self.title.clone(),
            desired_outcome: self.desired_outcome.clone(),
            status: self.status.clone(),
            revision: self.revision,
            attention_count: self.attention().len() as u32,
            updated_at: self.updated_at.clone(),
        }
    }
    pub(super) fn result(&self) -> GraphResult {
        let regions = self
            .modules
            .iter()
            .enumerate()
            .map(|(i, m)| GraphRegion {
                id: m.region.clone(),
                title: if m.region == "explore" {
                    "Explore"
                } else {
                    "Deliver"
                }
                .into(),
                order: i as u32 + 1,
                modules: vec![m.id.clone()],
            })
            .collect();
        let projection = GraphProjection {
            id: self.id.clone(),
            revision: self.revision,
            regions,
            nodes: self.nodes.clone(),
            edges: self.edges.clone(),
            attention: self.attention(),
            view_state: self.view_state.clone(),
        };
        GraphResult {
            initiative: Some(self.clone()),
            projection: Some(projection),
            ..Default::default()
        }
    }
    pub(super) fn inspect(
        &self,
        id: &str,
        sessions: &[SessionSummary],
    ) -> Result<GraphInspector, String> {
        let node = self
            .nodes
            .iter()
            .find(|n| n.id == id)
            .ok_or("Node not found.")?;
        let explore = node.module_id == self.modules[0].id;
        let available: &[(&str, &str)] = if self.status != "active" {
            &[]
        } else if explore {
            &ACTIONS
        } else if node.kind == "delivery" {
            &[("delivery.configure", "Configure delivery")]
        } else {
            &[]
        };
        let actions = available
            .iter()
            .map(|(id, label)| GraphAction {
                id: id.to_string(),
                label: label.to_string(),
                kind: "graph".into(),
                requires_input: true,
                warning: None,
            })
            .collect();
        let unknowns = RISKS
            .iter()
            .filter(|dimension| !self.risks.contains_key(**dimension))
            .map(|d| format!("{d} risk has not been assessed"))
            .collect();
        let suggested_move = if explore {
            self.attention()
                .into_iter()
                .next()
                .map(|a| a.label)
                .unwrap_or_else(|| {
                    "Evaluate current evidence and decide the next useful move".into()
                })
        } else {
            "Start the next ready delivery capability".into()
        };
        Ok(GraphInspector {
            sessions: node.linked_sessions(sessions),
            node: node.clone(),
            meaning: node.summary.clone(),
            risks: self.risks.clone(),
            unknowns,
            suggested_move,
            actions,
            inputs: self.edges.iter().filter(|e| e.to == id).cloned().collect(),
            outputs: self
                .edges
                .iter()
                .filter(|e| e.from == id)
                .cloned()
                .collect(),
            history: self
                .events
                .iter()
                .filter(|e| e.node_id.as_deref() == Some(id))
                .cloned()
                .collect(),
        })
    }
}
