const DELIVERY_CAPABILITIES = Object.freeze([
  "shape",
  "spec",
  "tickets",
  "implement",
  "verify",
  "accept",
]);

const RISK_DIMENSIONS = Object.freeze([
  "value",
  "usability",
  "feasibility",
  "viability",
]);

function nodeAction(id, label, options = {}) {
  return {
    id,
    label,
    kind: options.kind || "graph",
    requiresInput: options.requiresInput !== false,
    warning: options.warning || null,
  };
}

function createExploreWorkflowModule() {
  return {
    kind: "explore",
    version: 1,
    inspect({ initiative, node }) {
      const risks = initiative.risks || {};
      const contributionReady = initiative.proposals.some((proposal) => proposal.nodeId === node.id && proposal.status === "pending");
      const framingUnknowns = node.data?.unknowns || [];
      const unresolved = RISK_DIMENSIONS.filter((dimension) => !risks[dimension]?.assessment);
      return {
        meaning: node.kind === "outcome"
          ? "The measurable change this Initiative is trying to create."
          : "A learning item that can change whether or how the Initiative proceeds.",
        risks,
        unknowns: [...framingUnknowns, ...unresolved.map((dimension) => `${dimension} risk has not been assessed`)],
        suggestedMove: unresolved.length
          ? `Assess ${unresolved[0]} risk`
          : "Evaluate current evidence and decide the next useful move",
        actions: [
          ...(node.kind === "outcome" ? [nodeAction("explore.assess-opportunity", "Assess opportunity", { kind: "session", requiresInput: false })] : []),
          nodeAction("explore.add-problem", "Add problem or opportunity"),
          nodeAction("explore.add-assumption", "Add assumption"),
          nodeAction("explore.add-evidence", "Add evidence"),
          nodeAction("explore.add-alternative", "Add alternative"),
          nodeAction("explore.add-experiment", "Design test"),
          nodeAction("explore.record-risk", "Assess risk"),
          nodeAction("explore.form-bet", "Form Product Bet"),
          ...(node.kind === "outcome" ? [] : [nodeAction("session.start", "Start session", { kind: "session", requiresInput: false })]),
          ...(contributionReady ? [nodeAction("explore.accept-proposal", "Accept proposal", { requiresInput: false })] : []),
        ],
      };
    },
  };
}

function createManagedDeliveryWorkflowModule() {
  return {
    kind: "managed-delivery",
    version: 1,
    inspect({ initiative, node }) {
      const capabilities = node.data?.capabilities || [];
      const contributionReady = initiative.sessionLinks.some((link) => link.nodeId === node.id && link.contributionState === "review_required");
      const missingExecution = ["implement", "verify"].filter((item) => !capabilities.includes(item));
      return {
        meaning: node.kind === "delivery"
          ? "The configurable workflow that turns accepted intent into verified repository changes."
          : "A delivery capability within this Managed Run.",
        risks: {},
        unknowns: missingExecution.map((item) => `${item} is required for automatic changes`),
        suggestedMove: missingExecution.length
          ? `Add ${missingExecution[0]}`
          : "Start the next ready delivery capability",
        actions: [
          nodeAction("delivery.configure", "Configure delivery path"),
          nodeAction("session.start", "Start session", { kind: "session", requiresInput: false }),
          ...(contributionReady ? [nodeAction("session.accept", "Accept contribution", { requiresInput: false })] : []),
          ...(node.data?.legacyManagedRunId ? [nodeAction("delivery.open-legacy", "Open delivery workflow", { requiresInput: false })] : []),
        ],
      };
    },
  };
}

function createDefaultWorkflowModules() {
  return new Map([
    ["explore", createExploreWorkflowModule()],
    ["managed-delivery", createManagedDeliveryWorkflowModule()],
  ]);
}

module.exports = {
  DELIVERY_CAPABILITIES,
  RISK_DIMENSIONS,
  createDefaultWorkflowModules,
  createExploreWorkflowModule,
  createManagedDeliveryWorkflowModule,
};
