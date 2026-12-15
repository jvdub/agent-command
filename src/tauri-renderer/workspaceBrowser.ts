import { nativeWorkspace } from "./native";
import { mountWorkspaceTree } from "./workspaceTree";
import type { SelectedWorkspace } from "./generated/bindings";

export function createWorkspaceBrowser() {
  const pick = document.querySelector<HTMLButtonElement>("#workspace-pick")!;
  const toggle = document.querySelector<HTMLButtonElement>("#workspace-toggle")!;
  const browser = document.querySelector<HTMLElement>("#workspace-browser")!;
  const title = document.querySelector<HTMLElement>("#workspace-name")!;
  const tree = document.querySelector<HTMLElement>("#workspace-tree")!;
  const failure = document.querySelector<HTMLElement>("#workspace-error")!;
  let selected: SelectedWorkspace | null = null;

  function setVisible(visible: boolean) {
    browser.hidden = !visible;
    toggle.setAttribute("aria-expanded", String(visible));
  }

  function refresh() {
    if (!selected) return;
    const { id, name } = selected;
    void mountWorkspaceTree(tree, name, {
      list: (relative) => nativeWorkspace.list(id, relative),
    });
  }

  pick.addEventListener("click", async () => {
    pick.disabled = true;
    failure.hidden = true;
    try {
      const folder = await nativeWorkspace.pick();
      if (!folder) return;
      selected = folder;
      title.textContent = folder.name;
      title.title = folder.name;
      toggle.hidden = false;
      setVisible(true);
      refresh();
    } catch {
      failure.textContent = "Could not open that folder. Check its permissions and try again.";
      failure.hidden = false;
    } finally {
      pick.disabled = false;
    }
  });
  toggle.addEventListener("click", () => setVisible(browser.hidden));
  document.querySelector("#workspace-refresh")!.addEventListener("click", refresh);
}
