//! Values kept as JSON text in a database column (#302). The types are the
//! domain's; that they are stored as JSON is decided here.

use serde::Serialize;
use serde::de::DeserializeOwned;

/// Text that cannot be read (edited by hand, another version) counts as the
/// default.
pub(crate) fn read<T: DeserializeOwned + Default>(text: &str) -> T {
    serde_json::from_str(text).unwrap_or_default()
}

pub(crate) fn write<T: Serialize>(value: &T) -> String {
    serde_json::to_string(value).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::certs::CertSettings;
    use crate::files::places::Places;
    use crate::security::Settings;

    #[test]
    fn values_are_read_back_and_unreadable_text_is_the_default() {
        let mut p = Places::default();
        p.visit("/srv");
        assert!(p.add("Web", "/var/www"));
        assert_eq!(read::<Places>(&write(&p)), p);
        assert_eq!(read::<Places>("{oops"), Places::default());
        assert_eq!(read::<Places>(r#"{"recent":["/a"]}"#).recent, ["/a"]);
        let s = Settings::default();
        assert_eq!(read::<Settings>(&write(&s)), s);
        assert_eq!(read::<Settings>("not json"), s);
        let c = CertSettings::default();
        assert_eq!(read::<CertSettings>(&write(&c)), c);
    }
}
