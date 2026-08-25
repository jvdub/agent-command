# Work Graph Product Model

Status: Approved for implementation

## Purpose

Agentic Command has two first-class workspaces. Session Console preserves flexible ad hoc agent sessions. Work Graph represents durable, outcome-focused Initiatives whose agent sessions are started from meaningful nodes and contribute reviewable results.

The first release covers Explore and Deliver. It establishes the module seam for later Deploy, Observe, Learn, and response workflows without displaying unfinished regions.

## Product Principles

1. One Initiative is organized around a desired outcome, not a mandatory process.
2. Steps are required by unresolved risk and execution safety, not workflow tradition.
3. Explore applies pressure toward evidence, alternatives, and learning; it may end without delivery.
4. Managed Delivery supports short and full paths while preserving independent verification for automatic changes.
5. Sessions perform work; graph nodes preserve meaning, lineage, decisions, and accepted results.
6. Agents propose graph changes. People accept or reject Contribution Proposals before canonical state changes.
7. The canvas is the primary Work Graph surface. Node detail belongs in the selected-node inspector.

## Workspaces

### Session Console

- Starts and manages ordinary terminal sessions with no required Initiative.
- Lists graph-linked sessions with Initiative and node context.
- Opens a linked node in Work Graph without changing or deleting session history.

### Work Graph

- Lists Initiatives and attention items.
- Shows collapsible Explore and Deliver regions on a pan-and-zoom canvas.
- Opens node sessions in a temporary full-canvas overlay while retaining graph state underneath.
- Uses guided module actions rather than an arbitrary diagram editor.

## Explore

An Initiative requires a desired outcome. Explore may add problem, assumption, evidence, alternative, experiment, and decision nodes as useful. Guidance considers value, usability, feasibility, and viability risk and explains why a next move is suggested.

A decision can continue learning, defer, reject, or produce a versioned Product Bet. Delivery links to that exact revision and records whether later revisions remain applicable.

## Managed Delivery

Managed Delivery consumes a Product Bet, imported artifact, or direct intent. Clarify/Shape, Specify, and Decompose/Tickets are optional capabilities. Implement requires bounded intent, repository scope, observable completion criteria, and a verification approach regardless of which nodes supplied them.

Automatic implementation always receives independent verification before commit. Isolated work uses a dedicated branch and worktree. Current-checkout automation requires a clean, stable baseline and pauses on unexpected edits.

One delivery may coordinate multiple repositories, but each Delivery Work Unit changes exactly one repository. Mission verification considers the complete set. Acceptance previews and integrates repositories sequentially, records partial integration, and never rolls back or pushes automatically.

## Session Contributions

Node prompts are previewable and contain the node purpose, relevant graph context, repository scope, unresolved risks, permitted actions, and expected output. Capture Contribution extracts structured proposals from a transcript and linked artifacts. Proposals record provenance and source revisions and must be accepted before changing the graph.

## Persistence and Migration

Initiative topology and view state are stored atomically in versioned local application state. Substantial artifacts are linked by reference with provenance and revision metadata.

Existing Managed Runs migrate idempotently into Managed Delivery modules while retaining their original identifiers, artifacts, approvals, sessions, workers, Git resources, and audit evidence. Active runs continue through the adapter. Migration never invents confirmed discovery evidence from Shape prose.
