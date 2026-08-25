# Agentic Command

Agentic Command coordinates ephemeral agent sessions and durable, outcome-focused product work without making either one depend on the other.

## Language

**Session Console**:
The workspace for starting and managing ad hoc or graph-linked agent terminal sessions.
_Avoid_: Session manager, terminal workspace

**Work Graph**:
The workspace and durable graph that represents an Initiative's learning, decisions, and delivery work.
_Avoid_: Managed Runs view, workflow canvas

**Initiative**:
An outcome-focused body of product work whose graph connects exploration, decisions, and delivery.
_Avoid_: Run, project, feature

**Workflow Module**:
A coherent set of graph meanings and actions that contributes one region or nested workflow to an Initiative.
_Avoid_: Phase, plugin

**Product Bet**:
A versioned decision to pursue an outcome for a target, with explicit evidence, assumptions, risks, alternatives, and success measures.
_Avoid_: Approved idea, feature request

**Delivery Work Unit**:
A repository-scoped piece of implementation work with observable completion criteria and independent verification.
_Avoid_: Task, job

**Contribution Proposal**:
A reviewable set of graph changes extracted from a session or linked artifact; it is not canonical until accepted.
_Avoid_: Agent result, automatic update

**Managed Run**:
A configurable delivery Workflow Module that turns accepted intent into verified repository changes. It may use a short path or the complete Shape, Spec, Tickets, Implement, and Accept path.
_Avoid_: Initiative, Managed Session, task runner

**Run Workspace**:
The repository-local home for a Managed Run's human-readable artifacts, stored by default under `.agentic/runs/<run-id>/` and excluded from Git locally. Its location and tracking policy may be overridden by the user.
_Avoid_: Temporary directory, system temp, artifact store

**Approval Gate**:
A recorded human decision that permits a Managed Run to cross a consequential delivery or integration seam.
_Avoid_: Checkpoint, automatic approval

**Shape**:
An optional interactive delivery capability in which the user and a capable worker resolve consequential decisions and maintain relevant domain documentation.
_Avoid_: Product discovery, intake, planning

**Spec**:
An optional revisioned Markdown artifact that defines the approved problem, behavior, boundaries, implementation decisions, and observable test seams.
_Avoid_: Plan, prompt

**Tickets**:
An optional approved dependency graph of independently verifiable tracer-bullet slices derived from accepted delivery intent.
_Avoid_: Task list, implementation plan

**Implement**:
The delivery capability that executes repository-scoped work, independently verifies each change set, and commits passing work when authorized.
_Avoid_: Initiative, product delivery

**Accept**:
The final human gate that follows successful mission-wide verification and authorizes local integration for isolated work.
_Avoid_: Complete, publish

**Run Worktree**:
An isolated Git worktree and branch used by repository-scoped Delivery Work Units. Each dependent unit begins at the previous verified commit.
_Avoid_: Task worktree, user checkout

**Ticket Commit**:
A local commit created by Agentic Command from the unchanged, independently verified change set for one Ticket.
_Avoid_: Worker commit, checkpoint commit
