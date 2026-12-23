//! Editor keyboard shortcut profiles (#205): VS Code (default), Sublime Text,
//! JetBrains, Notepad++, Emacs and nano. A profile maps each [`Cmd`] to one
//! or more key sequences written as text ("Ctrl+S", "Ctrl+X Ctrl+S");
//! [`press`] looks a key up before the text area sees it.
//! Modal styles (Vim, Helix) are out of scope (owner decision on #205).

use gpui_kit::Keystroke;

/// What a shortcut does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Cmd {
    Save,
    SaveAs,
    Open,
    CloseTab,
    Find,
    Replace,
    FindNext,
    /// Previous match / search backward.
    FindPrev,
    GotoLine,
    MatchingBracket,
    CopyAll,
    /// Cut the selection, or the current line when nothing is selected.
    CutLine,
    /// Copy the selection, or the current line.
    CopyLine,
    Paste,
    DeleteLine,
    Undo,
    Redo,
    LineStart,
    LineEnd,
    SelectAll,
    /// Set / unset the mark: moving the cursor selects (Emacs, nano).
    Mark,
    InsertFile,
    /// Formatted view of the text, and back (#327).
    Preview,
    Help,
}

impl Cmd {
    pub const ALL: [Cmd; 24] = [
        Cmd::Save,
        Cmd::SaveAs,
        Cmd::Open,
        Cmd::InsertFile,
        Cmd::CloseTab,
        Cmd::Find,
        Cmd::Replace,
        Cmd::FindNext,
        Cmd::FindPrev,
        Cmd::GotoLine,
        Cmd::MatchingBracket,
        Cmd::CutLine,
        Cmd::CopyLine,
        Cmd::Paste,
        Cmd::CopyAll,
        Cmd::DeleteLine,
        Cmd::Undo,
        Cmd::Redo,
        Cmd::SelectAll,
        Cmd::Mark,
        Cmd::LineStart,
        Cmd::LineEnd,
        Cmd::Preview,
        Cmd::Help,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Cmd::Save => "Save",
            Cmd::SaveAs => "Save as / write out",
            Cmd::Open => "Open another file",
            Cmd::CloseTab => "Close tab",
            Cmd::Find => "Find",
            Cmd::Replace => "Replace",
            Cmd::FindNext => "Find next",
            Cmd::FindPrev => "Find previous / search backward",
            Cmd::GotoLine => "Go to line",
            Cmd::MatchingBracket => "Go to matching bracket",
            Cmd::CopyAll => "Copy all",
            Cmd::CutLine => "Cut line / selection",
            Cmd::CopyLine => "Copy line / selection",
            Cmd::Paste => "Paste",
            Cmd::DeleteLine => "Delete line",
            Cmd::Undo => "Undo",
            Cmd::Redo => "Redo",
            Cmd::LineStart => "Start of line",
            Cmd::LineEnd => "End of line",
            Cmd::SelectAll => "Select all",
            Cmd::Mark => "Set / unset mark (select by moving)",
            Cmd::InsertFile => "Insert a file",
            Cmd::Preview => "Preview / back to the code (Markdown)",
            Cmd::Help => "Keyboard shortcuts (this list)",
        }
    }

    /// Works on the text, so only while the text has the keyboard focus.
    pub fn on_text(self) -> bool {
        matches!(
            self,
            Cmd::CutLine
                | Cmd::CopyLine
                | Cmd::Paste
                | Cmd::CopyAll
                | Cmd::DeleteLine
                | Cmd::Undo
                | Cmd::Redo
                | Cmd::LineStart
                | Cmd::LineEnd
                | Cmd::SelectAll
                | Cmd::Mark
                | Cmd::MatchingBracket
        )
    }
}

