export type DesktopShortcut =
  | "openLauncher"
  | "dismissLauncher"
  | "copyOrInterrupt"
  | "copyTerminal"
  | "pasteTerminal"
  | "findTerminal"
  | "dismissFind";

type ShortcutKey = Pick<
  KeyboardEvent,
  "key" | "ctrlKey" | "metaKey" | "altKey" | "shiftKey" | "repeat" | "isComposing" | "defaultPrevented"
>;

interface ShortcutContext {
  focus: "terminal" | "editable" | "other";
  launcherOpen: boolean;
  findOpen: boolean;
}

export function desktopShortcut(key: ShortcutKey, context: ShortcutContext): DesktopShortcut | null {
  if (key.defaultPrevented || key.isComposing || key.repeat || key.altKey) return null;
  if (key.key === "Escape") {
    if (key.ctrlKey || key.metaKey || key.shiftKey) return null;
    if (context.launcherOpen) return "dismissLauncher";
    if (context.findOpen) return "dismissFind";
    return null;
  }

  if (!key.ctrlKey && !key.metaKey) return null;
  const pressed = key.key.toLowerCase();
  if (pressed === "n" && key.shiftKey && !context.launcherOpen) return "openLauncher";
  if (context.focus !== "terminal" || context.launcherOpen) return null;

  if (pressed === "c") return key.shiftKey ? "copyTerminal" : "copyOrInterrupt";
  if (pressed === "v") return "pasteTerminal";
  if (pressed === "f" && !key.shiftKey) return "findTerminal";
  return null;
}
