import { nativeGateway } from "./native";

function message(error: unknown) {
  return error && typeof error === "object" && "message" in error ? String(error.message) : String(error);
}

export function bindModelConnection() {
  const settings = document.querySelector<HTMLDialogElement>("#app-settings")!;
  const form = document.querySelector<HTMLFormElement>("#gateway-settings")!;
  const url = document.querySelector<HTMLInputElement>("#gateway-url")!;
  const key = document.querySelector<HTMLInputElement>("#gateway-key")!;
  const test = document.querySelector<HTMLButtonElement>("#gateway-test")!;
  const remove = document.querySelector<HTMLButtonElement>("#gateway-remove")!;
  const save = form.querySelector<HTMLButtonElement>("[type=submit]")!;
  const status = document.querySelector<HTMLElement>("#gateway-status")!;
  const controls = document.querySelector<HTMLElement>("#launch-model-settings")!;
  const connectionRow = document.querySelector<HTMLElement>("#launch-connection-row")!;
  const connection = document.querySelector<HTMLSelectElement>("#launch-connection")!;
  const modelIdRow = document.querySelector<HTMLElement>("#launch-model-id-row")!;
  const modelId = document.querySelector<HTMLInputElement>("#launch-model-id")!;
  const codexModels = document.querySelector<HTMLDataListElement>("#launch-codex-models")!;
  const loadCodex = document.querySelector<HTMLButtonElement>("#launch-load-codex-models")!;
  const directory = document.querySelector<HTMLInputElement>("#terminal-directory")!;
  const gatewayModelRow = document.querySelector<HTMLElement>("#launch-gateway-model-row")!;
  const gatewayModel = document.querySelector<HTMLSelectElement>("#launch-gateway-model")!;
  const launchStatus = document.querySelector<HTMLElement>("#launch-model-status")!;
  let endpoint: string | null = null;
  let selectedHarness = "";
  let codex = false;
  let busy = false;
  let revision = 0;

  function updateButtons() {
    save.disabled = busy;
    remove.disabled = busy || endpoint === null;
    test.disabled = remove.disabled || url.value !== endpoint;
  }

  function saved(value: string | null) {
    endpoint = value;
    url.value = value ?? "";
    connection.options[1].disabled = !value;
    if (!value) connection.value = "native";
    updateButtons();
    status.textContent = value ? "Key saved in the OS credential store." : "No key saved.";
    if (connection.value === "litellm") void refreshModels();
    else render();
  }

  async function run(operation: () => Promise<void>) {
    if (busy) return;
    busy = true;
    updateButtons();
    status.textContent = "";
    try { await operation(); }
    catch (error) { status.textContent = message(error); }
    finally { busy = false; updateButtons(); }
  }

  function render() {
    const viaGateway = codex && connection.value === "litellm";
    connectionRow.hidden = !codex;
    modelIdRow.hidden = viaGateway;
    loadCodex.hidden = !codex || viaGateway;
    gatewayModelRow.hidden = !viaGateway;
    if (!viaGateway) launchStatus.textContent = "";
  }

  async function refreshModels() {
    render();
    const request = ++revision;
    if (!codex || connection.value !== "litellm" || !endpoint) return;
    const current = endpoint;
    gatewayModel.disabled = true;
    gatewayModel.replaceChildren(new Option("Choose a model", ""));
    launchStatus.textContent = "Loading LiteLLM models…";
    try {
      const models = await nativeGateway.models(current);
      if (request !== revision) return;
      gatewayModel.append(...models.map(model => new Option(model, model)));
      gatewayModel.disabled = models.length === 0;
      launchStatus.textContent = models.length ? "" : "LiteLLM returned no models for this key.";
    } catch (error) {
      if (request === revision) launchStatus.textContent = message(error);
    }
  }

  form.addEventListener("submit", event => {
    event.preventDefault();
    void run(async () => {
      const pending = nativeGateway.save(url.value, key.value);
      key.value = "";
      saved(await pending);
    });
  });
  url.addEventListener("input", updateButtons);
  test.addEventListener("click", () => void run(async () => {
    if (!endpoint) return;
    const models = await nativeGateway.models(endpoint);
    status.textContent = `Connected. ${models.length} models available.`;
  }));
  remove.addEventListener("click", () => void run(async () => {
    await nativeGateway.remove();
    saved(null);
  }));
  settings.addEventListener("close", () => { key.value = ""; });
  connection.addEventListener("change", () => void refreshModels());
  loadCodex.addEventListener("click", async () => {
    const request = ++revision;
    const folder = directory.value;
    loadCodex.disabled = true;
    launchStatus.textContent = "Loading Codex models…";
    try {
      const available = await nativeGateway.codexModels(folder);
      if (request !== revision || directory.value !== folder) return;
      codexModels.replaceChildren(...available.map(model => new Option(model, model)));
      launchStatus.textContent = available.length ? "Choose or enter a model ID." : "Codex returned no models.";
      modelId.focus();
    } catch (error) {
      if (request === revision) launchStatus.textContent = message(error);
    } finally { loadCodex.disabled = false; }
  });
  void run(async () => saved(await nativeGateway.status()));

  return {
    selectHarness(harness: string) {
      if (harness !== selectedHarness) modelId.value = "";
      selectedHarness = harness;
      controls.hidden = !harness;
      const next = harness === "codex";
      if (next !== codex) {
        codex = next;
        connection.value = "native";
        ++revision;
        codexModels.replaceChildren();
      }
      render();
    },
    selection() {
      if (codex && connection.value === "litellm") {
        if (!endpoint || !gatewayModel.value || gatewayModel.disabled) throw new Error("Choose a model from the LiteLLM catalog before starting.");
        return { gateway: endpoint, model: gatewayModel.value };
      }
      return { gateway: null, model: modelId.value.trim() || null };
    },
  };
}
