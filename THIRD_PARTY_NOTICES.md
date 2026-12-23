# Third-Party Notices

Agentic Command includes third-party software. The principal Tauri runtime
components are listed below. Preserve their applicable license texts in
distributed builds.

| Component | License | Project |
| --- | --- | --- |
| Tauri and Tauri plugins | MIT or Apache-2.0 | https://github.com/tauri-apps/tauri |
| portable-pty | MIT | https://github.com/wezterm/wezterm |
| Specta and Tauri Specta | MIT | https://github.com/specta-rs/specta |
| Monaco Editor | MIT | https://github.com/microsoft/monaco-editor |
| xterm.js and addons | MIT | https://github.com/xtermjs/xterm.js |

The host uses the system webview (Microsoft Edge WebView2 on Windows and
WebKitGTK on Linux), subject to its own platform licensing and distribution
terms.

Dependency versions are listed in `package-lock.json` and
`src-tauri/Cargo.lock`. Before each public release, scan the final packaged
artifact and generate a complete license and notice report covering Rust and
JavaScript runtime dependencies and bundled redistributables. Preserve
applicable notices and third-party license texts.
