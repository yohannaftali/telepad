//! The OS password store as the runtime uses it (#299): saved database
//! passwords, Portainer tokens and Remote Desktop passwords. Behind a trait so
//! that tests never touch the user's real store, and so that every call is
//! made from a worker thread: on Linux the Secret Service goes over D-Bus and
//! may wait for an unlock prompt.

use telepad_core::db::secret;
use telepad_core::secret::Secret;
use telepad_core::{platform, portainer};

pub trait Vault: Send + Sync {
    /// The store can be used at all.
    fn available(&self) -> Result<(), String>;
    /// A database password, by `DbTarget::key`.
    fn db_load(&self, key: &str) -> Result<Option<Secret>, String>;
    fn db_save(&self, key: &str, password: &Secret) -> Result<(), String>;
    fn db_forget(&self, key: &str) -> Result<(), String>;
    /// A Portainer's API token, by its name.
    fn token_load(&self, name: &str) -> Result<Option<Secret>, String>;
    fn token_save(&self, name: &str, token: &Secret) -> Result<(), String>;
    fn token_forget(&self, name: &str) -> Result<(), String>;
    /// A Remote Desktop password, by address (Windows Credential Manager).
    fn rdp_saved(&self, address: &str) -> bool;
    fn rdp_save(&self, address: &str, user: &str, password: &str) -> Result<(), String>;
    fn rdp_forget(&self, address: &str) -> Result<(), String>;
}

/// The real store of this computer.
pub struct OsVault;

impl Vault for OsVault {
    fn available(&self) -> Result<(), String> {
        secret::available()
    }
    fn db_load(&self, key: &str) -> Result<Option<Secret>, String> {
        secret::load(key)
    }
    fn db_save(&self, key: &str, password: &Secret) -> Result<(), String> {
        secret::save(key, password)
    }
    fn db_forget(&self, key: &str) -> Result<(), String> {
        secret::forget(key)
    }
    fn token_load(&self, name: &str) -> Result<Option<Secret>, String> {
        portainer::load_token(name)
    }
    fn token_save(&self, name: &str, token: &Secret) -> Result<(), String> {
        portainer::save_token(name, token)
    }
    fn token_forget(&self, name: &str) -> Result<(), String> {
        portainer::forget_token(name)
    }
    fn rdp_saved(&self, address: &str) -> bool {
        platform::rdp_credential_saved(address)
    }
    fn rdp_save(&self, address: &str, user: &str, password: &str) -> Result<(), String> {
        platform::save_rdp_credential(address, user, password)
    }
    fn rdp_forget(&self, address: &str) -> Result<(), String> {
        platform::forget_rdp_credential(address)
    }
}

/// Move a Portainer's token along with a save or rename: `token` typed now,
/// `renamed` the old name when the name changed (names differing only in
/// case share one entry).
pub fn move_token(
    v: &dyn Vault,
    name: &str,
    token: Option<&Secret>,
    renamed: Option<&str>,
) -> Result<(), String> {
    match (token, renamed) {
        (Some(t), Some(o)) => v.token_save(name, t).and_then(|()| v.token_forget(o)),
        (Some(t), None) => v.token_save(name, t),
        (None, Some(o)) => v.token_load(o).and_then(|t| match t {
            Some(t) => v.token_save(name, &t).and_then(|()| v.token_forget(o)),
            None => Ok(()),
        }),
        (None, None) => Ok(()),
    }
}
