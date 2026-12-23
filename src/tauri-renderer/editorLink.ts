/** Parse location syntax only. Rust resolves the path against the current folder grant. */
export function parseEditorLink(target: string) {
  let path = target.trim();
  const fragment = /#L(\d+)(?:C(\d+))?$/i.exec(path);
  if (fragment) path = path.slice(0, fragment.index);
  const suffix = /:(\d+)(?::(\d+))?$/.exec(path);
  if (suffix) path = path.slice(0, suffix.index);
  const location = fragment ?? suffix;
  const line = Number(location?.[1] ?? 1);
  const column = Number(location?.[2] ?? 1);
  if (![line, column].every((value) => Number.isSafeInteger(value) && value > 0)) return null;
  if (/^(vscode:\/\/file\/|file:\/\/\/)/i.test(path)) {
    try {
      path = decodeURIComponent(path.replace(/^(vscode:\/\/file\/|file:\/\/\/)/i, "/"));
    } catch {
      return null;
    }
    if (/^\/[a-z]:\//i.test(path)) path = path.slice(1);
  }
  if (/^[a-z][\w+.-]*:/i.test(path) && !/^[a-z]:[\\/]/i.test(path)) return null;
  path = path.replace(/^\.\//, "");
  if (!path || path.includes("\0") || /^[\\/]{2}/.test(path)) return null;
  return { path, line, column };
}
export function editorLinks(text: string, row: number, open: (target: string) => void) {
  const locations = /(?:vscode:\/\/file\/|file:\/\/\/|(?:[A-Za-z]:)?[\\/]|\.\.?[\\/])[^\s<>"']+|[\w.-]+(?:[\\/][\w.-]+)*\.\w+(?::\d+(?::\d+)?|#L\d+(?:C\d+)?)?/gi;
  return Array.from(text.matchAll(locations))
    .filter(match => match.index === 0 || /[\s(\[]/.test(text[match.index - 1]))
    .map(match => ({
      text: match[0],
      range: {
        start: { x: match.index + 1, y: row },
        end: { x: match.index + match[0].length, y: row },
      },
      activate: () => open(match[0]),
    }));
}
