import type { CliHarness_Serialize as CliHarness, HarnessId } from "./generated/bindings";
import { nativeDesktop, nativeTerminal } from "./native";

export const harnessNames: Record<HarnessId, string> = {
  codex: "Codex",
  claude: "Claude Code",
  opencode: "OpenCode",
};

export function bindAppSettings(onHarnessesChanged: (harnesses: CliHarness[]) => void) {
  const settings = document.querySelector<HTMLDialogElement>("#app-settings")!;
  const preferences = document.querySelector<HTMLDialogElement>("#app-preferences")!;
  const list = document.querySelector<HTMLElement>("#settings-harnesses")!;
  const status = document.querySelector<HTMLElement>("#settings-status")!;
  let busy = false;

  async function load() {
    const { harnesses } = await nativeTerminal.defaults();
    list.replaceChildren(...harnesses.map(row));
    return harnesses;
  }

  function showError(error: unknown) {
    status.textContent = error && typeof error === "object" && "message" in error
      ? String(error.message) : String(error);
  }

  async function update(name: HarnessId, reset: boolean) {
    if (busy) return;
    busy = true;
    status.textContent = "";
    const buttons = [...list.querySelectorAll("button")].filter(button => !button.disabled);
    for (const button of buttons) button.disabled = true;
    try {
      const path = reset ? null : await nativeDesktop.pickLauncher();
      if (!reset && path === null) return;
      await nativeDesktop.setHarnessOverride(name, path);
      onHarnessesChanged(await load());
      status.textContent = reset ? "Auto-detect restored." : "Launcher updated.";
      if (settings.open) list.querySelector<HTMLButtonElement>(`[data-browse="${name}"]`)?.focus();
    } catch (error) {
      showError(error);
    } finally {
      busy = false;
      for (const button of buttons) button.disabled = false;
    }
  }

  function row({ name, program, overridePath }: CliHarness) {
    const element = document.createElement("section");
    element.className = "harness-setting";
    const title = document.createElement("strong");
    title.textContent = harnessNames[name];
    const source = document.createElement("small");
    source.className = "harness-setting-source";
    source.textContent = overridePath ? "Custom launcher" : "Auto-detect";
    const path = document.createElement("small");
    path.className = "harness-setting-path";
    path.textContent = program ?? (overridePath ? `Unavailable: ${overridePath}` : "Launcher not found");
    const actions = document.createElement("div");
    actions.className = "harness-setting-actions";
    const browse = document.createElement("button");
    browse.type = "button";
    browse.className = "secondary";
    browse.textContent = "Browse…";
    browse.dataset.browse = name;
    browse.setAttribute("aria-label", `Browse for ${harnessNames[name]} launcher`);
    browse.addEventListener("click", () => void update(name, false));
    const reset = document.createElement("button");
    reset.type = "button";
    reset.className = "secondary";
    reset.textContent = "Reset to auto-detect";
    reset.disabled = !overridePath;
    reset.setAttribute("aria-label", `Reset ${harnessNames[name]} to auto-detect`);
    reset.addEventListener("click", () => void update(name, true));
    actions.append(browse, reset);
    element.append(title, actions, source, path);
    return element;
  }

  return nativeDesktop.listenMenu(action => {
    if (action === "app-preferences") {
      if (!preferences.open && !settings.open) preferences.showModal();
    } else if (action === "app-settings" && !settings.open && !preferences.open) {
      settings.showModal();
      if (busy) return;
      list.replaceChildren();
      status.textContent = "Loading launchers…";
      void load().then(() => { status.textContent = ""; }, showError);
    }
  });
}
