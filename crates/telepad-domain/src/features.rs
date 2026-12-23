//! Windows' optional features of this computer (#333): what is on, and the
//! one command that turns a feature on or off.

use std::fmt;

use serde::Serialize;

use crate::programs::RunError;

/// The technical name of a feature. Made only from letters, digits and
/// `-`, `_`, `.`, so it is always one argument.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FeatureName(String);

impl FeatureName {
    pub fn parse(s: &str) -> Option<Self> {
        let ok = |c: char| c.is_ascii_alphanumeric() || "-_.".contains(c);
        (!s.is_empty() && s.chars().all(ok)).then(|| Self(s.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum FeatureState {
    On,
    Off,
    /// Off, and its files are not on the disk.
    Removed,
    Unknown,
}

impl FeatureState {
    /// `InstallState` of `Win32_OptionalFeature`.
    pub fn of(code: u32) -> Self {
        match code {
            1 => Self::On,
            2 => Self::Off,
            3 => Self::Removed,
            _ => Self::Unknown,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::On => "On",
            Self::Off => "Off",
            Self::Removed => "Removed from disk",
            Self::Unknown => "Unknown",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Feature {
    pub name: FeatureName,
    pub title: String,
    pub state: FeatureState,
}

impl Feature {
    /// `None`: a name no command can take.
    pub fn new(name: &str, title: &str, code: u32) -> Option<Self> {
        let title = title.trim();
        Some(Self {
            name: FeatureName::parse(name)?,
            title: if title.is_empty() { name } else { title }.to_string(),
            state: FeatureState::of(code),
        })
    }

    /// Why it is better off, when it is on.
    pub fn risk(&self) -> Option<&'static str> {
        if self.state != FeatureState::On {
            return None;
        }
        let name = self.name.as_str().to_ascii_lowercase();
        let known = [
            (
                "smb1protocol",
                "Old file sharing without protection; used by worms such as WannaCry",
            ),
            ("telnetclient", "Telnet sends passwords as plain text"),
            ("tftp", "TFTP has no login and no encryption"),
            (
                "microsoftwindowspowershellv2",
                "PowerShell 2.0 runs scripts without today's checks and logs",
            ),
        ];
        let of = |(start, why): (&str, _)| name.starts_with(start).then_some(why);
        known.into_iter().find_map(of)
    }
}

/// Turns one feature on or off, without restarting and without deleting its
/// files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeatureChange {
    pub name: FeatureName,
    pub on: bool,
}

impl FeatureChange {
    /// In Windows' system folder; needs administrator rights.
    pub const PROGRAM: &'static str = "dism.exe";

    pub fn args(&self) -> String {
        let name = self.name.as_str();
        if self.on {
            // `/All`: also what it needs.
            format!("/Online /Enable-Feature /FeatureName:{name} /All /NoRestart")
        } else {
            format!("/Online /Disable-Feature /FeatureName:{name} /NoRestart")
        }
    }
}

impl fmt::Display for FeatureChange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", Self::PROGRAM, self.args())
    }
}

/// How a change ended well.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Changed {
    Done,
    /// Windows finishes it when it starts again.
    Restart,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ChangeError {
    #[error("{0}")]
    Run(#[from] RunError),
    #[error("dism ended with {}; its log is {LOG}", code(.0))]
    Failed(i32),
    #[error("Windows does not say how it ended")]
    NoCode,
}

const LOG: &str = r"C:\Windows\Logs\DISM\dism.log";

fn code(n: &i32) -> String {
    match *n {
        n @ 0..=0xffff => format!("error {n}"),
        n => format!("error 0x{:08X}", n as u32),
    }
}

/// What dism's exit code means.
pub fn change_result(ended: Result<Option<i32>, RunError>) -> Result<Changed, ChangeError> {
    match ended? {
        Some(0) => Ok(Changed::Done),
        // ERROR_SUCCESS_REBOOT_REQUIRED
        Some(3010) => Ok(Changed::Restart),
        Some(n) => Err(ChangeError::Failed(n)),
        None => Err(ChangeError::NoCode),
    }
}

/// Features whose state differs, as they are now.
pub fn changed<'a>(before: &[Feature], now: &'a [Feature]) -> Vec<&'a Feature> {
    let differs = |f: &&Feature| {
        let old = before.iter().find(|b| b.name == f.name);
        old.is_some_and(|b| b.state != f.state)
    };
    now.iter().filter(differs).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_one_plain_argument() {
        for ok in ["TelnetClient", "Microsoft-Hyper-V-All", "NetFx4.8_x"] {
            assert_eq!(FeatureName::parse(ok).unwrap().as_str(), ok);
        }
        for bad in ["", "a b", "a /Remove", "a\"b", "a&b", "é", "a\n", "a:b"] {
            assert_eq!(FeatureName::parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn states_and_titles() {
        let f = |code| Feature::new("TFTP", " TFTP Client ", code).unwrap();
        let labels = [0, 1, 2, 3, 4, 99].map(|n| f(n).state.label());
        assert_eq!(
            labels,
            [
                "Unknown",
                "On",
                "Off",
                "Removed from disk",
                "Unknown",
                "Unknown"
            ]
        );
        assert_eq!(f(1).title, "TFTP Client");
        assert_eq!(Feature::new("X-1", "", 2).unwrap().title, "X-1");
        assert!(f(1).risk().is_some() && f(2).risk().is_none());
        let on = |n| Feature::new(n, "", 1).unwrap().risk();
        assert!(on("SMB1Protocol-Client").is_some() && on("SmbDirect").is_none());
    }

    #[test]
    fn the_command() {
        let name = FeatureName::parse("TelnetClient").unwrap();
        let mut c = FeatureChange { name, on: true };
        assert_eq!(
            c.to_string(),
            "dism.exe /Online /Enable-Feature /FeatureName:TelnetClient /All /NoRestart"
        );
        c.on = false;
        assert_eq!(
            c.to_string(),
            "dism.exe /Online /Disable-Feature /FeatureName:TelnetClient /NoRestart"
        );
    }

    #[test]
    fn exit_codes() {
        assert_eq!(change_result(Ok(Some(0))), Ok(Changed::Done));
        assert_eq!(change_result(Ok(Some(3010))), Ok(Changed::Restart));
        let text = |r| change_result(r).unwrap_err().to_string();
        assert!(text(Ok(Some(87))).starts_with("dism ended with error 87;"));
        let missing = 0x800F_081F_u32 as i32;
        assert!(text(Ok(Some(missing))).starts_with("dism ended with error 0x800F081F;"));
        assert_eq!(
            change_result(Err(RunError::Refused)),
            Err(ChangeError::Run(RunError::Refused))
        );
        assert_eq!(change_result(Ok(None)), Err(ChangeError::NoCode));
    }
}
