// This script is injected only by a native-smoke build with an isolated smoke profile.
(() => {
  const deadline = Date.now() + 15000;
  const report = (diagnostic) => window.__TAURI_INTERNALS__.invoke("health", { diagnostic });

  async function waitFor(predicate, label) {
    while (Date.now() < deadline) {
      if (predicate()) return;
      await new Promise((resolve) => setTimeout(resolve, 25));
    }
    throw new Error(`Timed out waiting for ${label}`);
  }

  window.addEventListener("DOMContentLoaded", async () => {
    try {
      const status = document.querySelector("#native-status");
      await waitFor(() => status.textContent === "Desktop host ready", "terminal initialization");

      document.querySelector("#terminal-program").value = "/bin/sh";
      document.querySelector("#terminal-args").value = JSON.stringify([
        "-c",
        "printf 'frame \\360\\237'; sleep 0.1; printf '\\230\\200\\n'; " +
          "printf '%s\\n' numbered-1 numbered-2 numbered-3; exit 29",
      ]);
      document.querySelector("#terminal-start").click();
      await waitFor(() => status.textContent === "Exited with code 29", "shell exit");
      const readRows = () => document.querySelector(".xterm-rows").textContent.replace(/\u00a0/g, " ");
      try {
        await waitFor(() => {
          const rows = readRows();
          return rows.includes("frame 😀") && /numbered-1\s*numbered-2\s*numbered-3/.test(rows);
        }, "Unicode and ordered markers in xterm");
      } catch (error) {
        throw new Error(`${error.message}: ${JSON.stringify(readRows().slice(0, 200))}`);
      }
      await report("terminal-stream-ready");
    } catch (error) {
      await report(String(error));
    }
  }, { once: true });
})();
