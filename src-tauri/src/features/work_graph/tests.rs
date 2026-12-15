use super::*;
use serde_json::{json, Value};
use std::fs;

fn fixture() -> (tempfile::TempDir, WorkGraph) {
    let dir = tempfile::tempdir().unwrap();
    let mut store = WorkGraph::open(dir.path(), Session::default()).unwrap();
    let result=store.dispatch(serde_json::from_value(json!({"type":"createInitiative","input":{"title":" Test ","desiredOutcome":"Better feedback"}})).unwrap()).unwrap();
    assert_eq!(result.event.unwrap().revision, 1);
    assert_eq!(result.initiative.unwrap().title, "Test");
    (dir, store)
}

fn action(rev: u32, node: &str, id: &str, input: Value) -> GraphCommand {
    serde_json::from_value(json!({"type":"applyAction","expectedRevision":rev,"initiativeId":"initiative-1","nodeId":format!("initiative-1-{node}"),"actionId":id,"input":input})).unwrap()
}

#[test]
fn graph_round_trips_with_inspector_relationships_and_selection() {
    let (dir, mut store) = fixture();
    let result = store
        .dispatch(action(
            1,
            "outcome",
            "explore.add-evidence",
            json!({"title":"Observation"}),
        ))
        .unwrap();
    let id = result.event.unwrap().node_id.unwrap();
    let command = json!({"type":"updateViewState","initiativeId":"initiative-1","expectedRevision":2,"viewState":{"selectedNodeId":id}});
    store
        .dispatch(serde_json::from_value(command).unwrap())
        .unwrap();
    let query = GraphQuery::Inspect {
        initiative_id: "initiative-1".into(),
        node_id: id.clone(),
    };
    let before = store.query(query.clone()).unwrap();
    drop(store);
    let reloaded = WorkGraph::open(dir.path(), Session::default())
        .unwrap()
        .query(query)
        .unwrap();
    assert_eq!(
        serde_json::to_value(before).unwrap(),
        serde_json::to_value(&reloaded).unwrap()
    );
    assert_eq!(reloaded.initiative.unwrap().view_state.selected_node_id, id);
    let inspector = reloaded.inspector.unwrap();
    assert_eq!(inspector.inputs[0].to, id);
    assert_eq!(inspector.inputs[0].from, "initiative-1-outcome");
    assert_eq!(inspector.history.len(), 1);
}

#[test]
fn rejected_commands_leave_live_and_persisted_versions_unchanged() {
    let (_dir, mut store) = fixture();
    let saved = fs::read(&store.path).unwrap();
    for cmd in [
        action(
            0,
            "outcome",
            "explore.add-problem",
            json!({"title":"stale"}),
        ),
        action(1, "outcome", "explore.add-problem", json!({"title":"  "})),
        action(
            1,
            "missing",
            "explore.add-evidence",
            json!({"title":"orphan"}),
        ),
        action(
            1,
            "delivery",
            "explore.add-evidence",
            json!({"title":"wrong module"}),
        ),
        action(
            1,
            "delivery",
            "delivery.configure",
            json!({"capabilities":["verify"]}),
        ),
        action(
            1,
            "outcome",
            "explore.form-bet",
            json!({"title":"Bet","successMeasures":[" "]}),
        ),
        GraphCommand::UpdateViewState {
            initiative_id: "initiative-1".into(),
            expected_revision: 1,
            view_state: GraphViewPatch {
                selected_node_id: Some("missing".into()),
                ..Default::default()
            },
        },
    ] {
        assert!(store.dispatch(cmd).is_err());
        assert_eq!(saved, fs::read(&store.path).unwrap());
        assert_eq!(saved, serde_json::to_vec(&store.document).unwrap());
    }
}