/// A profile: its key (saved in `settings` as `ui_editor_keymap`), name and
/// bindings. A command may have several sequences; `"*"` after a sequence
/// marks a key Telepad chose because that editor has none by default.
pub struct Profile {
    pub key: &'static str,
    pub name: &'static str,
    pub binds: &'static [(Cmd, &'static [&'static str])],
}

pub const PROFILES: [Profile; 6] = [
    Profile {
        key: "vscode",
        name: "VS Code",
        binds: &[
            (Cmd::Save, &["Ctrl+S"]),
            (Cmd::SaveAs, &["Ctrl+Shift+S"]),
            (Cmd::Open, &["Ctrl+O"]),
            (Cmd::InsertFile, &["Ctrl+Shift+I*"]),
            (Cmd::CloseTab, &["Ctrl+W", "Ctrl+F4"]),
            (Cmd::Find, &["Ctrl+F"]),
            (Cmd::Replace, &["Ctrl+H"]),
            (Cmd::FindNext, &["F3"]),
            (Cmd::FindPrev, &["Shift+F3"]),
            (Cmd::GotoLine, &["Ctrl+G"]),
            (Cmd::MatchingBracket, &["Ctrl+Shift+Backslash"]),
            (Cmd::CutLine, &["Ctrl+X"]),
            (Cmd::CopyLine, &["Ctrl+C"]),
            (Cmd::Paste, &["Ctrl+V"]),
            (Cmd::CopyAll, &["Ctrl+Shift+C*"]),
            (Cmd::DeleteLine, &["Ctrl+Shift+K"]),
            (Cmd::Undo, &["Ctrl+Z"]),
            (Cmd::Redo, &["Ctrl+Y", "Ctrl+Shift+Z"]),
            (Cmd::SelectAll, &["Ctrl+A"]),
            (Cmd::LineStart, &["Home"]),
            (Cmd::LineEnd, &["End"]),
            (Cmd::Preview, &["Ctrl+Shift+V"]),
            (Cmd::Help, &["Ctrl+K Ctrl+S"]),
        ],
    },
    Profile {
        key: "sublime",
        name: "Sublime Text",
        binds: &[
            (Cmd::Save, &["Ctrl+S"]),
            (Cmd::SaveAs, &["Ctrl+Shift+S"]),
            (Cmd::Open, &["Ctrl+O"]),
            (Cmd::InsertFile, &["Ctrl+Shift+I*"]),
            (Cmd::CloseTab, &["Ctrl+W", "Ctrl+F4"]),
            (Cmd::Find, &["Ctrl+F"]),
            (Cmd::Replace, &["Ctrl+H"]),
            (Cmd::FindNext, &["F3"]),
            (Cmd::FindPrev, &["Shift+F3"]),
            (Cmd::GotoLine, &["Ctrl+G"]),
            (Cmd::MatchingBracket, &["Ctrl+M"]),
            (Cmd::CutLine, &["Ctrl+X"]),
            (Cmd::CopyLine, &["Ctrl+C"]),
            (Cmd::Paste, &["Ctrl+V"]),
            (Cmd::CopyAll, &["Ctrl+Shift+C*"]),
            (Cmd::DeleteLine, &["Ctrl+Shift+K"]),
            (Cmd::Undo, &["Ctrl+Z"]),
            (Cmd::Redo, &["Ctrl+Y", "Ctrl+Shift+Z"]),
            (Cmd::SelectAll, &["Ctrl+A"]),
            (Cmd::LineStart, &["Home"]),
            (Cmd::LineEnd, &["End"]),
            (Cmd::Preview, &["Ctrl+Shift+V*"]),
            (Cmd::Help, &["F1*"]),
        ],
    },
    Profile {
        key: "jetbrains",
        name: "JetBrains",
        binds: &[
            (Cmd::Save, &["Ctrl+S"]),
            (Cmd::SaveAs, &["Ctrl+Shift+S*"]),
            (Cmd::Open, &["Ctrl+Shift+N"]),
            (Cmd::InsertFile, &["Ctrl+Shift+I*"]),
            (Cmd::CloseTab, &["Ctrl+F4"]),
            (Cmd::Find, &["Ctrl+F"]),
            (Cmd::Replace, &["Ctrl+R"]),
            (Cmd::FindNext, &["F3"]),
            (Cmd::FindPrev, &["Shift+F3"]),
            (Cmd::GotoLine, &["Ctrl+G"]),
            (Cmd::MatchingBracket, &["Ctrl+Shift+M"]),
            (Cmd::CutLine, &["Ctrl+X"]),
            (Cmd::CopyLine, &["Ctrl+C"]),
            (Cmd::Paste, &["Ctrl+V"]),
            (Cmd::CopyAll, &["Ctrl+Shift+C*"]),
            (Cmd::DeleteLine, &["Ctrl+Y"]),
            (Cmd::Undo, &["Ctrl+Z"]),
            (Cmd::Redo, &["Ctrl+Shift+Z"]),
            (Cmd::SelectAll, &["Ctrl+A"]),
            (Cmd::LineStart, &["Home"]),
            (Cmd::LineEnd, &["End"]),
            (Cmd::Preview, &["Ctrl+Shift+V*"]),
            (Cmd::Help, &["F1*"]),
        ],
    },
    Profile {
        key: "notepadpp",
        name: "Notepad++",
        binds: &[
            (Cmd::Save, &["Ctrl+S"]),
            (Cmd::SaveAs, &["Ctrl+Alt+S"]),
            (Cmd::Open, &["Ctrl+O"]),
            (Cmd::InsertFile, &["Ctrl+Shift+I*"]),
            (Cmd::CloseTab, &["Ctrl+W"]),
            (Cmd::Find, &["Ctrl+F"]),
            (Cmd::Replace, &["Ctrl+H"]),
            (Cmd::FindNext, &["F3"]),
            (Cmd::FindPrev, &["Shift+F3"]),
            (Cmd::GotoLine, &["Ctrl+G"]),
            (Cmd::MatchingBracket, &["Ctrl+B"]),
            (Cmd::CutLine, &["Ctrl+X", "Ctrl+L"]),
            (Cmd::CopyLine, &["Ctrl+C"]),
            (Cmd::Paste, &["Ctrl+V"]),
            (Cmd::CopyAll, &["Ctrl+Shift+C*"]),
            (Cmd::DeleteLine, &["Ctrl+Shift+L"]),
            (Cmd::Undo, &["Ctrl+Z"]),
            (Cmd::Redo, &["Ctrl+Y"]),
            (Cmd::SelectAll, &["Ctrl+A"]),
            (Cmd::LineStart, &["Home"]),
            (Cmd::LineEnd, &["End"]),
            (Cmd::Preview, &["Ctrl+Shift+V*"]),
            (Cmd::Help, &["F1*"]),
        ],
    },
    Profile {
        key: "emacs",
        name: "Emacs",
        binds: &[
            (Cmd::Save, &["Ctrl+X Ctrl+S"]),
            (Cmd::SaveAs, &["Ctrl+X Ctrl+W"]),
            (Cmd::Open, &["Ctrl+X Ctrl+F"]),
            (Cmd::InsertFile, &["Ctrl+X I"]),
            (Cmd::CloseTab, &["Ctrl+X K"]),
            (Cmd::Find, &["Ctrl+S"]),
            (Cmd::Replace, &["Alt+Shift+Digit5"]),
            (Cmd::FindNext, &["F3*"]),
            (Cmd::FindPrev, &["Ctrl+R"]),
            (Cmd::GotoLine, &["Alt+G G", "Alt+G Alt+G"]),
            (Cmd::MatchingBracket, &["Ctrl+Alt+F"]),
            (Cmd::CutLine, &["Ctrl+K", "Ctrl+W"]),
            (Cmd::CopyLine, &["Alt+W"]),
            (Cmd::Paste, &["Ctrl+Y"]),
            (Cmd::CopyAll, &["Ctrl+Shift+C*"]),
            (Cmd::DeleteLine, &["Ctrl+Shift+Backspace"]),
            (Cmd::Undo, &["Ctrl+Slash", "Ctrl+X U"]),
            (Cmd::Redo, &["Ctrl+Shift+Slash"]),
            (Cmd::SelectAll, &["Ctrl+X H"]),
            (Cmd::Mark, &["Ctrl+Space"]),
            (Cmd::LineStart, &["Ctrl+A"]),
            (Cmd::LineEnd, &["Ctrl+E"]),
            (Cmd::Preview, &["Ctrl+Shift+V*"]),
            (Cmd::Help, &["Ctrl+H B"]),
        ],
    },
    Profile {
        key: "nano",
        name: "nano",
        binds: &[
            (Cmd::Save, &["Ctrl+S"]),
            (Cmd::SaveAs, &["Ctrl+O"]),
            (Cmd::Open, &["Ctrl+Shift+O*"]),
            (Cmd::InsertFile, &["Ctrl+R"]),
            (Cmd::CloseTab, &["Ctrl+X"]),
            (Cmd::Find, &["Ctrl+W", "Ctrl+F"]),
            (Cmd::Replace, &["Alt+R", "Ctrl+Backslash"]),
            (Cmd::FindNext, &["Alt+W", "F3*"]),
            (Cmd::FindPrev, &["Ctrl+Q", "Ctrl+B"]),
            (Cmd::GotoLine, &["Alt+G", "Ctrl+Shift+Minus"]),
            (Cmd::MatchingBracket, &["Alt+CloseBracket"]),
            (Cmd::CutLine, &["Ctrl+K"]),
            (Cmd::CopyLine, &["Alt+Digit6"]),
            (Cmd::Paste, &["Ctrl+U"]),
            (Cmd::CopyAll, &["Ctrl+Shift+C*"]),
            (Cmd::DeleteLine, &["Alt+Delete"]),
            (Cmd::Undo, &["Alt+U"]),
            (Cmd::Redo, &["Alt+E"]),
            (Cmd::SelectAll, &["Ctrl+Shift+A*"]),
            (Cmd::Mark, &["Alt+A", "Ctrl+Digit6"]),
            (Cmd::LineStart, &["Ctrl+A"]),
            (Cmd::LineEnd, &["Ctrl+E"]),
            (Cmd::Preview, &["Ctrl+Shift+V*"]),
            (Cmd::Help, &["Ctrl+G"]),
        ],
    },
];

/// The profile saved under `key`; VS Code for anything else.
pub fn profile(key: &str) -> &'static Profile {
    PROFILES
        .iter()
        .find(|p| p.key == key)
        .unwrap_or(&PROFILES[0])
}

