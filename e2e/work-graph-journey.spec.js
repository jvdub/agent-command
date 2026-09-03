const fs = require("fs");
const { test, expect } = require("@playwright/test");
const { launchElectronApp } = require("./helpers/electronApp");

test("user takes an Initiative from evidence to a proportionate delivery path", async ({}, testInfo) => {
  const fakeAgent = testInfo.outputPath("fake-work-graph-agent.sh");
  fs.writeFileSync(fakeAgent, `#!/bin/sh
input=""
while IFS= read -r line; do
  input="$input $line"
  case "$line" in Purpose:*) break ;; esac
done
case "$input" in
  *"Selected node: Desired outcome"*) echo 'WORK_GRAPH_PROPOSAL:{"desiredOutcome":"More new teams complete repository setup without support","targetCustomer":"New engineering teams connecting their first repository","evidence":[{"title":"Setup support conversations","summary":"Three teams asked for help while connecting a repository."}],"assumptions":[{"title":"Permission uncertainty causes abandonment","summary":"Teams stop because required permissions are unclear."}],"unknowns":["How frequently repository permissions block setup"],"experiments":[{"title":"Review five abandoned setup sessions","summary":"Compare permission errors with successful setup sessions."}]}' ;;
  *Implement*) echo "IMPLEMENT_AGENT_COMPLETE" ;;
  *Verify*) echo "VERIFICATION_AGENT_PASS" ;;
esac
`, "utf8");
  const { electronApp, pageErrors, window } = await launchElectronApp(
    testInfo,
    "work-graph-journey-appdata",
    { env: { AGENTIC_MANAGED_CODEX_COMMAND: "/bin/sh", AGENTIC_MANAGED_CODEX_COMMAND_ARGS: JSON.stringify([fakeAgent]) } },
  );

  try {
    await window.locator("#work-graph-switch").click();
    expect(pageErrors.map((error) => error.message)).toEqual([]);
    await expect(window.getByLabel("Opportunity, problem, or outcome")).toBeVisible();
    await window.locator("#initiative-title-input").fill("Reduce setup abandonment");
    await window
      .locator("#initiative-outcome-input")
      .fill("Teams abandon setup and we do not know why");
    await window.getByRole("button", { name: "Create Initiative" }).click();

    await expect(window.locator("#work-graph-title")).toHaveText(
      "Reduce setup abandonment",
    );
    await expect(window.locator("#work-graph-canvas")).toContainText(
      "Desired outcome",
    );
    await expect(window.locator("#work-graph-canvas")).toContainText(
      "Managed Delivery",
    );
    await expect(window.locator("#work-graph-inspector")).toContainText(
      "Teams abandon setup and we do not know why",
    );

    await window.getByRole("button", { name: "Assess opportunity" }).click();
    await expect(window.locator("#work-graph-session-panel")).toBeVisible();
    await expect(window.locator("#work-graph-session-terminal")).toContainText(
      "More new teams complete repository setup without support",
    );
    await window.getByRole("button", { name: "Back to graph" }).click();

    await expect(window.locator("#work-graph-inspector")).toContainText(
      "Contribution proposal",
    );
    await expect(window.locator("#work-graph-inspector")).toContainText(
      "More new teams complete repository setup without support",
    );
    await expect(window.locator("#work-graph-inspector")).toContainText(
      "New engineering teams connecting their first repository",
    );
    await expect(window.locator("#work-graph-inspector")).toContainText(
      "Setup support conversations",
    );
    await window.getByRole("button", { name: "Accept proposal" }).click();

    await expect(window.locator("#work-graph-inspector")).toContainText(
      "More new teams complete repository setup without support",
    );
    await expect(window.locator("#work-graph-inspector")).toContainText(
      "New engineering teams connecting their first repository",
    );
    await expect(window.locator("#work-graph-canvas")).toContainText(
      "Setup support conversations",
    );
    await expect(window.locator("#work-graph-canvas")).toContainText(
      "Permission uncertainty causes abandonment",
    );
    await expect(window.locator("#work-graph-canvas")).toContainText(
      "Review five abandoned setup sessions",
    );

    await window.locator("[data-work-action-title]").fill("Setup abandonment evidence");
    await window
      .locator("[data-work-action-summary]")
      .fill("Support logs show teams leave during repository connection.");
    await window.getByRole("button", { name: "Add evidence" }).click();
    expect(pageErrors.map((error) => error.message)).toEqual([]);

    await expect(window.locator("#work-graph-canvas")).toContainText(
      "Setup abandonment evidence",
    );

    await window
      .locator("[data-work-action-summary]")
      .fill("Customers cannot tell which repository permissions are required.");
    await window.locator("[data-work-risk-dimension]").selectOption("value");
    await window.locator("[data-work-risk-level]").selectOption("high");
    await window.getByRole("button", { name: "Assess risk" }).click();

    await expect(window.locator("#work-graph-attention-list")).toContainText(
      "High value risk",
    );
    await expect(window.locator("#work-graph-inspector")).toContainText(
      "value risk assessed as high",
    );

    await window
      .locator("[data-work-action-title]")
      .fill("Guided repository connection");
    await window
      .locator("[data-work-action-summary]")
      .fill("A guided connection flow directly addresses the observed abandonment.");
    await window
      .locator("[data-work-target-customer]")
      .fill("New engineering teams connecting their first repository");
    await window
      .locator("[data-work-success-measures]")
      .fill("80% complete setup; fewer permission-related support requests");
    await window
      .locator("[data-work-accepted-uncertainty]")
      .fill("Whether the guidance works equally well for every Git provider");
    await window.getByRole("button", { name: "Form Product Bet" }).click();

    await expect(window.locator("#work-graph-canvas")).toContainText(
      "Guided repository connection",
    );
    await expect(
      window.locator('[data-work-node-id]', { hasText: "Managed Delivery" }),
    ).toContainText("ready");

    await window
      .locator('[data-work-node-id]', { hasText: "Managed Delivery" })
      .click();
    await window.getByRole("button", { name: "Save path" }).click();
    await expect(window.locator("#work-graph-canvas")).toContainText("Implement");
    await expect(window.locator("#work-graph-canvas")).toContainText("Verify");
    await expect(window.locator("#work-graph-canvas")).not.toContainText("Shape");
    await expect(window.locator("#work-graph-canvas")).not.toContainText("Spec");
    await expect(window.locator("#work-graph-canvas")).not.toContainText("Tickets");

    await window.locator('[data-work-node-id]', { hasText: "Implement" }).click();
    await window.getByRole("button", { name: "Start session" }).click();
    await expect(window.locator("#work-graph-session-panel")).toBeVisible();
    await expect(window.locator("#work-graph-session-terminal")).toContainText(
      "IMPLEMENT_AGENT_COMPLETE",
    );
    await window.getByRole("button", { name: "Back to graph" }).click();
    await expect(
      window.locator('[data-work-node-id]', { hasText: "Implement" }),
    ).toContainText("review required");

    await window.locator('[data-work-node-id]', { hasText: "Implement" }).click();
    await window.getByRole("button", { name: "Accept contribution" }).click();
    await expect(
      window.locator('[data-work-node-id]', { hasText: "Implement" }),
    ).toContainText("completed");
    await expect(
      window.locator('[data-work-node-id]', { hasText: "Verify" }),
    ).toContainText("ready");

    await window.locator('[data-work-node-id]', { hasText: "Verify" }).click();
    await window.getByRole("button", { name: "Start session" }).click();
    await expect(window.locator("#work-graph-session-terminal")).toContainText(
      "VERIFICATION_AGENT_PASS",
    );
    await window.getByRole("button", { name: "Back to graph" }).click();
    await window.locator('[data-work-node-id]', { hasText: "Verify" }).click();
    await window.getByRole("button", { name: "Accept contribution" }).click();

    await expect(
      window.locator('[data-work-node-id]', { hasText: "Verify" }),
    ).toContainText("completed");
    await expect(
      window.locator('[data-work-node-id]', { hasText: "Managed Delivery" }),
    ).toContainText("completed");
    expect(pageErrors.map((error) => error.message)).toEqual([]);
  } finally {
    await electronApp.close();
  }
});
