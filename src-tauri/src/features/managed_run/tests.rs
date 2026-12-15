use super::*;

#[test]
fn approvals_bind_current_revision_and_invalidate_downstream() {
    let directory = tempfile::tempdir().unwrap();
    let mut runs = ManagedRuns::open(directory.path()).unwrap();
    let run = runs
        .dispatch(RunCommand::Create {
            initiative_id: "initiative-1".into(),
            node_id: "delivery".into(),
            title: "Setup".into(),
        })
        .unwrap();
    let edit = |expected_revision, artifact| RunCommand::Edit {
        run_id: run.id.clone(),
        expected_revision,
        artifact,
    };
    let approve =
        |expected_revision, phase, artifact_revision, test_seams_confirmed| RunCommand::Approve {
            run_id: run.id.clone(),
            expected_revision,
            phase,
            artifact_revision,
            test_seams_confirmed,
        };
    let shape = |conversation_revision| RunArtifact::Shape {
        markdown: "Setup goals".into(),
        conversation_revision,
        documentation_revision: "proposal-a".into(),
    };
    let spec = RunArtifact::Spec {
        markdown: "Expected setup behavior".into(),
    };
    assert!(runs.dispatch(edit(1, spec.clone())).is_err());
    runs.dispatch(edit(1, shape(1))).unwrap();
    assert!(runs
        .dispatch(approve(2, RunPhase::Shape, 1, false))
        .is_err());
    runs.dispatch(approve(2, RunPhase::Shape, 2, false))
        .unwrap();
    runs.dispatch(edit(3, spec)).unwrap();
    assert!(runs.dispatch(approve(4, RunPhase::Spec, 4, false)).is_err());
    runs.dispatch(approve(4, RunPhase::Spec, 4, true)).unwrap();
    let ticket = |id: &str, dependencies| Ticket {
        id: id.into(),
        title: "Test setup".into(),
        dependencies,
        behavior: "Complete setup".into(),
        acceptance_criteria: vec!["Finish".into()],
        test_seams: vec!["Observe completion".into()],
        verification_guidance: vec!["Run fixture".into()],
        context_notes: vec!["Only setup".into()],
    };
    let tickets = |items| RunArtifact::Tickets {
        markdown: "Ticket plan".into(),
        tickets: items,
    };
    assert!(runs
        .dispatch(edit(
            5,
            tickets(vec![
                ticket("A", vec!["B".into()]),
                ticket("B", vec!["A".into()])
            ])
        ))
        .is_err());
    runs.dispatch(edit(
        5,
        tickets(vec![ticket("A", vec![]), ticket("B", vec!["A".into()])]),
    ))
    .unwrap();
    let approved = runs
        .dispatch(approve(6, RunPhase::Tickets, 6, false))
        .unwrap();
    assert_eq!(approved.approvals.len(), 3);
    let edited = runs.dispatch(edit(7, shape(2))).unwrap();
    assert!(edited.approvals.is_empty());
    runs.dispatch(approve(8, RunPhase::Shape, 8, false))
        .unwrap();
    assert!(runs.dispatch(approve(9, RunPhase::Spec, 4, true)).is_err());
    let reopened = ManagedRuns::open(directory.path()).unwrap();
    assert_eq!(reopened.list()[0].revision, 9);
    assert_eq!(reopened.list()[0].artifacts.len(), 4);
    assert_eq!(reopened.list()[0].approvals.len(), 1);
}