/// The keys of `cmd` in a profile, for hover texts ("Ctrl+S").
pub fn keys_of(p: &Profile, cmd: Cmd) -> String {
    let seqs: Vec<String> = bindings(p)
        .into_iter()
        .filter(|(c, _)| *c == cmd)
        .map(|(_, s)| s.label())
        .collect();
    seqs.join(" / ")
}

/// Names of keys in the profiles, and what the window calls them.
const NAMES: [(&str, &str); 5] = [
    ("Backslash", "\\"),
    ("Slash", "/"),
    ("Minus", "-"),
    ("CloseBracket", "]"),
    ("Space", "space"),
];

/// What Shift makes of a key on a US keyboard: the window reports the
/// character typed, shortcuts are written with the key pressed.
const SHIFTED: [(&str, &str); 6] = [
    ("|", "\\"),
    ("?", "/"),
    ("_", "-"),
    ("}", "]"),
    ("%", "5"),
    ("^", "6"),
];

/// One key press: modifiers and key.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Stroke {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub key: String,
}

impl Stroke {
    pub fn of(k: &Keystroke) -> Stroke {
        let m = k.modifiers;
        let typed = SHIFTED.iter().find(|(c, _)| *c == k.key);
        Stroke {
            ctrl: m.control || m.platform,
            alt: m.alt,
            shift: m.shift || typed.is_some(),
            key: typed.map_or_else(|| k.key.clone(), |(_, k)| k.to_string()),
        }
    }

