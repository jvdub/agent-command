import type { Terminal } from "@xterm/xterm";

type ClipboardTerminal = Pick<Terminal, "paste">;

export async function pasteCurrentTerminal(
  currentTerminal: () => ClipboardTerminal,
  canWrite: () => boolean,
  readClipboard: () => Promise<string>,
): Promise<void> {
  const target = currentTerminal();
  const text = await readClipboard();
  if (text && target === currentTerminal() && canWrite()) target.paste(text);
}
