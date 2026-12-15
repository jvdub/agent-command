use super::links::LinkedSession;
use serde::{Deserialize, Serialize};
use specta::Type;
use std::collections::BTreeMap;

#[derive(Clone, Debug, Serialize, Deserialize, Type)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum GraphQuery {
    List {
        #[serde(default)]
        include_archived: bool,
    },
    Initiative {
        initiative_id: String,
    },
    Inspect {
        initiative_id: String,
        node_id: String,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize, Type)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum GraphCommand {
    CreateInitiative {
        input: CreateGraph,
    },
    ApplyAction {
        initiative_id: String,
        expected_revision: u32,
        node_id: String,
        action_id: String,
        input: GraphInput,
    },
    LinkSession {
        initiative_id: String,
        expected_revision: u32,
        node_id: String,
        session_id: u32,
        session_key: String,
    },
    UpdateViewState {
        initiative_id: String,
        expected_revision: u32,
        view_state: GraphViewPatch,
    },
    ArchiveInitiative {
        initiative_id: String,
        expected_revision: u32,
    },
}

macro_rules! model {
 ($($name:ident { $($field:ident : $ty:ty),* $(,)? })*) => {$(
 #[derive(Clone,Debug,Default,Serialize,Deserialize,Type)]
 #[serde(rename_all="camelCase",deny_unknown_fields)]
 pub struct $name {$(pub $field:$ty),*}
 )*}
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreateGraph {
    pub title: String,
    pub desired_outcome: String,
    #[serde(default)]
    pub repositories: Vec<GraphRepository>,
}

model! {
 GraphRepository {path:String,name:Option<String>}
 GraphInput {
 title:Option<String>, summary:Option<String>, dimension:Option<String>,level:Option<String>,
 assessment:Option<String>, target_customer:Option<String>,rationale:Option<String>,
 success_measures:Option<Vec<String>>,accepted_uncertainty:Option<String>,capabilities:Option<Vec<String>>
 }
 GraphPan {x:f64,y:f64}
 GraphViewPatch {selected_node_id:Option<String>,expanded_node_ids:Option<Vec<String>>,zoom:Option<f64>,pan:Option<GraphPan>}
 GraphView {selected_node_id:String,expanded_node_ids:Vec<String>,zoom:f64,pan:GraphPan}
 Initiative {
 id:String,title:String,desired_outcome:String,status:String,revision:u32,repositories:Vec<GraphRepository>,
 modules:Vec<GraphModule>, nodes:Vec<GraphNode>, edges:Vec<GraphEdge>,risks:BTreeMap<String,GraphRisk>,
 events:Vec<GraphHistory>,view_state:GraphView,created_at:String,updated_at:String
 }
 GraphModule {id:String,kind:String,version:u32,region:String,root_node_id:String}
 GraphNode {id:String,module_id:String,kind:String,capability:String,title:String,summary:String,state:String,revision:u32,
 parent_id:Option<String>,data:GraphNodeData,created_at:String,updated_at:String}
 GraphNodeData {session_keys:Option<Vec<String>>,desired_outcome:Option<String>,capabilities:Option<Vec<String>>,delivery_capability:Option<String>,
 product_bet_node_id:Option<String>,target_customer:Option<String>,rationale:Option<String>,success_measures:Option<Vec<String>>,
 accepted_uncertainty:Option<String>,source_revision:Option<u32>,risk_snapshot:Option<BTreeMap<String,GraphRisk>>}
 GraphEdge {id:String,from:String,to:String,relation:String,data:Option<GraphSequence>}
 GraphSequence {delivery_sequence_for:String}
 GraphRisk {level:String,assessment:String,node_id:String,updated_at:String}
 GraphHistory {id:String,at:String,message:String,node_id:Option<String>}
 GraphSummary {id:String,title:String,desired_outcome:String,status:String,revision:u32,attention_count:u32,updated_at:String}
 GraphResult {initiatives:Vec<GraphSummary>,initiative:Option<Initiative>,projection:Option<GraphProjection>,inspector:Option<GraphInspector>,event:Option<GraphChanged>}
 GraphProjection {id:String,revision:u32,regions:Vec<GraphRegion>,nodes:Vec<GraphNode>,edges:Vec<GraphEdge>,attention:Vec<GraphAttention>,view_state:GraphView}
 GraphRegion {id:String,title:String,order:u32,modules:Vec<String>}
 GraphAttention {id:String,kind:String,priority:String,label:String,node_id:Option<String>}
 GraphInspector {sessions:Vec<LinkedSession>,node:GraphNode,meaning:String,risks:BTreeMap<String,GraphRisk>,unknowns:Vec<String>,suggested_move:String,
 actions:Vec<GraphAction>,inputs:Vec<GraphEdge>,outputs:Vec<GraphEdge>,history:Vec<GraphHistory>}
 GraphAction {id:String,label:String,kind:String,requires_input:bool,warning:Option<String>}
}
#[derive(Clone, Debug, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GraphChanged {
    #[serde(rename = "type")]
    pub kind: String,
    pub initiative_id: String,
    pub revision: u32,
    pub node_id: Option<String>,
}
