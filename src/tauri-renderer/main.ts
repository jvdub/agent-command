import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import "@xterm/xterm/css/xterm.css";
import "../renderer/styles.css";
import "./terminal.css";
import { TERMINAL_OPTIONS } from "../renderer/constants.js";
import { getNativeHealth } from "./native";

const mount = document.querySelector<HTMLElement>("#terminal");
const status = document.querySelector<HTMLElement>("#native-status");
if (!mount || !status) throw new Error("Terminal view could not mount");

const terminal = new Terminal({
  ...TERMINAL_OPTIONS,
  disableStdin: true,
});
const fit = new FitAddon();
terminal.loadAddon(fit);
terminal.open(mount);
const observer = new ResizeObserver(() => fit.fit());
observer.observe(mount);

void getNativeHealth().then(
  ({ ready }) => {
    status.textContent = ready ? "Desktop host ready" : "Desktop host unavailable";
  },
  () => {
    status.textContent = "Desktop host unavailable";
  },
);
