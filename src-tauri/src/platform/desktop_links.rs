use tauri::Url;

pub(crate) fn external_url(value: &str) -> Result<Url, &'static str> {
    let value = value.trim();
    if value.is_empty() || value.chars().any(char::is_control) {
        return Err("Enter a valid URL");
    }
    let url = Url::parse(value).map_err(|_| "Enter a valid URL")?;
    match url.scheme() {
        "http" | "https" if url.host_str().is_some() => Ok(url),
        "vscode"
            if url.host_str() == Some("command")
                && url.path() == "/workbench.action.quickOpen"
                && url.username().is_empty()
                && url.password().is_none()
                && url.port().is_none() =>
        {
            Ok(url)
        }
        _ => Err("Only HTTP, HTTPS, and VS Code Quick Open links are supported"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_web_links_and_the_existing_quick_open_uri() {
        for value in [
            " http://localhost:8080/docs ",
            "https://example.test/path?q=a%20b#heading",
            "vscode://command/workbench.action.quickOpen?src%2Fmain.rs",
        ] {
            assert_eq!(external_url(value).unwrap().as_str(), value.trim());
        }
    }

    #[test]
    fn rejects_malformed_input_and_other_native_targets() {
        for value in [
            "",
            "example.test",
            "https://",
            "https://exam\nple.test",
            "file:///tmp/data",
            "javascript:alert(1)",
            "data:text/plain,hello",
            "ftp://example.test",
            "vscode://command/anyOtherCommand",
            "vscode://command/workbench.action.quickOpen/other",
            "vscode://unrelated/workbench.action.quickOpen",
            "vscode://user@command/workbench.action.quickOpen",
            "vscode://command:80/workbench.action.quickOpen",
        ] {
            assert!(external_url(value).is_err(), "{value:?}");
        }
    }
}
