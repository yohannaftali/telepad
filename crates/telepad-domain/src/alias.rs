//! The name of a host (#302). It becomes a `Host` line of the ssh config and
//! an argument of `ssh`, so text that is not a safe name never becomes one.

use serde::{Deserialize, Serialize};

/// A host's name in Telepad: letters, digits, `.`, `_`, `-`. Made from text
/// with `parse()` / `try_from`, which refuse anything else.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Alias(String);

/// Text that cannot name a host.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("Alias must be letters, digits, '.', '_' or '-' (no spaces)")]
pub struct BadAlias;

/// Name of this computer in file windows, database windows and history
/// (#129, My Computer). It has a space, so no inventory alias can be it.
pub const LOCAL_ALIAS: &str = "This computer";

impl Alias {
    /// This computer: the one name that text cannot give.
    pub fn this_computer() -> Self {
        Self(LOCAL_ALIAS.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

fn check(s: &str) -> Result<(), BadAlias> {
    let ok = !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c));
    if ok { Ok(()) } else { Err(BadAlias) }
}

impl TryFrom<String> for Alias {
    type Error = BadAlias;
    fn try_from(s: String) -> Result<Self, BadAlias> {
        check(&s).map(|()| Self(s))
    }
}

impl TryFrom<&str> for Alias {
    type Error = BadAlias;
    fn try_from(s: &str) -> Result<Self, BadAlias> {
        s.to_string().try_into()
    }
}

impl std::str::FromStr for Alias {
    type Err = BadAlias;
    fn from_str(s: &str) -> Result<Self, BadAlias> {
        s.try_into()
    }
}

impl From<BadAlias> for String {
    fn from(e: BadAlias) -> Self {
        e.to_string()
    }
}

impl From<Alias> for String {
    fn from(a: Alias) -> Self {
        a.0
    }
}

impl std::ops::Deref for Alias {
    type Target = str;
    fn deref(&self) -> &str {
        &self.0
    }
}

impl AsRef<str> for Alias {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for Alias {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.pad(&self.0)
    }
}

macro_rules! compares_as_text {
    ($($t:ty),*) => {$(
        impl PartialEq<$t> for Alias {
            fn eq(&self, other: &$t) -> bool {
                self.as_str() == AsRef::<str>::as_ref(other)
            }
        }
        impl PartialEq<Alias> for $t {
            fn eq(&self, other: &Alias) -> bool {
                other == self
            }
        }
    )*};
}
compares_as_text!(str, &str, String);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_safe_names_become_an_alias() {
        for ok in ["web-01", "db.lab", "a_b", "7"] {
            assert_eq!(ok.parse::<Alias>().unwrap(), ok);
        }
        for bad in [
            "",
            "has space",
            "-o ProxyCommand=x",
            "a;b",
            "a\nHost b",
            "*",
            "a/b",
            "h\u{f6}st",
            LOCAL_ALIAS,
        ] {
            assert_eq!(bad.parse::<Alias>(), Err(BadAlias), "{bad:?}");
        }
        assert_eq!(Alias::this_computer(), LOCAL_ALIAS);
    }

    #[test]
    fn json_is_plain_text_and_is_checked() {
        let a: Alias = serde_json::from_str("\"web-01\"").unwrap();
        assert_eq!(serde_json::to_string(&a).unwrap(), "\"web-01\"");
        let e = serde_json::from_str::<Alias>("\"a b\"").unwrap_err();
        assert!(e.to_string().contains("no spaces"), "{e}");
    }
}
