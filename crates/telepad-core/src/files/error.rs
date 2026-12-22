//! Errors of copies, plans and archives that the app acts on (#300). What
//! the code branches on is a variant, never the text of a message.

use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FileError {
    /// The user cancelled.
    #[error("Cancelled")]
    Cancelled,
    /// An encrypted archive and no password given.
    #[error("This archive needs a password")]
    NeedPassword,
    /// The password does not open the archive.
    #[error("Wrong password")]
    WrongPassword,
    /// Anything else, as the user reads it.
    #[error("{0}")]
    Other(String),
}

impl FileError {
    /// The error of work that `cancel` may have stopped: cancelled when the
    /// flag is set, whatever the failing step said.
    pub fn after(cancel: &AtomicBool, e: impl Into<String>) -> Self {
        if cancel.load(Ordering::Relaxed) {
            FileError::Cancelled
        } else {
            FileError::Other(e.into())
        }
    }

    pub fn is_cancelled(&self) -> bool {
        matches!(self, FileError::Cancelled)
    }

    /// The archive asks for (another) password.
    pub fn wants_password(&self) -> bool {
        matches!(self, FileError::NeedPassword | FileError::WrongPassword)
    }
}

impl From<String> for FileError {
    fn from(e: String) -> Self {
        FileError::Other(e)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancel_comes_from_the_flag_not_the_text() {
        let on = AtomicBool::new(true);
        let off = AtomicBool::new(false);
        assert_eq!(FileError::after(&on, "broken pipe"), FileError::Cancelled);
        assert_eq!(
            FileError::after(&off, "Cancelled"),
            FileError::Other("Cancelled".into()),
            "a message is only a message"
        );
        assert_eq!(FileError::Cancelled.to_string(), "Cancelled");
        assert_eq!(FileError::WrongPassword.to_string(), "Wrong password");
        assert!(FileError::NeedPassword.wants_password());
        assert!(!FileError::Other("x".into()).wants_password());
    }
}
