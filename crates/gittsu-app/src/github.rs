//! GitHub composition: the OAuth App client ID, the HTTP client and the adapter from
//! Windows Credential Manager to the core [`CredentialStore`] contract.

use std::sync::Arc;

use gittsu_core::{AccessToken, CredentialStore, ForgeError};
use gittsu_github::{GitHubClient, GitHubConfig};
use gittsu_platform::{CredentialError, SecretStore};
use gittsu_workspace::ForgeServices;

/// Environment variable naming the GitHub OAuth / GitHub App client ID.
pub const CLIENT_ID_VARIABLE: &str = "GITTSU_GITHUB_CLIENT_ID";

/// Bundled public GitHub App client ID used when no runtime or build-time override is set.
pub const DEFAULT_CLIENT_ID: &str = "Iv23liPkFHV8QTZ98tcl";

/// The client ID from the run-time environment, else the one set when gittsu was built,
/// else the bundled default client ID.
#[must_use]
pub fn client_id() -> Option<String> {
    let runtime = std::env::var(CLIENT_ID_VARIABLE).ok();
    pick_client_id(
        runtime.as_deref(),
        option_env!("GITTSU_GITHUB_CLIENT_ID").or(Some(DEFAULT_CLIENT_ID)),
    )
}

fn pick_client_id(runtime: Option<&str>, built: Option<&str>) -> Option<String> {
    [runtime, built]
        .into_iter()
        .flatten()
        .map(str::trim)
        .find(|id| valid_client_id(id))
        .map(str::to_owned)
}

/// OAuth App client IDs are short ASCII identifiers such as `Ov23li...` or `Iv1.abc`.
fn valid_client_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// Builds the GitHub services when a client ID is configured.
#[must_use]
pub fn services() -> Option<ForgeServices> {
    let client_id = client_id()?;
    Some(ForgeServices {
        client: Arc::new(GitHubClient::new(GitHubConfig::github_com(client_id))),
        credentials: Arc::new(CredentialManagerStore),
    })
}

/// [`CredentialStore`] over Windows Credential Manager. Each call opens the entry, so
/// nothing secret stays in this value.
struct CredentialManagerStore;

impl CredentialStore for CredentialManagerStore {
    fn load(&self) -> Result<Option<AccessToken>, ForgeError> {
        let secret = SecretStore::github().and_then(|store| store.load());
        Ok(secret
            .map_err(|error| storage(&error))?
            .map(AccessToken::new))
    }

    fn save(&self, token: &AccessToken) -> Result<(), ForgeError> {
        SecretStore::github()
            .and_then(|store| store.save(token.expose()))
            .map_err(|error| storage(&error))
    }

    fn delete(&self) -> Result<(), ForgeError> {
        SecretStore::github()
            .and_then(|store| store.delete())
            .map_err(|error| storage(&error))
    }
}

fn storage(error: &CredentialError) -> ForgeError {
    ForgeError::Storage(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_ids_prefer_the_runtime_value_and_reject_malformed_text() {
        assert_eq!(
            pick_client_id(Some(" Ov23liRUNTIME "), Some("Iv1.built")),
            Some("Ov23liRUNTIME".to_owned())
        );
        assert_eq!(
            pick_client_id(Some("bad id\n"), Some("Iv1.built")),
            Some("Iv1.built".to_owned())
        );
        assert_eq!(pick_client_id(Some(""), None), None);
        assert_eq!(pick_client_id(None, Some(&"x".repeat(65))), None);
        assert_eq!(pick_client_id(Some("https://evil"), None), None);
    }

    #[test]
    fn storage_errors_name_the_failure_without_secrets() {
        let error = storage(&CredentialError::AccessDenied);
        assert_eq!(
            error,
            ForgeError::Storage("access to Credential Manager was denied".to_owned())
        );
    }
}
