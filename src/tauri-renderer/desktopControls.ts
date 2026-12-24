import type { Terminal } from "@xterm/xterm";
import { SearchAddon } from "@xterm/addon-search";
import { WebLinksAddon } from "@xterm/addon-web-links";
import { getTerminalTheme, resolveTheme } from "../renderer/themeManager.js";
import { desktopShortcut, type DesktopShortcut } from "./desktopShortcuts";
import { pasteCurrentTerminal } from "./desktopClipboard";
import type { ProfileTheme } from "./generated/bindings";
import { nativeDesktop, nativeProfile } from "./native";

function element<T extends HTMLElement>(id: string): T {
  const target = document.getElementById(id);
  if (!target) throw new Error(`Desktop control is missing: ${id}`);
  return target as T;
}

export function createDesktopControls({
  mount,
  getTerminal,
  canWrite,
  sendInterrupt,
}: {
  mount: HTMLElement;
  getTerminal: () => Terminal;
  canWrite: () => boolean;
  sendInterrupt: () => void;
}) {
  const launcher = element<HTMLButtonElement>("terminal-launcher");
  const emptyLauncher = element<HTMLButtonElement>("terminal-empty-launch");
  const launchForm = element<HTMLFormElement>("terminal-launch");
  const launchLabel = element<HTMLInputElement>("terminal-label");
  const menu = element<HTMLDetailsElement>("desktop-menu");
  const menuActions = menu.querySelector<HTMLElement>(".desktop-menu-actions")!;
  const theme = element<HTMLSelectElement>("desktop-theme");
  const preferencesStatus = element("preferences-status");
  const find = element<HTMLFormElement>("terminal-find");
  const query = element<HTMLInputElement>("terminal-query");
  const result = element("desktop-result");
  const darkMode = window.matchMedia("(prefers-color-scheme: dark)");
  let returnFocus: HTMLElement | null = null;
  let preference: ProfileTheme = "system";
  let search: SearchAddon | undefined;

  function showError(error: unknown) {
    result.textContent = error && typeof error === "object" && "message" in error
      ? String(error.message)
      : String(error);
  }

  function applyTheme() {
    const resolved = resolveTheme(preference, darkMode);
    document.documentElement.dataset.theme = resolved;
    document.documentElement.style.colorScheme = resolved;
    theme.value = preference;
    getTerminal().options.theme = getTerminalTheme(resolved);
  }

  function openLauncher() {
    if (!launchForm.hidden) return;
    returnFocus = document.activeElement instanceof HTMLElement && document.activeElement !== document.body
      ? document.activeElement
      : launcher;
    launchForm.hidden = false;
    launcher.setAttribute("aria-expanded", "true");
    launchLabel.focus();
  }

  function closeLauncher(restoreFocus = false) {
    if (launchForm.hidden) return;
    launchForm.hidden = true;
    launcher.setAttribute("aria-expanded", "false");
    if (restoreFocus && returnFocus?.isConnected) returnFocus.focus();
    returnFocus = null;
  }

  function searchNext(incremental = false) {
    if (query.value) search?.findNext(query.value, { incremental });
    else search?.clearDecorations();
  }

  async function copy(interrupt: boolean) {
    const selection = terminalSelection();
    if (!selection) {
      if (interrupt) sendInterrupt();
      return;
    }
    await nativeDesktop.writeClipboard(selection);
    result.textContent = "Terminal selection copied";
  }

  function terminalSelection() {
    const selection = getTerminal().getSelection();
    if (selection) return selection;
    const dom = document.getSelection();
    return dom?.anchorNode && dom.focusNode && mount.contains(dom.anchorNode) && mount.contains(dom.focusNode)
      ? dom.toString()
      : "";
  }

  async function paste() {
    await pasteCurrentTerminal(getTerminal, canWrite, nativeDesktop.readClipboard);
  }

  const activateLink = (_event: MouseEvent, url: string) => {
    void nativeDesktop.openUrl(url).catch(showError);
  };

  function run(action: DesktopShortcut) {
    result.textContent = "";
    switch (action) {
      case "openLauncher": openLauncher(); break;
      case "dismissLauncher": closeLauncher(true); break;
      case "copyOrInterrupt": void copy(true).catch(showError); break;
      case "copyTerminal": void copy(false).catch(showError); break;
      case "pasteTerminal": if (canWrite()) void paste().catch(showError); break;
      case "findTerminal":
        find.hidden = false;
        query.focus();
        query.select();
        break;
      case "dismissFind":
        find.hidden = true;
        search?.clearDecorations();
        getTerminal().focus();
        break;
    }
  }

  function closeMenu(restoreFocus = false) {
    menu.open = false;
    if (restoreFocus) {
      if (menuActions.classList.contains("desktop-context-actions")) getTerminal().focus();
      else menu.querySelector("summary")?.focus();
    }
    menuActions.classList.remove("desktop-context-actions");
    menuActions.style.removeProperty("left");
    menuActions.style.removeProperty("top");
  }

  launcher.addEventListener("click", () => launchForm.hidden ? openLauncher() : closeLauncher(true));
  menu.addEventListener("click", (event) => {
    const button = event.target instanceof Element
      ? event.target.closest<HTMLButtonElement>("button[data-desktop-action]")
      : null;
    if (!button) return;
    closeMenu(true);
    run(button.dataset.desktopAction as DesktopShortcut);
  });
  mount.addEventListener("contextmenu", (event) => {
    event.preventDefault();
    closeLauncher();
    menu.open = true;
    menuActions.classList.add("desktop-context-actions");
    const bounds = menuActions.getBoundingClientRect();
    menuActions.style.left = `${Math.max(0, Math.min(event.clientX, window.innerWidth - bounds.width))}px`;
    menuActions.style.top = `${Math.max(0, Math.min(event.clientY, window.innerHeight - bounds.height))}px`;
    menuActions.querySelector("button")?.focus();
  });
  document.addEventListener("click", (event) => {
    if (!(event.target instanceof Node)) return;
    const target = event.target;
    if (!launcher.contains(target) && !emptyLauncher.contains(target) && !launchForm.contains(target) && !menu.contains(target)) {
      closeLauncher();
    }
    if (!menu.contains(target)) closeMenu();
  });
  document.addEventListener("keydown", (event) => {
    if (document.querySelector(".app-dialog[open]")) return;
    const target = event.target instanceof Element ? event.target : null;
    const focus = target && mount.contains(target)
      ? "terminal"
      : target?.closest("input, textarea, select, [contenteditable]")
        ? "editable"
        : "other";
    if (event.key === "Escape" && menu.open) {
      event.preventDefault();
      event.stopPropagation();
      closeMenu(true);
      return;
    }
    const action = desktopShortcut(event, { focus, launcherOpen: !launchForm.hidden, findOpen: !find.hidden });
    if (!action) return;
    event.preventDefault();
    event.stopPropagation();
    run(action);
  }, true);
  query.addEventListener("input", () => searchNext(true));
  find.addEventListener("submit", (event) => {
    event.preventDefault();
    searchNext();
  });
  element("terminal-find-close").addEventListener("click", () => run("dismissFind"));
  theme.addEventListener("change", () => {
    preferencesStatus.textContent = "";
    const previous = preference;
    preference = theme.value as ProfileTheme;
    applyTheme();
    theme.disabled = true;
    void nativeProfile.setTheme(preference).catch((error) => {
      preference = previous;
      applyTheme();
      preferencesStatus.textContent = error && typeof error === "object" && "message" in error
        ? String(error.message) : String(error);
    }).finally(() => {
      theme.disabled = false;
    });
  });
  darkMode.addEventListener("change", () => {
    if (preference === "system") applyTheme();
  });

  return {
    activateLink,
    openLauncher,
    closeLauncher,
    initTheme(initial: ProfileTheme) {
      preference = initial;
      applyTheme();
      theme.disabled = false;
    },
    attachTerminal(terminal: Terminal) {
      search = new SearchAddon();
      terminal.loadAddon(search);
      terminal.loadAddon(new WebLinksAddon(activateLink));
      applyTheme();
    },
  };
}