    /// "Ctrl+Shift+K".
    pub fn parse(s: &str) -> Option<Stroke> {
        let parts: Vec<&str> = s.split('+').collect();
        let (last, mods) = parts.split_last()?;
        let mut st = Stroke {
            ctrl: false,
            alt: false,
            shift: false,
            key: String::new(),
        };
        for m in mods {
            match *m {
                "Ctrl" => st.ctrl = true,
                "Alt" => st.alt = true,
                "Shift" => st.shift = true,
                _ => return None,
            }
        }
        st.key = match NAMES.iter().find(|(n, _)| n == last) {
            Some((_, k)) => k.to_string(),
            None => last.strip_prefix("Digit").unwrap_or(last).to_lowercase(),
        };
        (!st.key.is_empty()).then_some(st)
    }

    /// How the help list shows it ("Ctrl+\\", "Alt+6", "Ctrl+_").
    pub fn label(&self) -> String {
        let mut s = String::new();
        if self.ctrl {
            s.push_str("Ctrl+");
        }
        if self.alt {
            s.push_str("Alt+");
        }
        match (self.key.as_str(), self.shift) {
            ("-", true) => return format!("{s}_"),
            ("5", true) if self.alt => return format!("{s}%"),
            ("/", true) => return format!("{s}?"),
            _ => {}
        }
        if self.shift {
            s.push_str("Shift+");
        }
        let mut c = self.key.chars();
        s.extend(c.next().into_iter().flat_map(char::to_uppercase));
        s.push_str(c.as_str());
        s
    }
}

