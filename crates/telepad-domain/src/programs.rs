//! Removing an installed program of this computer (#332): the program's own
//! uninstaller, as the Windows registry names it. Telepad only starts it.

use serde::Serialize;

/// The registry keys with one subkey for each installed program.
pub const UNINSTALL_KEYS: [&str; 3] = [
    r"HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
    r"HKEY_LOCAL_MACHINE\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
    r"HKEY_CURRENT_USER\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
];

/// Whether `key` is directly below one of [`UNINSTALL_KEYS`].
pub fn is_uninstall_key(key: &str) -> bool {
    UNINSTALL_KEYS.iter().any(|root| {
        // `reg` answers with the letter case of the registry.
        let below = key
            .get(..root.len())
            .is_some_and(|k| k.eq_ignore_ascii_case(root));
        let name = below
            .then(|| key[root.len()..].strip_prefix('\\'))
            .flatten();
        name.is_some_and(|n| !n.is_empty() && !n.contains(['\\', '\r', '\n', '"']))
    })
}

/// Why a program cannot be removed from here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, thiserror::Error)]
pub enum NoUninstall {
    #[error("it is no longer installed")]
    Gone,
    #[error("it is marked as not removable")]
    NotRemovable,
    #[error("it has no uninstaller")]
    Missing,
    #[error("its uninstall command cannot be read; use Windows' own Installed apps")]
    Unreadable,
}

/// How a program started for the user ended badly.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RunError {
    /// The question for administrator rights was answered with No.
    #[error("Windows was not given administrator rights")]
    Refused,
    #[error("its file is missing")]
    NotFound,
    #[error("{0}")]
    Other(String),
}

/// What the registry says about removing one program.
#[derive(Debug, Clone, Copy, Default)]
pub struct UninstallEntry<'a> {
    pub key: &'a str,
    /// `UninstallString`.
    pub command: Option<&'a str>,
    /// `WindowsInstaller`: an MSI package, its key is the product code.
    pub msi: bool,
    /// `NoRemove`.
    pub fixed: bool,
}

/// A program and its arguments. Made only from a registry entry; started
/// directly, never through a command prompt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UninstallCommand {
    program: String,
    args: String,
}

impl UninstallCommand {
    /// A full path, or `msiexec.exe`, `rundll32.exe`, `winget.exe` of Windows
    /// itself.
    pub fn program(&self) -> &str {
        &self.program
    }

    /// As Windows hands them over: one text.
    pub fn args(&self) -> &str {
        &self.args
    }
}

impl std::fmt::Display for UninstallCommand {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.program.contains(' ') {
            write!(f, "\"{}\"", self.program)?;
        } else {
            f.write_str(&self.program)?;
        }
        if !self.args.is_empty() {
            write!(f, " {}", self.args)?;
        }
        Ok(())
    }
}

/// `{8-4-4-4-12}` hexadecimal digits at the start of `s`.
fn product_code(s: &str) -> Option<&str> {
    let code = s.get(..38)?;
    let ok = code.bytes().enumerate().all(|(i, b)| match i {
        0 => b == b'{',
        37 => b == b'}',
        9 | 14 | 19 | 24 => b == b'-',
        _ => b.is_ascii_hexdigit(),
    });
    ok.then_some(code)
}

/// The program and the rest of a command line. Without quotes the program
/// ends at the first `.exe` that a space follows: `C:\Program Files\A\un.exe /S`.
fn split(command: &str) -> Option<(&str, &str)> {
    if let Some(rest) = command.strip_prefix('"') {
        let (program, args) = rest.split_once('"')?;
        return Some((program.trim(), args.trim()));
    }
    let lower = command.to_ascii_lowercase();
    let mut from = 0;
    while let Some(n) = lower[from..].find(".exe") {
        let end = from + n + 4;
        if command[end..].is_empty() || command[end..].starts_with(char::is_whitespace) {
            return Some((&command[..end], command[end..].trim()));
        }
        from = end;
    }
    // `MsiExec /X{…}`, `rundll32 a.dll,Remove`.
    let end = command.find(char::is_whitespace).unwrap_or(command.len());
    Some((&command[..end], command[end..].trim()))
}

fn full_path(program: &str) -> bool {
    let b = program.as_bytes();
    b.len() > 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'\\' | b'/')
}

