//! Passwords, passphrases and tokens while Telepad holds them.

use std::fmt;

use zeroize::Zeroizing;

/// A password that never shows up in `Debug` output or logs, and is wiped
/// from memory when it is dropped or replaced.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Secret(Zeroizing<String>);

impl Secret {
    pub fn new(s: impl Into<String>) -> Self {
        Self(Zeroizing::new(s.into()))
    }
    pub fn expose(&self) -> &str {
        &self.0
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    /// The text of a password field after a change; the old one is wiped.
    pub fn set(&mut self, s: String) {
        *self = Self::new(s);
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(if self.is_empty() { "\"\"" } else { "\"***\"" })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_never_shows_it() {
        let mut s = Secret::new("hunter2");
        assert_eq!(format!("{s:?}"), "\"***\"");
        s.set("other".into());
        assert_eq!(s.expose(), "other");
        s.set(String::new());
        assert!(s.is_empty());
        assert_eq!(format!("{s:?}"), "\"\"");
    }

    /// It wipes itself on drop (a compile-time check: reading freed memory
    /// to see it would not be sound).
    #[test]
    fn it_is_wiped_on_drop() {
        fn wiped<T: zeroize::ZeroizeOnDrop>(_: &T) {}
        wiped(&Secret::new("x").0);
    }
}
