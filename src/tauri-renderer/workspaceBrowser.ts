import { nativeWorkspace } from "./native";
import { parseEditorLink } from "./editorLink";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { mountWorkspaceTree } from "./workspaceTree";
import type { SelectedWorkspace } from "./generated/bindings";

import { mountGitDrawer } from "./gitDrawer";

export function createWorkspaceBrowser(focusTerminal: () => void) {
  const drawer = mountGitDrawer(openFile, () => {
    editor?.hide();
    focusTerminal();
  });
  const pick = document.querySelector<HTMLButtonElement>("#workspace-pick")!;
  const toggle = document.querySelector<HTMLButtonElement>("#workspace-toggle")!;
  const editorToggle = document.querySelector<HTMLButtonElement>("#workspace-editor-toggle")!;
  const browser = document.querySelector<HTMLElement>("#workspace-browser")!;
  const title = document.querySelector<HTMLElement>("#workspace-name")!;
  const tree = document.querySelector<HTMLElement>("#workspace-tree")!;
  const failure = document.querySelector<HTMLElement>("#workspace-error")!;
  let selected: SelectedWorkspace | null = null;
  let selectedSessionDirectory: string | null = null;
  let followedSession: number | null = null;
  let followedDirectory: string | null = null;
  let selectionRevision = 0;
  let selectionQueue = Promise.resolve();
  let selectingSession = false;
  let userCollapsed = false;
  let editor: ReturnType<typeof import("./workspaceEditor").mountWorkspaceEditor> | undefined;
  let closeGuard: Promise<() => void> | undefined;

  async function openFile(id: number, relative: string, line = 1, column = 1) {
    try {
      const { mountWorkspaceEditor } = await import("./workspaceEditor");
      closeGuard ??= getCurrentWindow().onCloseRequested(event => {
        if (editor && !editor.close()) event.preventDefault();
      });
      await closeGuard;
      if (id !== selected?.id || pick.disabled) return false;
      editor ??= mountWorkspaceEditor(document.querySelector<HTMLElement>("#workspace-editor")!, nativeWorkspace, (visible, opened) => {
        editorToggle.hidden = !opened;
        editorToggle.setAttribute("aria-expanded", String(visible));
      });
      return await editor.open(id, relative, line, column);
    } catch {
      failure.textContent = "Could not load the file editor.";
      failure.hidden = false;
      return false;
    }
  }

  function setVisible(visible: boolean) {
    browser.hidden = !visible;
    toggle.setAttribute("aria-expanded", String(visible));
  }

  function refresh() {
    if (!selected) {
      if (!pick.disabled && followedSession !== null && followedDirectory !== null) {
        const id = followedSession;
        const directory = followedDirectory;
        followedSession = null;
        followSession(id, directory);
      }
      return;
    }
    const { id, name } = selected;
    drawer.refresh(id);
    void mountWorkspaceTree(tree, name, {
      list: (relative) => nativeWorkspace.list(id, relative),
      openFile: (relative) => openFile(id, relative),
    });
  }

  function prepareSessionChange(directory: string | null) {
    return (directory !== null && selectedSessionDirectory === directory) || !editor || editor.close();
  }

  function selectFolder(
    select: () => Promise<SelectedWorkspace | null>,
    directory: string | null,
    reveal: boolean,
  ) {
    const revision = ++selectionRevision;
    selectingSession = directory !== null;
    pick.disabled = true;
    failure.hidden = true;
    const selection = selectionQueue.then(async () => {
      if (revision !== selectionRevision) return;
      try {
        const folder = await select();
        if (revision !== selectionRevision || !folder) return;
        selected = folder;
        selectedSessionDirectory = directory;
        title.textContent = folder.name;
        title.title = directory ?? folder.name;
        toggle.hidden = false;
        if (reveal || !userCollapsed) setVisible(true);
        refresh();
      } catch {
        if (revision !== selectionRevision) return;
        if (directory !== null) tree.textContent = "This session's folder could not be opened.";
        failure.textContent = "Could not open that folder. Check its permissions and try again.";
        failure.hidden = false;
      } finally {
        if (revision === selectionRevision) {
          pick.disabled = false;
          selectingSession = false;
        }
      }
    });
    selectionQueue = selection;
    return selection;
  }

  function followSession(id: number | null, directory: string | null) {
    if (id === followedSession && directory === followedDirectory) return;
    followedSession = id;
    followedDirectory = directory;
    if (id === null || directory === null) {
      if (selectingSession) {
        selectionRevision++;
        selectingSession = false;
        pick.disabled = false;
        tree.textContent = "Open a folder to browse files.";
      }
      return;
    }
    if (selected && selectedSessionDirectory === directory && !pick.disabled) return;
    if (!prepareSessionChange(directory)) return;
    selected = null;
    selectedSessionDirectory = null;
    drawer.clear();
    title.textContent = directory.replace(/[\\/]+$/, "").split(/[\\/]/).pop() || directory;
    title.title = directory;
    tree.textContent = "Loading files…";
    toggle.hidden = false;
    if (!userCollapsed) setVisible(true);
    void selectFolder(() => nativeWorkspace.forSession(id), directory, false);
  }

  function pickFolder() {
    if (pick.disabled || !prepareSessionChange(null)) return;
    userCollapsed = false;
    return selectFolder(nativeWorkspace.pick, null, true);
  }

  pick.addEventListener("click", pickFolder);
  editorToggle.addEventListener("click", () => {
    if (editor && !editor.toggle()) focusTerminal();
  });
  toggle.addEventListener("click", () => {
    userCollapsed = !browser.hidden;
    setVisible(!userCollapsed);
  });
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
  return {
    openLink, pickFolder, prepareSessionChange, followSession, setSession: drawer.setSession,
    returnToTerminal: () => editor?.hide(),
  };
}