/// A key sequence ("Ctrl+X Ctrl+S" = two strokes) and whether Telepad chose it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seq {
    pub strokes: Vec<Stroke>,
    pub own: bool,
}

pub fn parse_seq(s: &str) -> Option<Seq> {
    let (body, own) = match s.strip_suffix('*') {
        Some(b) => (b, true),
        None => (s, false),
    };
    let strokes: Option<Vec<Stroke>> = body.split(' ').map(Stroke::parse).collect();
    let strokes = strokes?;
    (!strokes.is_empty()).then_some(Seq { strokes, own })
}

impl Seq {
    pub fn label(&self) -> String {
        let keys: Vec<String> = self.strokes.iter().map(|k| k.label()).collect();
        keys.join(" ")
    }
}

/// Every (command, sequence) of a profile, parsed.
pub fn bindings(p: &Profile) -> Vec<(Cmd, Seq)> {
    p.binds
        .iter()
        .flat_map(|(c, seqs)| seqs.iter().filter_map(move |s| Some((*c, parse_seq(s)?))))
        .collect()
}

/// What one more key does.
#[derive(Debug, PartialEq, Eq)]
pub enum Press {
    Run(Cmd),
    /// The first key of a longer shortcut, or the wrong second one: not typed.
    Wait,
    /// Not a shortcut: the text gets it.
    Pass,
}

/// `pending` carries the first keys of a sequence; `text` = the text has the
/// keyboard (commands on the text only then).
pub fn press(p: &Profile, pending: &mut Vec<Stroke>, key: Stroke, text: bool) -> Press {
    // Shift, Ctrl or Alt on their own do not end a sequence.
    if matches!(
        key.key.as_str(),
        "" | "shift" | "control" | "alt" | "platform" | "function"
    ) {
        return Press::Pass;
    }
    let started = !pending.is_empty();
    pending.push(key);
    let mut longer = false;
    for (c, seq) in bindings(p) {
        if (!text && c.on_text()) || !seq.strokes.starts_with(pending) {
            continue;
        }
        if seq.strokes.len() == pending.len() {
            pending.clear();
            return Press::Run(c);
        }
        longer = true;
    }
    if longer {
        return Press::Wait;
    }
    pending.clear();
    // A sequence that does not exist is dropped, as Emacs does.
    if started { Press::Wait } else { Press::Pass }
}