/// The command that removes a program, or why there is none.
pub fn uninstall_command(e: &UninstallEntry<'_>) -> Result<UninstallCommand, NoUninstall> {
    // `reg` could not print a character of it.
    let lost = |s: &str| s.contains(char::REPLACEMENT_CHARACTER);
    // Packages often register `/I`, which repairs or changes them.
    let msi = |code: &str| UninstallCommand {
        program: "msiexec.exe".into(),
        args: format!("/x {code}"),
    };
    if e.fixed {
        return Err(NoUninstall::NotRemovable);
    }
    if lost(e.key) || e.command.is_some_and(lost) {
        return Err(NoUninstall::Unreadable);
    }
    let name = e.key.rsplit('\\').next().unwrap_or("");
    if e.msi
        && let Some(code) = product_code(name).filter(|c| c.len() == name.len())
    {
        return Ok(msi(code));
    }
    let command = e.command.map(str::trim).filter(|c| !c.is_empty());
    let command = command.ok_or(NoUninstall::Missing)?;
    if command.contains(['\0', '\r', '\n']) {
        return Err(NoUninstall::Unreadable);
    }
    let (program, args) = split(command).ok_or(NoUninstall::Unreadable)?;
    let file = program.rsplit(['\\', '/']).next().unwrap_or("");
    let file = file.to_ascii_lowercase();
    let file = file.strip_suffix(".exe").unwrap_or(&file);
    if file == "msiexec" {
        let code = args.find('{').and_then(|n| product_code(&args[n..]));
        return code.map(msi).ok_or(NoUninstall::Unreadable);
    }
    let own = |program: &str| UninstallCommand {
        program: program.into(),
        args: args.into(),
    };
    if full_path(program) && program.to_ascii_lowercase().ends_with(".exe") {
        Ok(own(program))
    } else if !program.contains(['\\', '/']) {
        match file {
            "rundll32" if !args.is_empty() => Ok(own("rundll32.exe")),
            // Portable programs of the Windows Package Manager.
            "winget" if args.starts_with("uninstall ") => Ok(own("winget.exe")),
            _ => Err(NoUninstall::Unreadable),
        }
    } else {
        Err(NoUninstall::Unreadable)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CODE: &str = "{0A1B2C3D-0000-1111-2222-333344445555}";

    fn of(command: &str) -> Result<String, NoUninstall> {
        let e = UninstallEntry {
            command: Some(command),
            ..Default::default()
        };
        uninstall_command(&e).map(|c| format!("{}|{}", c.program(), c.args()))
    }

    #[test]
    fn the_forms_found_in_registries() {
        for (command, want) in [
            (
                r#""C:\Program Files\Tool\un.exe" /S"#,
                r"C:\Program Files\Tool\un.exe|/S",
            ),
            (
                r"C:\Program Files\Tool\un.exe",
                r"C:\Program Files\Tool\un.exe|",
            ),
            (
                r"C:\Program Files\Tool\Un.EXE /D=C:\x y",
                r"C:\Program Files\Tool\Un.EXE|/D=C:\x y",
            ),
            (r"C:\a.exe.d\un.exe --remove", r"C:\a.exe.d\un.exe|--remove"),
            (
                r"rundll32.exe a.dll,Remove x",
                "rundll32.exe|a.dll,Remove x",
            ),
            (
                "winget uninstall --product-code A.B_x",
                "winget.exe|uninstall --product-code A.B_x",
            ),
            (r"RunDll32 a.dll,Remove x", "rundll32.exe|a.dll,Remove x"),
        ] {
            assert_eq!(of(command).as_deref(), Ok(want), "{command}");
        }
        for msi in [
            format!("MsiExec.exe /I{CODE}"),
            format!("msiexec /X {CODE} /qb"),
            format!(r#""C:\Windows\System32\msiexec.exe" /i{CODE}"#),
        ] {
            assert_eq!(of(&msi), Ok(format!("msiexec.exe|/x {CODE}")), "{msi}");
        }
    }

    #[test]
    fn what_cannot_be_removed() {
        for bad in [
            "un.exe /S",
            r"..\un.exe",
            r"\\server\share\un.exe",
            r"C:\tool\remove.cmd",
            r"cmd.exe /c del C:\x",
            "powershell -c x",
            "msiexec /x {not-a-code}",
            "msiexec {0A1B2C3D-0000-1111-2222-33334444555é}",
            r#""C:\open quote.exe"#,
            "rundll32",
            "winget install x",
            "C:\\a.exe\n/S",
            "C:\\Caf\u{fffd}\\un.exe",
            "é",
        ] {
            assert_eq!(of(bad), Err(NoUninstall::Unreadable), "{bad}");
        }
        assert_eq!(of("  "), Err(NoUninstall::Missing));
        let mut e = UninstallEntry::default();
        assert_eq!(uninstall_command(&e), Err(NoUninstall::Missing));
        e.fixed = true;
        e.command = Some(r"C:\un.exe");
        assert_eq!(uninstall_command(&e), Err(NoUninstall::NotRemovable));
    }

    #[test]
    fn a_package_is_removed_by_its_key() {
        let key = format!(r"{}\{CODE}", UNINSTALL_KEYS[0]);
        let e = UninstallEntry {
            key: &key,
            command: Some("MsiExec.exe /I{else}"),
            msi: true,
            fixed: false,
        };
        let c = uninstall_command(&e).unwrap();
        assert_eq!(c.to_string(), format!("msiexec.exe /x {CODE}"));
    }

    #[test]
    fn only_uninstall_keys() {
        let tool = format!(r"{}\Tool 1", UNINSTALL_KEYS[2]);
        assert!(is_uninstall_key(&tool) && is_uninstall_key(&tool.to_lowercase()));
        for bad in ["", UNINSTALL_KEYS[0], r"HKEY_LOCAL_MACHINE\SOFTWARE\x"] {
            assert!(!is_uninstall_key(bad), "{bad}");
        }
        assert!(!is_uninstall_key(&format!(r"{}\a\b", UNINSTALL_KEYS[0])));
        assert!(!is_uninstall_key(&format!(r"{}x\a", UNINSTALL_KEYS[0])));
    }
}
