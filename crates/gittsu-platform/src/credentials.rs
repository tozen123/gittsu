//! Secret storage in Windows Credential Manager.
//!
//! The GitHub token is stored as a generic credential so it never touches gittsu's own
//! files. Errors carry fixed descriptions only: no secret, target name or platform text.

use std::sync::Arc;

use keyring_core::{CredentialStore, Entry, Error as KeyringError};
use thiserror::Error;

/// Credential service name shared by gittsu secrets.
const SERVICE: &str = "gittsu";

/// Credential user name of the GitHub sign-in token.
const GITHUB_USER: &str = "github";

/// Failures of the operating-system credential store.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum CredentialError {
    /// Windows refused access to Credential Manager.
    #[error("access to Credential Manager was denied")]
    AccessDenied,
    /// The saved value could not be read as text.
    #[error("the saved credential is unreadable")]
    Unreadable,
    /// Credential Manager reported another failure.
    #[error("Credential Manager could not complete the request")]
    Failed,
}

/// One secret in Windows Credential Manager.
pub struct SecretStore {
    entry: Entry,
}

impl std::fmt::Debug for SecretStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SecretStore")
    }
}

impl SecretStore {
    /// The GitHub sign-in token of the current Windows user.
    ///
    /// # Errors
    /// [`CredentialError`] when Credential Manager is unavailable.
    pub fn github() -> Result<Self, CredentialError> {
        Self::open(SERVICE, GITHUB_USER)
    }

    /// A secret identified by `service` and `user`, for example a disposable test entry.
    ///
    /// # Errors
    /// [`CredentialError`] when Credential Manager is unavailable or rejects the names.
    pub fn open(service: &str, user: &str) -> Result<Self, CredentialError> {
        let store: Arc<CredentialStore> =
            windows_native_keyring_store::Store::new().map_err(|error| classify(&error))?;
        let entry = Entry::new_in_store(&store, service, user).map_err(|error| classify(&error))?;
        Ok(Self { entry })
    }

    /// The saved secret, or `None` when nothing is saved.
    ///
    /// # Errors
    /// [`CredentialError`] when the credential cannot be read.
    pub fn load(&self) -> Result<Option<String>, CredentialError> {
        match self.entry.get_password() {
            Ok(secret) => Ok(Some(secret)),
            Err(KeyringError::NoEntry) => Ok(None),
            Err(error) => Err(classify(&error)),
        }
    }

    /// Saves or replaces the secret.
    ///
    /// # Errors
    /// [`CredentialError`] when the credential cannot be written.
    pub fn save(&self, secret: &str) -> Result<(), CredentialError> {
        self.entry
            .set_password(secret)
            .map_err(|error| classify(&error))
    }

    /// Removes the secret. Removing a missing secret succeeds.
    ///
    /// # Errors
    /// [`CredentialError`] when the credential cannot be removed.
    pub fn delete(&self) -> Result<(), CredentialError> {
        match self.entry.delete_credential() {
            Ok(()) | Err(KeyringError::NoEntry) => Ok(()),
            Err(error) => Err(classify(&error)),
        }
    }
}

// The keyring error can echo stored bytes, so only its category leaves this module.
fn classify(error: &KeyringError) -> CredentialError {
    match error {
        KeyringError::NoStorageAccess(_) => CredentialError::AccessDenied,
        KeyringError::BadEncoding(_) | KeyringError::BadDataFormat(..) => {
            CredentialError::Unreadable
        }
        _ => CredentialError::Failed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Removes the disposable entry even when an assertion fails.
    struct Cleanup<'a>(&'a SecretStore);

    impl Drop for Cleanup<'_> {
        fn drop(&mut self) {
            let _ = self.0.delete();
        }
    }

    #[test]
    fn secrets_round_trip_through_credential_manager() -> Result<(), CredentialError> {
        let user = format!("round-trip-{}", std::process::id());
        let store = SecretStore::open("gittsu-test", &user)?;
        let _cleanup = Cleanup(&store);

        assert_eq!(store.load()?, None);
        store.delete()?;
        store.save("first")?;
        assert_eq!(store.load()?.as_deref(), Some("first"));
        store.save("second")?;
        assert_eq!(store.load()?.as_deref(), Some("second"));
        store.delete()?;
        assert_eq!(store.load()?, None);
        Ok(())
    }

    #[test]
    fn debug_and_errors_reveal_no_secret() {
        let shown = format!(
            "{} {:?}",
            classify(&KeyringError::BadEncoding(b"gho_MARKER".to_vec())),
            classify(&KeyringError::NoEntry)
        );
        assert!(!shown.contains("MARKER"), "{shown}");
    }
}