/// The help list: (command, keys) for every command the profile binds.
pub fn help_rows(p: &Profile) -> Vec<(Cmd, String)> {
    Cmd::ALL
        .iter()
        .filter_map(|c| {
            let seqs: Vec<String> = bindings(p)
                .into_iter()
                .filter(|(b, _)| b == c)
                .map(|(_, s)| {
                    if s.own {
                        format!("{} (Telepad)", s.label())
                    } else {
                        s.label()
                    }
                })
                .collect();
            (!seqs.is_empty()).then(|| (*c, seqs.join(", ")))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_profile_binds_every_command_once_without_conflicts() {
        for p in &PROFILES {
            for (c, seqs) in p.binds {
                for s in *seqs {
                    assert!(parse_seq(s).is_some(), "{}: cannot read {s:?}", p.name);
                }
                let _ = c;
            }
            let b = bindings(p);
            for c in Cmd::ALL {
                if c == Cmd::Mark && !matches!(p.key, "emacs" | "nano") {
                    continue;
                }
                assert!(
                    b.iter().any(|(x, _)| *x == c),
                    "{}: {c:?} has no key",
                    p.name
                );
            }
            // No sequence twice, and none is the start of another.
            for (i, (c1, s1)) in b.iter().enumerate() {
                for (c2, s2) in b.iter().skip(i + 1) {
                    assert!(
                        !s2.strokes.starts_with(&s1.strokes)
                            && !s1.strokes.starts_with(&s2.strokes),
                        "{}: {c1:?} {} vs {c2:?} {}",
                        p.name,
                        s1.label(),
                        s2.label()
                    );
                }
            }
        }
        assert_eq!(profile("nope").key, "vscode");
    }

    fn run(p: &'static str, keys: &[&'static str], text: bool) -> Vec<Press> {
        let mut pending = Vec::new();
        let p = profile(p);
        keys.iter()
            .map(|k| {
                let k = Keystroke::parse(k).expect("a key");
                press(p, &mut pending, Stroke::of(&k), text)
            })
            .collect()
    }

    #[test]
    fn keys_and_sequences_run_commands() {
        use Press::{Pass, Run, Wait};
        let nano = run("nano", &["ctrl-k", "alt-6", "ctrl-x", "q"], true);
        assert_eq!(
            nano,
            [
                Run(Cmd::CutLine),
                Run(Cmd::CopyLine),
                Run(Cmd::CloseTab),
                Pass
            ]
        );
        assert_eq!(
            run("emacs", &["ctrl-x", "ctrl-s"], true),
            [Wait, Run(Cmd::Save)]
        );
        // An unknown second key cancels the sequence and is not typed.
        assert_eq!(
            run("emacs", &["ctrl-x", "q", "q"], true),
            [Wait, Wait, Pass]
        );
        // Shift changes the typed key (`\\` → `|`, `-` → `_`).
        assert_eq!(
            run("vscode", &["ctrl-|"], true),
            [Run(Cmd::MatchingBracket)]
        );
        assert_eq!(run("nano", &["ctrl-_"], true), [Run(Cmd::GotoLine)]);
        // Commands on the text wait for the text: Ctrl+C in the find box
        // copies there.
        assert_eq!(
            run("vscode", &["ctrl-c", "ctrl-s"], false),
            [Pass, Run(Cmd::Save)]
        );
    }

    /// The user manual's table: `cargo test manual_table -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn manual_table() {
        let mut s = String::from("| Command |");
        for p in &PROFILES {
            s.push_str(&format!(" {} |", p.name));
        }
        s.push_str("\n|---|");
        s.push_str(&"---|".repeat(PROFILES.len()));
        for c in Cmd::ALL {
            s.push_str(&format!("\n| {} |", c.name()));
            for p in &PROFILES {
                let k = help_rows(p)
                    .into_iter()
                    .find(|(x, _)| *x == c)
                    .map_or("—".to_string(), |(_, k)| k.replace(" (Telepad)", "*"));
                s.push_str(&format!(" {} |", k.replace('|', "\\|")));
            }
        }
        println!("{s}");
    }

    #[test]
    fn help_lists_keys_and_marks_telepad_choices() {
        let rows = help_rows(profile("nano"));
        let get = |c: Cmd| {
            rows.iter()
                .find(|(x, _)| *x == c)
                .map(|(_, k)| k.clone())
                .unwrap()
        };
        assert_eq!(get(Cmd::GotoLine), "Alt+G, Ctrl+_");
        assert_eq!(get(Cmd::CopyLine), "Alt+6");
        assert_eq!(get(Cmd::CopyAll), "Ctrl+Shift+C (Telepad)");
        assert_eq!(get(Cmd::Replace), "Alt+R, Ctrl+\\");
        let vs = help_rows(profile("vscode"));
        assert!(
            vs.iter()
                .any(|(c, k)| *c == Cmd::MatchingBracket && k == "Ctrl+Shift+\\")
        );
        assert_eq!(
            help_rows(profile("emacs"))
                .iter()
                .find(|(c, _)| *c == Cmd::Save)
                .unwrap()
                .1,
            "Ctrl+X Ctrl+S"
        );
    }
}
