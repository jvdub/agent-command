const fs = require("fs");
const path = require("path");
const { test, expect } = require("@playwright/test");

test("Session Console exposes only interactive sessions", async ({ page }) => {
  const rendererDir = path.resolve(__dirname, "..", "src", "renderer");
  const html = fs
    .readFileSync(path.join(rendererDir, "index.html"), "utf8")
    .replace(/<script\b[^>]*>[\s\S]*?<\/script>/gu, "");
  const styles = [
    fs.readFileSync(path.join(rendererDir, "styles.css"), "utf8"),
    fs.readFileSync(path.join(rendererDir, "workGraph.css"), "utf8"),
  ].join("\n");

  await page.setContent(html, { waitUntil: "domcontentloaded" });
  await page.addStyleTag({ content: styles });

  await expect(page.locator("#session-tabs-list")).toBeVisible();
  await expect(page.locator("#new-session-button")).toBeVisible();
  await expect(page.locator("#new-managed-run-button")).toBeHidden();
  await expect(page.locator("#legacy-managed-run-navigation")).toBeHidden();
  await expect(
    page.getByRole("button", { name: "Create managed run" }),
  ).toHaveCount(0);
});
