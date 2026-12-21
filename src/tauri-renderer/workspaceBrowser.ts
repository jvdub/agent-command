import { nativeWorkspace } from "./native";
import { parseEditorLink } from "./editorLink";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { mountWorkspaceTree } from "./workspaceTree";
import type { SelectedWorkspace } from "./generated/bindings";

import { mountGitDrawer } from "./gitDrawer";

export function createWorkspaceBrowser(focusTerminal: () => void) {
  const drawer = mountGitDrawer(openFile, focusTerminal);
  const pick = document.querySelector<HTMLButtonElement>("#workspace-pick")!;
  const toggle = document.querySelector<HTMLButtonElement>("#workspace-toggle")!;
  const browser = document.querySelector<HTMLElement>("#workspace-browser")!;
  const title = document.querySelector<HTMLElement>("#workspace-name")!;
  const tree = document.querySelector<HTMLElement>("#workspace-tree")!;
  const failure = document.querySelector<HTMLElement>("#workspace-error")!;
  let selected: SelectedWorkspace | null = null;
  let editor: ReturnType<typeof import("./workspaceEditor").mountWorkspaceEditor> | undefined;
  let closeGuard: Promise<() => void> | undefined;

  async function openFile(id: number, relative: string, line = 1, column = 1) {
    try {
      const { mountWorkspaceEditor } = await import("./workspaceEditor");
      closeGuard ??= getCurrentWindow().onCloseRequested(event => {
        if (editor && !editor.close()) event.preventDefault();
      });
      await closeGuard;
      if (id !== selected?.id || pick.disabled) return;
      editor ??= mountWorkspaceEditor(document.querySelector<HTMLElement>("#workspace-editor")!, nativeWorkspace);
      await editor.open(id, relative, line, column);
    } catch {
      failure.textContent = "Could not load the file editor.";
      failure.hidden = false;
    }
  }

  function setVisible(visible: boolean) {
    browser.hidden = !visible;
    toggle.setAttribute("aria-expanded", String(visible));
  }

  function refresh() {
    if (!selected) return;
    const { id, name } = selected;
    drawer.refresh(id);
    void mountWorkspaceTree(tree, name, {
      list: (relative) => nativeWorkspace.list(id, relative),
      openFile: (relative) => void openFile(id, relative),
    });
  }

  async function pickFolder() {
    if (pick.disabled) return;
    if (editor && !editor.close()) return;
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
      return folder;
    } catch {
      failure.textContent = "Could not open that folder. Check its permissions and try again.";
      failure.hidden = false;
    } finally {
      pick.disabled = false;
    }
  }
  pick.addEventListener("click", pickFolder);
  toggle.addEventListener("click", () => setVisible(Boolean(browser.hidden)));
  document.querySelector("#workspace-refresh")!.addEventListener("click", refresh);
  async function openLink(target: string) {
    const location = parseEditorLink(target);
    if (!location || !selected) {
      failure.textContent = "Choose the workspace containing this file.";
      failure.hidden = false;
      return;
    }
    const { id } = selected;
    try {
      const relative = await nativeWorkspace.resolveLink(id, location.path);
      failure.hidden = true;
      await openFile(id, relative, location.line, location.column);
    } catch {
      failure.textContent = "Could not open this link in the selected workspace.";
      failure.hidden = false;
    }
  }
  return { openLink, pickFolder, setSession: drawer.setSession };
}
