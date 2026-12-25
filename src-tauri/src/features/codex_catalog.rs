use serde_json::{json, Value};
use std::{path::Path, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::Command,
};

const UNAVAILABLE: &str = "Codex could not list models. Use its default or enter a model ID.";

async fn response(
    reader: &mut (impl AsyncBufRead + Unpin),
    id: usize,
) -> Result<Value, &'static str> {
    let mut line = String::new();
    loop {
        line.clear();
        if reader.read_line(&mut line).await.map_err(|_| UNAVAILABLE)? == 0 {
            return Err(UNAVAILABLE);
        }
        if let Ok(value) = serde_json::from_str::<Value>(&line) {
            if value["id"] == id {
                return value.get("result").cloned().ok_or(UNAVAILABLE);
            }
        }
    }
}

pub async fn list(program: &Path, directory: &Path) -> Result<Vec<String>, &'static str> {
    if !directory.is_absolute() || !directory.is_dir() {
        return Err("Choose an existing working directory before loading models.");
    }
    let mut command = Command::new(program);
    command
        .args(["app-server", "--listen", "stdio://"])
        .current_dir(directory)
        .env_remove(super::gateway::KEY_ENV)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
    let mut child = command.spawn().map_err(|_| UNAVAILABLE)?;
    let mut input = child.stdin.take().ok_or(UNAVAILABLE)?;
    let mut output = BufReader::new(child.stdout.take().ok_or(UNAVAILABLE)?.take(1024 * 1024));
    let result = tokio::time::timeout(Duration::from_secs(8), async {
        let init = json!({"method":"initialize","id":0,"params":{"clientInfo":{"name":"agentic-command","version":env!("CARGO_PKG_VERSION")}}});
        input.write_all(format!("{init}\n").as_bytes()).await.map_err(|_| UNAVAILABLE)?;
        response(&mut output, 0).await?;
        let list = json!({"method":"model/list","id":1,"params":{"limit":100,"includeHidden":false}});
        input.write_all(format!("{{\"method\":\"initialized\"}}\n{list}\n").as_bytes()).await.map_err(|_| UNAVAILABLE)?;
        let result = response(&mut output, 1).await?;
        let entries = result["data"].as_array().ok_or(UNAVAILABLE)?;
        Ok(entries.iter().filter_map(|entry| entry["model"].as_str())
            .filter(|model| super::gateway::model_id(model)).map(str::to_owned).collect())
    }).await.map_err(|_| UNAVAILABLE);
    let _ = child.kill().await;
    result?
}