#[test]
fn failed_replace_rolls_back_candidate() {
    let (dir, mut store) = fixture();
    let before = serde_json::to_vec(&store.document).unwrap();
    store.path = dir.path().join("directory");
    fs::create_dir(&store.path).unwrap();
    assert!(store
        .dispatch(action(
            1,
            "outcome",
            "explore.add-evidence",
            json!({"title":"Observation"})
        ))
        .is_err());
    assert_eq!(before, serde_json::to_vec(&store.document).unwrap());
}

#[test]
fn risk_snapshot_and_delivery_reconfiguration_preserve_links() {
    let (dir, mut store) = fixture();
    store
        .dispatch(action(
            1,
            "outcome",
            "explore.record-risk",
            json!({"dimension":"value","level":"high","assessment":"No customer feedback"}),
        ))
        .unwrap();
    store.dispatch(action(2,"outcome","explore.form-bet",json!({"title":"Test","rationale":"Learn","targetCustomer":"Users","successMeasures":["Improvement"]}))).unwrap();
    let configured = store
        .dispatch(action(
            3,
            "delivery",
            "delivery.configure",
            json!({"capabilities":["verify","implement","shape"]}),
        ))
        .unwrap()
        .initiative
        .unwrap();
    let implement = configured
        .nodes
        .iter()
        .find(|n| n.kind == "implement")
        .unwrap();
    let revised = store
        .dispatch(action(
            4,
            "delivery",
            "delivery.configure",
            json!({"capabilities":["verify","implement","spec"]}),
        ))
        .unwrap()
        .initiative
        .unwrap();
    assert_eq!(revised.edges.len(), 4);
    assert_eq!(revised.edges[2].to, implement.id);
    assert_eq!(revised.edges[3].from, implement.id);
    assert_eq!(revised.nodes[3].kind, "spec");
    assert_eq!(
        revised.nodes[2].data.risk_snapshot.as_ref().unwrap()["value"].level,
        "high"
    );
    assert_eq!(
        revised.nodes[1].data.product_bet_node_id.as_ref(),
        Some(&revised.nodes[2].id)
    );
    store
        .dispatch(GraphCommand::ArchiveInitiative {
            initiative_id: revised.id,
            expected_revision: 5,
        })
        .unwrap();
    let graph = WorkGraph::open(dir.path(), Session::default()).unwrap();
    assert!(graph
        .query(GraphQuery::List {
            include_archived: false
        })
        .unwrap()
        .initiatives
        .is_empty());
    assert_eq!(
        graph
            .query(GraphQuery::List {
                include_archived: true
            })
            .unwrap()
            .initiatives
            .len(),
        1
    );
}

#[test]
fn typed_failures_distinguish_stale_edits_and_invalid_storage() {
    let (dir, mut store) = fixture();
    let error = store
        .dispatch(action(0, "outcome", "explore.add-evidence", json!({})))
        .unwrap_err();
    let error = serde_json::to_value(error).unwrap();
    assert_eq!(error["code"], "conflict");
    assert!(error["message"].as_str().unwrap().contains("Refresh"));

    fs::write(&store.path, b"{").unwrap();
    assert!(matches!(
        WorkGraph::open(dir.path(), Session::default()),
        Err(GraphError::InvalidDocument(_))
    ));
    assert_eq!(fs::read(store.path).unwrap(), b"{");
}

#[test]
fn reused_numeric_handle_cannot_resolve_or_link_the_old_session() {
    let (_directory, mut store) = fixture();
    let graph = &mut store.document.initiatives[0];
    let node = "initiative-1-outcome";
    let summary = |key| {
        serde_json::from_value::<SessionSummary>(json!({
            "id": 7, "sessionKey": key, "label": "Shell", "isRunning": false
        }))
        .unwrap()
    };
    graph
        .link_session(node, 7, "old", &[summary("old")], "1")
        .unwrap();
    let replacement = [summary("replacement")];
    assert!(graph
        .link_session(node, 7, "old", &replacement, "2")
        .is_err());
    let resolved = graph.inspect(node, &replacement).unwrap();
    assert_eq!(resolved.sessions[0].session_id, None);
}
