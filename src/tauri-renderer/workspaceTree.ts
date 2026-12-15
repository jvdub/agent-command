interface TreeActions {
  list: (relative: string) => Promise<{
    entries: Array<{ name: string; directory: boolean }>;
    truncated: boolean;
  }>;
  openFile?: (relative: string) => void;
}

function message(text: string) {
  const item = document.createElement("li");
  item.className = "workspace-tree-message";
  item.textContent = text;
  return item;
}

/** Each mount captures one workspace grant. Late results only touch that mount. */
export function mountWorkspaceTree(host: HTMLElement, name: string, actions: TreeActions) {
  const root = document.createElement("ul");
  root.className = "workspace-tree";
  root.setAttribute("aria-label", name);
  host.replaceChildren(root);

  async function load(group: HTMLUListElement, parent: string) {
    group.setAttribute("aria-busy", "true");
    group.replaceChildren(message("Loading…"));
    try {
      const { entries, truncated } = await actions.list(parent);
      if (!host.contains(group)) return;
      entries.sort((a, b) => Number(b.directory) - Number(a.directory) || a.name.localeCompare(b.name));
      const items = document.createDocumentFragment();
      for (const entry of entries) {
        const relative = parent ? `${parent}/${entry.name}` : entry.name;
        const item = document.createElement("li");
        if (entry.directory) {
          const details = document.createElement("details");
          const summary = document.createElement("summary");
          summary.textContent = entry.name;
          const children = document.createElement("ul");
          details.append(summary, children);
          details.addEventListener("toggle", () => {
            if (details.open && !children.hasChildNodes()) void load(children, relative);
          });
          item.append(details);
        } else if (actions.openFile) {
          const file = document.createElement("button");
          file.type = "button";
          file.textContent = entry.name;
          file.addEventListener("click", () => actions.openFile?.(relative));
          item.append(file);
        } else {
          item.textContent = entry.name;
        }
        items.append(item);
      }
      if (truncated) items.append(message("More entries exist than can be displayed."));
      else if (!entries.length) items.append(message("Empty folder"));
      group.replaceChildren(items);
    } catch {
      if (!host.contains(group)) return;
      const notice = message("Could not read this folder. ");
      const retry = document.createElement("button");
      retry.type = "button";
      retry.textContent = "Retry";
      retry.addEventListener("click", () => void load(group, parent));
      notice.append(retry);
      group.replaceChildren(notice);
    } finally {
      group.removeAttribute("aria-busy");
    }
  }

  return load(root, "");
}
