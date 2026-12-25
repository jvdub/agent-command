use crate::infrastructure::credentials;
use serde::{Deserialize, Serialize};
use std::{path::Path, time::Duration};
use tauri::Url;
use zeroize::Zeroizing;

pub const KEY_ENV: &str = "AGENTIC_COMMAND_LITELLM_KEY";
const STORE_ERROR: &str = "Could not access the OS credential store. Unlock it and try again.";

pub struct Gateway(String);

#[derive(Serialize)]
struct Credential<'a> {
    url: &'a str,
    key: &'a str,
}

#[derive(Deserialize)]
struct StoredCredential {
    url: String,
    key: String,
}

impl Gateway {
    pub fn new(profile: &Path) -> Self {
        Self(format!(
            "com.jvdub.agentic-command.tauri/litellm/v1/{}",
            profile.display()
        ))
    }

    fn read(&self) -> Result<Option<(String, Zeroizing<String>)>, &'static str> {
        credentials::read(&self.0)
            .map_err(|_| STORE_ERROR)?
            .map(|bytes| {
                let value: StoredCredential =
                    serde_json::from_slice(&bytes).map_err(|_| STORE_ERROR)?;
                Ok((value.url, Zeroizing::new(value.key)))
            })
            .transpose()
    }

    pub fn status(&self) -> Result<Option<String>, &'static str> {
        Ok(self.read()?.map(|(url, _)| url))
    }

    pub fn save(&self, endpoint: &str, key: &str) -> Result<String, &'static str> {
        let url = endpoint_url(endpoint)?;
        let key = key.trim();
        if key.is_empty() || key.len() > 1024 || !key.bytes().all(|byte| byte.is_ascii_graphic()) {
            return Err("Enter a valid LiteLLM virtual key.");
        }
        let json = Zeroizing::new(
            serde_json::to_vec(&Credential { url: &url, key }).map_err(|_| STORE_ERROR)?,
        );
        credentials::write(&self.0, &json).map_err(|_| STORE_ERROR)?;
        Ok(url)
    }

    pub fn remove(&self) -> Result<(), &'static str> {
        credentials::remove(&self.0).map_err(|_| STORE_ERROR)
    }

    pub fn key_for(&self, endpoint: &str) -> Result<Zeroizing<String>, &'static str> {
        let (saved, key) = self
            .read()?
            .ok_or("Save a LiteLLM key in Settings first.")?;
        if endpoint != saved {
            return Err("The saved gateway has changed. Select the current connection to start a new session.");
        }
        Ok(key)
    }
}

fn endpoint_url(raw: &str) -> Result<String, &'static str> {
    let mut url = Url::parse(raw.trim()).map_err(|_| "Enter a valid HTTPS gateway URL.")?;
    if url.scheme() != "https"
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || url.as_str().len() > 1024
    {
        return Err("Use an HTTPS gateway URL without credentials, a query, or a fragment.");
    }
    let path = url.path().trim_end_matches('/');
    if !path.ends_with("/v1") {
        url.set_path(&format!("{path}/v1"));
    }
    Ok(url.as_str().trim_end_matches('/').to_owned())
}

#[derive(Deserialize)]
struct ModelList {
    data: Vec<Model>,
}

#[derive(Deserialize)]
struct Model {
    id: String,
}

pub fn model_id(value: &str) -> bool {
    !value.is_empty()
        && !value.starts_with('-')
        && value.len() <= 256
        && value.bytes().all(|byte| byte.is_ascii_graphic())
}

pub async fn models(endpoint: &str, key: &str) -> Result<Vec<String>, &'static str> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(8))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| "Could not initialize HTTPS.")?;
    let mut response = client
        .get(format!("{}/models", endpoint_url(endpoint)?))
        .bearer_auth(key)
        .send()
        .await
        .map_err(|_| "Could not reach LiteLLM. Check the URL, network, and TLS certificate.")?;
    if matches!(response.status().as_u16(), 401 | 403) {
        return Err("LiteLLM rejected the credential or denied access to model discovery.");
    }
    if !response.status().is_success() {
        return Err("LiteLLM did not return a successful model list.");
    }
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "Could not read the LiteLLM model list.")?
    {
        if body.len() + chunk.len() > 1024 * 1024 {
            return Err("The LiteLLM model list is too large.");
        }
        body.extend_from_slice(&chunk);
    }
    let list: ModelList =
        serde_json::from_slice(&body).map_err(|_| "LiteLLM returned an invalid model list.")?;
    let mut models: Vec<_> = list
        .data
        .into_iter()
        .map(|entry| entry.id)
        .filter(|id| model_id(id) && !id.contains('*'))
        .collect();
    models.sort_unstable();
    models.dedup();
    Ok(models)
}

pub fn codex_args(endpoint: &str, model: &str) -> Vec<String> {
    let provider = "agentic_command_litellm";
    [
        format!("model_provider={provider}"),
        format!("model_providers.{provider}.name=LiteLLM"),
        format!("model_providers.{provider}.base_url={endpoint}"),
        format!("model_providers.{provider}.env_key={KEY_ENV}"),
        format!("model_providers.{provider}.wire_api=responses"),
    ]
    .into_iter()
    .flat_map(|value| ["-c".into(), value])
    .chain(["--model".into(), model.into()])
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gateway_urls_are_canonical_and_exclude_insecure_forms() {
        assert_eq!(
            endpoint_url("https://example.test/proxy/").unwrap(),
            "https://example.test/proxy/v1"
        );
        assert_eq!(
            endpoint_url("https://example.test/v1/").unwrap(),
            "https://example.test/v1"
        );
        for url in [
            "http://example.test",
            "https://user@example.test",
            "https://example.test/?key=x",
            "https://example.test/#x",
        ] {
            assert!(endpoint_url(url).is_err());
        }
    }

    #[test]
    #[cfg_attr(
        target_os = "linux",
        ignore = "requires an unlocked Secret Service keyring"
    )]
    fn os_credential_is_scoped_replaceable_and_removable() {
        let path = tempfile::tempdir().unwrap();
        let gateway = Gateway::new(path.path());
        let endpoint = gateway
            .save("https://example.test", "fixture-first")
            .unwrap();
        let status = gateway.status();
        let other = gateway.key_for("https://other.test/v1");
        let replaced = gateway.save(&endpoint, "fixture-next");
        let value = gateway.key_for(&endpoint);
        gateway.remove().unwrap();
        assert_eq!(status.unwrap().as_deref(), Some(endpoint.as_str()));
        assert!(other.is_err());
        replaced.unwrap();
        assert_eq!(&**value.unwrap(), "fixture-next");
        assert!(gateway.status().unwrap().is_none());
    }
}
