const { test, expect } = require("@playwright/test");
const { launchElectronApp } = require("./helpers/electronApp");

test("periodic refresh preserves the Work Graph workspace", async ({}, testInfo) => {
  const { electronApp, window } = await launchElectronApp(
    testInfo,
    "work-graph-workspace-appdata",
  );

  try {
    await window.locator("#work-graph-switch").click();
    await expect(window.locator("#work-graph-view")).toBeVisible();
    await expect(window.locator("#work-graph-switch")).toHaveAttribute(
      "aria-pressed",
      "true",
    );

    // app.js refreshes visible UI every three seconds. The selected workspace
    // must survive that refresh even when no terminal session is active.
    await window.waitForTimeout(3_500);

    await expect(window.locator("#work-graph-view")).toBeVisible();
    await expect(window.locator("#work-graph-switch")).toHaveAttribute(
      "aria-pressed",
      "true",
    );
  } finally {
    await electronApp.close();
  }
});
