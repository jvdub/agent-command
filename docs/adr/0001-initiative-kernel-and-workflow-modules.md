# Use an Initiative kernel with Workflow Modules

Agentic Command will represent durable product work as outcome-focused Initiative graphs behind a small `query`, `dispatch`, and `subscribe` interface. A generic kernel owns topology, revisions, persistence, audit history, and session links, while Workflow Modules own Explore and Managed Delivery semantics. This keeps ad hoc sessions independent, permits proportionate delivery paths, and allows future Operate and Learn modules without teaching one universal state machine every product concept.

## Considered Options

- Extend the fixed Shape -> Spec -> Tickets -> Implement -> Accept state machine with more optional phases. Rejected because discovery is nonlinear and optional delivery paths would spread exceptions through every phase-specific caller.
- Make evidence concepts the universal graph ontology. Rejected because delivery, deployment, and operations have distinct invariants that should remain local to their modules.

## Consequences

Existing Managed Runs remain executable through an adapter during migration. Renderer callers use schema-driven projections and actions rather than phase-specific IPC. The graph is local-first application state; substantial artifacts remain repository-local or externally linked.
