/// <reference types="vite/client" />
import * as monaco from "monaco-editor/editor";
import "monaco-editor/languages/definitions/typescript/register.js";
import "monaco-editor/languages/definitions/javascript/register.js";
import "monaco-editor/languages/definitions/markdown/register.js";
import "monaco-editor/language/typescript/monaco.contribution.js";
import EditorWorker from "monaco-editor/editor/editor.worker.js?worker";
import TypescriptWorker from "monaco-editor/language/typescript/ts.worker.js?worker";
import "./workspaceEditor.css";

interface FileActions {
  read: (id: number, relative: string) => Promise<string>;
  save: (id: number, relative: string, expected: string, content: string) => Promise<void>;
}

interface OpenFile {
  id: number;
  relative: string;
  original: string;
  savedVersion: number;
  model: monaco.editor.ITextModel;
}

const environment: monaco.Environment = {
  getWorker(_moduleId, label) {
    if (label === "typescript" || label === "javascript") return new TypescriptWorker();
    return new EditorWorker();
  },
};
Object.assign(globalThis, { MonacoEnvironment: environment });

function failureMessage(reason: unknown) {
  switch (reason) {
    case "tooLarge": return "This file exceeds the 2 MiB editor limit.";
    case "notText": return "Only UTF-8 text files can be edited.";
    case "changed": return "The file changed on disk. Your edits are still here.";
    case "notFile": return "Choose a regular file.";
    default: return "Check file permissions and the selected workspace.";
  }
}

/** Load this module on the first file request so the terminal starts independently. */
export function mountWorkspaceEditor(host: HTMLElement, actions: FileActions, onVisibilityChange: (visible: boolean, opened: boolean) => void) {
  host.classList.add("workspace-editor");
  host.hidden = true;
  host.innerHTML = `
    <div class="workspace-editor-bar">
      <strong data-editor-path></strong>
      <span data-editor-message role="status"></span>
      <button type="button" data-editor-save disabled>Save</button>
      <button type="button" class="secondary" data-editor-close>Close</button>
    </div>
    <div class="workspace-editor-surface"></div>`;
  const title = host.querySelector<HTMLElement>("[data-editor-path]")!;
  const message = host.querySelector<HTMLElement>("[data-editor-message]")!;
  const saveButton = host.querySelector<HTMLButtonElement>("[data-editor-save]")!;
  const surface = host.querySelector<HTMLElement>(".workspace-editor-surface")!;
  const editor = monaco.editor.create(surface, {
    model: null,
    automaticLayout: true,
    editContext: false,
    minimap: { enabled: false },
    links: false,
    ariaLabel: "Workspace file",
    theme: getComputedStyle(document.documentElement).colorScheme === "light" ? "vs" : "vs-dark",
  });
  let current: OpenFile | undefined;
  let loading = false;
  let saving = false;

  function show(visible: boolean) {
    host.hidden = !visible;
    onVisibilityChange(visible, Boolean(current));
    if (visible) editor.layout();
  }

  function toggle() {
    if (!current || loading || saving) return !host.hidden;
    show(Boolean(host.hidden));
    if (!host.hidden) editor.focus();
    return !host.hidden;
  }

  function hide() {
    if (!host.hidden) show(false);
  }

  new MutationObserver(() => {
    monaco.editor.setTheme(document.documentElement.dataset.theme === "light" ? "vs" : "vs-dark");
  }).observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme"] });

  function dirty() {
    return !!current && current.savedVersion !== current.model.getAlternativeVersionId();
  }

  function update() {
    saveButton.disabled = saving || loading || !dirty();
    message.textContent = loading ? "Opening…" : saving ? "Saving…" : dirty() ? "Unsaved changes" : "";
  }

  function canClose() {
    return !saving && !loading && (!dirty() || window.confirm("Discard unsaved changes?"));
  }

  function close() {
    if (!canClose()) return false;
    editor.setModel(null);
    current?.model.dispose();
    current = undefined;
    show(false);
    return true;
  }

  async function save() {
    if (!current || !dirty() || saving || loading) return;
    const file = current;
    const content = file.model.getValue(monaco.editor.EndOfLinePreference.TextDefined, true);
    const version = file.model.getAlternativeVersionId();
    saving = true;
    update();
    try {
      await actions.save(file.id, file.relative, file.original, content);
      file.original = content;
      file.savedVersion = version;
      saving = false;
      update();
      if (!dirty()) message.textContent = "Saved";
    } catch (reason) {
      saving = false;
      update();
      message.textContent = "Save failed. " + failureMessage(reason);
    }
  }

  async function open(id: number, relative: string, line = 1, column = 1) {
    if (saving || loading) return false;
    if (current?.id !== id || current.relative !== relative) {
      if (!canClose()) return false;
      loading = true;
      show(true);
      editor.updateOptions({ readOnly: true });
      update();
      try {
        const original = await actions.read(id, relative);
        const uri = monaco.Uri.from({ scheme: "file", path: `/workspace-${id}/${relative}` });
        const model = monaco.editor.createModel(original, undefined, uri);
        editor.setModel(model);
        current?.model.dispose();
        current = { id, relative, original, savedVersion: model.getAlternativeVersionId(), model };
        title.textContent = relative;
        title.title = relative;
      } catch (reason) {
        loading = false;
        update();
        message.textContent = "Open failed. " + failureMessage(reason);
        return false;
      } finally {
        loading = false;
        editor.updateOptions({ readOnly: false });
      }
      update();
    }
    show(true);
    const position = current.model.validatePosition({ lineNumber: line, column });
    editor.setPosition(position);
    editor.revealPositionInCenterIfOutsideViewport(position);
    editor.focus();
    return true;
  }

  editor.onDidChangeModelContent(update);
  editor.addCommand(monaco.KeyMod.CtrlCmd | monaco.KeyCode.KeyS, () => void save());
  saveButton.addEventListener("click", () => void save());
  host.querySelector("[data-editor-close]")!.addEventListener("click", close);
  return { open, close, dirty, toggle, hide };
}
