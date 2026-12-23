import { createGitPlaybookController } from "../renderer/features/gitPlaybooks/gitPlaybookController.js";
import { nativeDesktop, nativeGit } from "./native";

export function mountGitDrawer(
  openFile: (id: number, path: string) => void,
  focusTerminal: () => void,
) {
  const list = document.querySelector<HTMLElement>("#modified-files-list")!;
  const meta = document.querySelector<HTMLElement>("#modified-files-meta")!;
  const ask = document.querySelector<HTMLButtonElement>("#ask-agent-button")!;
  let workspace: number | undefined;
  let process: number | null = null;
  let live = false;
  let target: { id: number; cwd: string; isRunning: true } | null = null;
  let scan = 0;
  let selection = 0;

  const controller = createGitPlaybookController({
    document,
    getSession: () => target,
    getTerminal: () => ({ terminal: { focus: focusTerminal } }),
    writeClipboardText: nativeDesktop.writeClipboard,
    async writeToSession(id: number, input: string) {
      if (workspace === undefined || target?.id !== id) throw new Error("Session changed.");
      try {
        await nativeGit.send(workspace, id, input);
      } catch (error) {
        throw new Error(error === "selectionExpired"
          ? "The selected agent or folder changed."
          : "Could not send the prompt. Check the session and prompt length before retrying.");
      }
    },
    markSessionInput() {},
    scheduleUiRefresh() {
      if (workspace !== undefined) void scanFiles(workspace);
    },
  });

  async function resolveTarget() {
    const request = ++selection;
    target = null;
    controller.setSession(null);
    ask.title = "Select a running agent launched in this folder.";
    if (!live || process === null || workspace === undefined) return;
    const id = process;
    try {
      const cwd = await nativeGit.target(workspace, id);
      if (request !== selection || !cwd) return;
      target = { id, cwd, isRunning: true };
      controller.setSession(target);
      ask.title = "Review a Git prompt for this agent.";
    } catch {
      if (request === selection) ask.title = "Could not check the current agent. Refresh to retry.";
    }
  }

  async function scanFiles(folder: number) {
    const request = ++scan;
    meta.textContent = "Checking…";
    list.replaceChildren();
    try {
      const { supported, files } = await nativeGit.changes(folder);
      if (request !== scan) return;
      meta.textContent = !supported ? "Git status unavailable" :
        files.length ? String(files.length) + " changed" : "No changes";
      const fragment = document.createDocumentFragment();
      for (const { filePath, status } of files) {
        const item = document.createElement("button");
        item.type = "button";
        item.className = "secondary modified-file";
        const code = document.createElement("code");
        code.textContent = status;
        code.title = status === "??" ? "Untracked" : "Index / working tree";
        item.append(code, filePath);
        item.disabled = status === "D " || status[1] === "D" || status === "DD";
        item.addEventListener("click", () => {
          if (request === scan) openFile(folder, filePath);
        });
        fragment.append(item);
      }
      list.replaceChildren(fragment);
    } catch {
      if (request === scan) meta.textContent = "Could not read changes. Refresh to retry.";
    }
  }

  return {
    clear() {
      workspace = undefined;
      scan++;
      controller.clearSession();
      void resolveTarget();
      meta.textContent = "";
      list.replaceChildren();
    },
    refresh(id: number) {
      if (workspace !== id) controller.clearSession();
      workspace = id;
      void resolveTarget();
      void scanFiles(id);
    },
    setSession(id: number | null, running: boolean) {
      if (id === process && running === live) return;
      controller.prepareForSessionChange(id);
      process = id;
      live = running;
      void resolveTarget();
    },
  };
}
