//! A simplified view of a LaTeX text (#328): title, sections, paragraphs,
//! emphasis, lists, simple tables, verbatim and formulas as [`Block`]s.
//! It is not TeX: no macros, packages or pages. What it does not know stays
//! as its source; a file named in the text is never opened.

use std::ops::Range;

use super::markup::{Block, Build, FORMULA_MAX, Look, unix_lines};

/// The argument of a command is looked for this far.
const ARG_MAX: usize = 2_000;
/// Groups and lists nested deeper are read as one.
const DEEP: usize = 100;

/// Only about the page: left out with this many arguments.
const LAYOUT: &[(&str, usize)] = &[
    ("documentclass", 1),
    ("usepackage", 1),
    ("pagestyle", 1),
    ("thispagestyle", 1),
    ("bibliographystyle", 1),
    ("label", 1),
    ("vspace", 1),
    ("hspace", 1),
    ("cline", 1),
    ("cmidrule", 1),
    ("setlength", 2),
    ("addtolength", 2),
    ("setcounter", 2),
    ("centering", 0),
    ("raggedright", 0),
    ("noindent", 0),
    ("indent", 0),
    ("hfill", 0),
    ("vfill", 0),
    ("newpage", 0),
    ("clearpage", 0),
    ("pagebreak", 0),
    ("tableofcontents", 0),
    ("hline", 0),
    ("toprule", 0),
    ("midrule", 0),
    ("bottomrule", 0),
    ("tiny", 0),
    ("scriptsize", 0),
    ("footnotesize", 0),
    ("small", 0),
    ("normalsize", 0),
    ("large", 0),
    ("Large", 0),
    ("LARGE", 0),
    ("huge", 0),
    ("Huge", 0),
    ("protect", 0),
    ("appendix", 0),
    ("frontmatter", 0),
    ("mainmatter", 0),
    ("backmatter", 0),
    ("relax", 0),
];

const SIGNS: &[(&str, &str)] = &[
    ("ldots", "…"),
    ("dots", "…"),
    ("LaTeX", "LaTeX"),
    ("TeX", "TeX"),
    ("textbackslash", "\\"),
    ("textasciitilde", "~"),
    ("textasciicircum", "^"),
    ("textbar", "|"),
    ("textless", "<"),
    ("textgreater", ">"),
    ("textdegree", "°"),
    ("textendash", "–"),
    ("textemdash", "—"),
    ("euro", "€"),
    ("pounds", "£"),
    ("copyright", "©"),
    ("S", "§"),
    ("ss", "ß"),
    ("o", "ø"),
    ("O", "Ø"),
    ("aa", "å"),
    ("AA", "Å"),
    ("ae", "æ"),
    ("AE", "Æ"),
    ("oe", "œ"),
    ("OE", "Œ"),
    ("i", "ı"),
    ("quad", "  "),
    ("qquad", "    "),
    ("and", "and "),
];

/// Environments that change nothing here (any `*` is dropped first), and how
/// many arguments they have.
const PLAIN_ENVS: &[(&str, usize)] = &[
    ("document", 0),
    ("center", 0),
    ("flushleft", 0),
    ("flushright", 0),
    ("figure", 0),
    ("table", 0),
    ("minipage", 1),
    ("titlepage", 0),
    ("small", 0),
];

const FORMULA_ENVS: &[&str] = &[
    "equation",
    "displaymath",
    "math",
    "align",
    "alignat",
    "gather",
    "multline",
    "eqnarray",
    "flalign",
];

const STATEMENTS: &[&str] = &[
    "theorem",
    "lemma",
    "proposition",
    "corollary",
    "definition",
    "example",
    "remark",
    "proof",
];

/// What the end of a `{…}` does besides taking the look back.
#[derive(Clone, Copy, PartialEq)]
enum Close {
    Nothing,
    /// A heading or caption ends its block.
    Block,
    /// A footnote.
    Bracket,
}

struct Reader<'a> {
    src: &'a str,
    o: Build,
    look: Look,
    groups: Vec<(Look, Close)>,
    lists: Vec<Option<u64>>,
    quote: usize,
    /// Rows so far, in a table.
    table: Option<usize>,
    /// Parts of the source: `\title`, `\author`, `\date`.
    title: [Option<Range<usize>>; 3],
}

/// The text of a `.tex` file as blocks to draw.
pub fn latex(text: &str) -> Vec<Block> {
    let text = &*unix_lines(text);
    let mut r = Reader {
        src: text,
        o: Build::new(text),
        look: Look::default(),
        groups: Vec::new(),
        lists: Vec::new(),
        quote: 0,
        table: None,
        title: [const { None }; 3],
    };
    let mut from = 0;
    if let Some(at) = text.find("\\begin{document}") {
        for (n, name) in ["\\title", "\\author", "\\date"].iter().enumerate() {
            if let Some(i) = text[..at].find(name) {
                r.title[n] = r.arg(i + name.len()).map(|(a, _)| a);
            }
        }
        from = at + "\\begin{document}".len();
    }
    let to = text[from..]
        .find("\\end{document}")
        .map_or(text.len(), |n| from + n);
    r.read(from, to);
    r.end_table();
    r.flush();
    r.o.out
}

/// The end of a name of letters starting at `i`.
fn name_end(s: &str, i: usize) -> usize {
    let rest = &s[i..];
    let long = rest.trim_start_matches(|c: char| c.is_ascii_alphabetic());
    s.len() - long.len()
}

/// `s` cut to at most `n` bytes, between two characters.
fn start_of(s: &str, n: usize) -> &str {
    let mut n = n.min(s.len());
    while !s.is_char_boundary(n) {
        n -= 1;
    }
    &s[..n]
}

impl Reader<'_> {
    fn depth(&self) -> usize {
        self.lists.len().saturating_sub(1) + self.quote
    }

    fn flush(&mut self) {
        if self.table.is_some() {
            self.word(" ", 0);
        } else {
            let depth = self.depth();
            self.o.flush(false, depth);
        }
    }

    fn now(&self) -> Look {
        Look {
            weak: self.look.weak || self.quote > 0,
            ..self.look
        }
    }

    /// Text; spaces are drawn once.
    fn word(&mut self, s: &str, at: usize) {
        let look = self.now();
        let bare = self.o.b.text.is_empty() || self.o.b.text.ends_with([' ', '\t', '\n']);
        let s = if bare { s.trim_start_matches(' ') } else { s };
        if !s.is_empty() {
            self.o.push(s, look, at);
        }
    }

    /// A piece of the source as it is.
    fn source(&mut self, r: Range<usize>) {
        let look = Look {
            code: true,
            weak: true,
            ..Default::default()
        };
        let src = self.src;
        self.o.push(&src[r.clone()], look, r.start);
    }

    fn weak(&mut self, s: &str, at: usize) {
        let look = Look {
            weak: true,
            ..Default::default()
        };
        self.o.push(s, look, at);
    }

    fn formula(&mut self, tex: Range<usize>) {
        let src = self.src;
        let t = src[tex.clone()].trim();
        if t.len() > FORMULA_MAX {
            self.source(tex);
        } else if !t.is_empty() {
            let look = Look {
                math: true,
                ..self.now()
            };
            self.o.push(t, look, tex.start);
        }
    }

    fn display(&mut self, tex: Range<usize>) {
        if self.table.is_some() || tex.len() > FORMULA_MAX {
            self.formula(tex);
        } else {
            self.flush();
            let depth = self.depth();
            let src = self.src;
            self.o.formula(&src[tex.clone()], tex.start, depth);
        }
    }

    /// `{…}` at `i` (after spaces): what is inside and where it ends.
    fn arg(&self, i: usize) -> Option<(Range<usize>, usize)> {
        self.between(i, b'{', b'}')
    }

    fn option(&self, i: usize) -> usize {
        self.between(i, b'[', b']').map_or(i, |(_, end)| end)
    }

    fn between(&self, i: usize, open: u8, close: u8) -> Option<(Range<usize>, usize)> {
        let rest = &self.src[i..];
        let from = i + rest.len() - rest.trim_start_matches([' ', '\t']).len();
        let b = self.src.as_bytes();
        if b.get(from) != Some(&open) {
            return None;
        }
        let (mut n, mut depth) = (from + 1, 1);
        while n < b.len().min(from + ARG_MAX) {
            match b[n] {
                b'\\' => n += 1,
                c if c == close => depth -= 1,
                c if c == open => depth += 1,
                _ => {}
            }
            if depth == 0 {
                return Some((from + 1..n, n + 1));
            }
            n += 1;
        }
        None
    }

    fn open(&mut self, close: Close) {
        if self.groups.len() < DEEP {
            self.groups.push((self.look, close));
        }
    }

    /// A command whose argument has another look: `\textbf{…}`.
    fn styled(&mut self, i: usize, change: impl Fn(&mut Look), close: Close) -> usize {
        let rest = &self.src[i..];
        let from = i + rest.len() - rest.trim_start_matches([' ', '\t']).len();
        if !self.src[from..].starts_with('{') {
            return i;
        }
        self.open(close);
        change(&mut self.look);
        from + 1
    }

    fn close(&mut self) {
        let Some((look, close)) = self.groups.pop() else {
            return;
        };
        match close {
            Close::Nothing => {}
            Close::Block => self.flush(),
            Close::Bracket => self.weak(")", 0),
        }
        self.look = look;
    }

    fn read(&mut self, from: usize, to: usize) {
        let src = self.src;
        let mut i = from;
        while i < to {
            let rest = &src[i..to];
            let Some(c) = rest.chars().next() else { break };
            i = match c {
                '%' => i + rest.find('\n').map_or(rest.len(), |n| n + 1),
                '\\' => self.command(i, to).max(i + 1),
                '{' => {
                    self.open(Close::Nothing);
                    i + 1
                }
                '}' => {
                    self.close();
                    i + 1
                }
                '$' => self.dollar(i, to),
                '~' => {
                    self.word("\u{a0}", i);
                    i + 1
                }
                '&' if self.table.is_some() => {
                    self.o.cell();
                    i + 1
                }
                c if c.is_whitespace() => {
                    let end = i + rest.len() - rest.trim_start().len();
                    if src[i..end].matches('\n').count() > 1 {
                        self.flush();
                    } else {
                        self.word(" ", i);
                    }
                    end
                }
                _ => {
                    const MARKS: &[(&str, &str)] =
                        &[("---", "—"), ("--", "–"), ("``", "“"), ("''", "”")];
                    if let Some((m, s)) = MARKS.iter().find(|(m, _)| rest.starts_with(m)) {
                        self.word(s, i);
                        i + m.len()
                    } else {
                        let stop = |c: char| c.is_whitespace() || "%\\{}$~&-`'".contains(c);
                        let first = c.len_utf8();
                        let n = rest[first..].find(stop).map_or(rest.len(), |n| n + first);
                        self.word(&rest[..n], i);
                        i + n
                    }
                }
            };
        }
    }

    /// `$…$`, `$$…$$`; without its end it is a dollar sign.
    fn dollar(&mut self, i: usize, to: usize) -> usize {
        let twice = self.src[i..to].starts_with("$$");
        let mark = if twice { "$$" } else { "$" };
        let from = i + mark.len();
        match self.formula_end(from, to, mark) {
            Some(end) if twice => {
                self.display(from..end);
                end + 2
            }
            Some(end) => {
                self.formula(from..end);
                end + 1
            }
            None => {
                self.word(mark, i);
                from
            }
        }
    }

    /// Where `mark` ends the formula: in the same paragraph, not escaped.
    fn formula_end(&self, from: usize, to: usize, mark: &str) -> Option<usize> {
        let part = start_of(&self.src[from..to], FORMULA_MAX);
        let mut at = 0;
        loop {
            let n = at + part[at..].find(mark)?;
            if part[..n].contains("\n\n") {
                return None;
            }
            let slashes = part[..n].len() - part[..n].trim_end_matches('\\').len();
            if slashes.is_multiple_of(2) {
                return Some(from + n);
            }
            at = n + 1;
        }
    }

    /// The command at `i`; answers where the text goes on.
    fn command(&mut self, i: usize, to: usize) -> usize {
        let src = self.src;
        let end = name_end(src, i + 1);
        if end == i + 1 {
            return self.sign(i, to);
        }
        let name = &src[i + 1..end];
        let end = end + usize::from(src[end..].starts_with('*'));
        if let Some((_, n)) = LAYOUT.iter().find(|(l, _)| *l == name) {
            let mut at = if *n > 0 { self.option(end) } else { end };
            for _ in 0..*n {
                at = self.arg(at).map_or(at, |(_, e)| e);
            }
            return self.gap(at, *n);
        }
        if let Some((_, s)) = SIGNS.iter().find(|(l, _)| *l == name) {
            self.word(s, i);
            return self.gap(end, 0);
        }
        let heading = match name {
            "part" | "chapter" => 1,
            "section" => 2,
            "subsection" => 3,
            "subsubsection" => 4,
            "paragraph" | "subparagraph" => 5,
            _ => 0,
        };
        if heading > 0 && self.table.is_none() {
            self.flush();
            self.o.b.heading = heading;
            let end = self.option(end);
            return self.styled(end, |_| {}, Close::Block);
        }
        match name {
            "textbf" => self.styled(end, |l| l.bold = true, Close::Nothing),
            "emph" | "textit" | "textsl" => self.styled(end, |l| l.italic = true, Close::Nothing),
            "texttt" => self.styled(end, |l| l.code = true, Close::Nothing),
            "sout" | "st" => self.styled(end, |l| l.struck = true, Close::Nothing),
            "underline" | "uline" | "textsc" | "textrm" | "textsf" | "textup" | "textmd"
            | "textnormal" | "text" | "mbox" | "fbox" => self.styled(end, |_| {}, Close::Nothing),
            "caption" => {
                self.flush();
                let end = self.option(end);
                self.styled(end, |l| l.italic = true, Close::Block)
            }
            "footnote" | "thanks" => {
                self.weak(" (", i);
                self.styled(end, |l| l.weak = true, Close::Bracket)
            }
            "bf" | "bfseries" => self.switch(end, |l| l.bold = true),
            "it" | "itshape" | "em" | "sl" | "slshape" => self.switch(end, |l| l.italic = true),
            "tt" | "ttfamily" => self.switch(end, |l| l.code = true),
            "normalfont" | "rm" | "rmfamily" => {
                self.switch(end, |l| (l.bold, l.italic, l.code) = (false, false, false))
            }
            "par" | "bigskip" | "medskip" | "smallskip" => {
                self.flush();
                end
            }
            "newline" | "linebreak" => {
                self.line_end(end);
                end
            }
            "title" | "author" | "date" => {
                let n = ["title", "author", "date"].iter().position(|t| *t == name);
                match (n, self.arg(end)) {
                    (Some(n), Some((a, e))) => {
                        self.title[n] = Some(a);
                        e
                    }
                    _ => self.unknown(i, end),
                }
            }
            "maketitle" => {
                self.maketitle();
                end
            }
            "item" => self.item(end, i),
            "ref" | "eqref" | "pageref" | "autoref" | "cref" | "cite" | "citep" | "citet" => {
                let at = self.option(end);
                self.named(i, at, "[", "]")
            }
            "url" => self.named(i, end, "", ""),
            "href" => match self.arg(end) {
                Some((url, e)) => {
                    let text = self.arg(e);
                    if let Some((t, _)) = &text {
                        let look = self.look;
                        self.look.link = true;
                        self.word(&src[t.clone()], t.start);
                        self.look = look;
                    }
                    self.weak(&format!(" ({})", &src[url.clone()]), url.start);
                    text.map_or(e, |(_, e)| e)
                }
                None => self.unknown(i, end),
            },
            "includegraphics" => {
                let at = self.option(end);
                self.named(i, at, "[picture ", "]")
            }
            "input" | "include" | "bibliography" => self.named(i, end, "[file ", ", not opened]"),
            "multicolumn" => match self.arg(end).and_then(|(_, e)| self.arg(e)) {
                Some((_, e)) => e,
                None => self.unknown(i, end),
            },
            "verb" => {
                let mark = src[end..to].chars().next().filter(|c| *c != '\n');
                let line = src[end..to].lines().next().unwrap_or("");
                let body = mark.and_then(|m| {
                    let from = end + m.len_utf8();
                    let n = line.get(m.len_utf8()..)?.find(m)?;
                    Some((from..from + n, from + n + m.len_utf8()))
                });
                match body {
                    Some((r, e)) => {
                        let look = Look {
                            code: true,
                            ..self.now()
                        };
                        self.o.push(&src[r.clone()], look, r.start);
                        e
                    }
                    None => self.unknown(i, end),
                }
            }
            "begin" => match self.arg(end) {
                Some((name, e)) => self.begin(i, name, e, to),
                None => self.unknown(i, end),
            },
            "end" => match self.arg(end) {
                Some((name, e)) => self.end(i, name, e),
                None => self.unknown(i, end),
            },
            _ => self.unknown(i, end),
        }
    }

    /// Spaces after a command without arguments belong to it.
    fn gap(&self, end: usize, args: usize) -> usize {
        let rest = &self.src[end..];
        if args == 0 {
            end + rest.len() - rest.trim_start_matches([' ', '\t']).len()
        } else {
            end
        }
    }

    fn switch(&mut self, end: usize, change: impl Fn(&mut Look)) -> usize {
        change(&mut self.look);
        self.gap(end, 0)
    }

    /// A command that is not known here: its source, arguments included.
    fn unknown(&mut self, i: usize, end: usize) -> usize {
        let mut e = end;
        for _ in 0..4 {
            let next = self.option(e);
            e = self.arg(next).map_or(next, |(_, e)| e);
        }
        self.source(i..e);
        e
    }

    /// `[key]`, `[picture …]`: the argument with words around it.
    fn named(&mut self, i: usize, end: usize, before: &str, after: &str) -> usize {
        match self.arg(end) {
            Some((a, e)) => {
                let src = self.src;
                self.weak(&format!("{before}{}{after}", &src[a]), i);
                e
            }
            None => self.unknown(i, end),
        }
    }

    /// `\%`, `\\`, `\[`, `\"a`: a command of one character.
    fn sign(&mut self, i: usize, to: usize) -> usize {
        let src = self.src;
        let Some(c) = src[i + 1..to].chars().next() else {
            self.word("\\", i);
            return i + 1;
        };
        let end = i + 1 + c.len_utf8();
        let accent = match c {
            '\'' => '\u{301}',
            '`' => '\u{300}',
            '^' => '\u{302}',
            '"' => '\u{308}',
            '~' => '\u{303}',
            '=' => '\u{304}',
            '.' => '\u{307}',
            _ => ' ',
        };
        if accent != ' ' {
            let (part, e) = match self.arg(end) {
                Some((a, e)) => (a, e),
                None => {
                    let n = src[end..to].chars().next().map_or(0, char::len_utf8);
                    (end..end + n, end + n)
                }
            };
            let part = match &src[part] {
                "\\i" => "i",
                p => p,
            };
            self.word(&format!("{part}{accent}"), i);
            return e;
        }
        match c {
            '\\' => {
                let e = end + usize::from(src[end..].starts_with('*'));
                let e = self.option(e);
                self.line_end(i);
                e
            }
            '[' | '(' => {
                let mark = if c == '[' { "\\]" } else { "\\)" };
                match self.formula_end(end, to, mark) {
                    Some(n) if c == '[' => {
                        self.display(end..n);
                        n + 2
                    }
                    Some(n) => {
                        self.formula(end..n);
                        n + 2
                    }
                    None => {
                        self.source(i..end);
                        end
                    }
                }
            }
            ',' | ';' | ':' | ' ' | '\n' => {
                self.word(" ", i);
                end
            }
            '-' | '!' | '/' | '@' => end,
            '%' | '$' | '&' | '#' | '_' | '{' | '}' => {
                self.word(&src[i + 1..end], i);
                end
            }
            _ => {
                self.source(i..end);
                end
            }
        }
    }

    /// `\\`: a new line, or the end of a table row.
    fn line_end(&mut self, at: usize) {
        match self.table {
            Some(n) => {
                self.o.cell();
                let depth = self.depth();
                self.o.row(n == 0, depth);
                self.table = Some(n + 1);
            }
            None if !self.o.b.text.is_empty() => {
                let look = self.now();
                self.o.push("\n", look, at);
            }
            None => {}
        }
    }

    fn end_table(&mut self) {
        if self.table.is_some() {
            if self.o.b.text.trim().is_empty() {
                // Only `\hline` after the last row.
                self.o.no_row();
            }
            self.line_end(0);
            self.table = None;
            self.o.table();
        }
    }

    fn maketitle(&mut self) {
        for (n, part) in std::mem::take(&mut self.title).into_iter().enumerate() {
            let Some(part) = part else { continue };
            self.flush();
            if n == 0 {
                self.o.b.heading = 1;
            }
            self.read(part.start, part.end);
            self.flush();
        }
    }

    fn item(&mut self, end: usize, at: usize) -> usize {
        self.flush();
        let own = self.between(end, b'[', b']');
        let mark = match (self.lists.last_mut(), &own) {
            (_, Some((r, _))) => {
                let look = Look {
                    bold: true,
                    ..self.now()
                };
                let name = self.src[r.clone()].to_string();
                self.o.push(&name, look, at);
                "  ".to_string()
            }
            (Some(Some(n)), _) => {
                *n += 1;
                format!("{}. ", *n - 1)
            }
            _ => "• ".to_string(),
        };
        let look = self.now();
        self.o.push(&mark, look, at);
        self.gap(own.map_or(end, |(_, e)| e), 0)
    }

    /// `\begin{name}` at `i`, its text from `end` on.
    fn begin(&mut self, i: usize, name: Range<usize>, end: usize, to: usize) -> usize {
        let src = self.src;
        let full = &src[name];
        let env = full.trim_end_matches('*');
        // Up to its `\end`, and after it; without one, to the end.
        let close = format!("\\end{{{full}}}");
        let whole = |from: usize| match src[from..to].find(&close) {
            Some(n) => (from + n, from + n + close.len()),
            None => (to, to),
        };
        if FORMULA_ENVS.contains(&env) {
            let Some(n) = start_of(&src[end..to], FORMULA_MAX).find(&close) else {
                // Not finished yet: the rest of the text stays readable.
                self.source(i..end);
                return end;
            };
            let (stop, after) = (end + n, end + n + close.len());
            match env {
                "math" => self.formula(end..stop),
                "equation" | "displaymath" => self.display(end..stop),
                _ => self.display(i..after),
            }
            return after;
        }
        if self.table.is_some() {
            let (_, after) = whole(end);
            self.source(i..after);
            return after;
        }
        if let Some((_, args)) = PLAIN_ENVS.iter().find(|(l, _)| *l == env) {
            self.flush();
            let mut e = self.option(end);
            for _ in 0..*args {
                e = self.arg(e).map_or(e, |(_, e)| e);
            }
            return e;
        }
        match env {
            "itemize" | "enumerate" | "description" => {
                self.flush();
                if self.lists.len() < DEEP {
                    self.lists.push((env == "enumerate").then_some(1));
                }
                self.option(end)
            }
            "quote" | "quotation" | "verse" | "abstract" => {
                self.flush();
                if env == "abstract" {
                    self.o.b.heading = 5;
                    self.word("Abstract", i);
                    self.flush();
                }
                self.quote += 1;
                end
            }
            "tabular" | "tabularx" | "longtable" => {
                self.flush();
                let mut e = if full == "tabular" || env == "longtable" {
                    end
                } else {
                    self.arg(end).map_or(end, |(_, e)| e)
                };
                e = self.option(e);
                e = self.arg(e).map_or(e, |(_, e)| e);
                self.table = Some(0);
                self.o.table = self.o.out.len();
                e
            }
            "comment" => whole(end).1,
            _ if STATEMENTS.contains(&env) => {
                self.flush();
                let mut name = env.to_string();
                name[..1].make_ascii_uppercase();
                let look = Look {
                    bold: true,
                    ..self.now()
                };
                self.o.push(&format!("{name}. "), look, i);
                self.option(end)
            }
            _ => {
                // Verbatim, or an environment that is not known here.
                let known = matches!(env, "verbatim" | "Verbatim" | "lstlisting" | "minted");
                let mut from = end;
                if known && env != "verbatim" {
                    from = self.option(from);
                }
                if env == "minted" {
                    from = self.arg(from).map_or(from, |(_, e)| e);
                }
                let (stop, after) = whole(from);
                let part = if known { from..stop } else { i..after };
                self.flush();
                let text = &src[part.clone()];
                let skip = if text.starts_with('\n') { 1 } else { 0 };
                self.o
                    .push(&text[skip..], Look::default(), part.start + skip);
                let depth = self.depth();
                self.o.flush(true, depth);
                after
            }
        }
    }

    fn end(&mut self, i: usize, name: Range<usize>, end: usize) -> usize {
        let env = self.src[name].trim_end_matches('*');
        match env {
            "itemize" | "enumerate" | "description" => {
                self.flush();
                self.lists.pop();
            }
            "quote" | "quotation" | "verse" | "abstract" => {
                self.flush();
                self.quote = self.quote.saturating_sub(1);
            }
            "tabular" | "tabularx" | "longtable" => self.end_table(),
            _ if STATEMENTS.contains(&env) || PLAIN_ENVS.iter().any(|(l, _)| *l == env) => {
                self.flush();
            }
            _ => self.source(i..end),
        }
        end
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAPER: &str = include_str!("../../tests/fixtures/latex/paper.tex");

    fn texts(b: &[Block]) -> Vec<&str> {
        b.iter().map(|b| b.text.as_str()).collect()
    }

    fn look_of<'a>(b: &'a Block, part: &str) -> &'a Look {
        let r = b.runs.iter().find(|(r, _)| &b.text[r.clone()] == part);
        &r.unwrap_or_else(|| panic!("no run {part:?} in {b:?}")).1
    }

    #[test]
    fn a_paper_becomes_blocks() {
        let b = latex(PAPER);
        assert_eq!(
            texts(&b),
            [
                "Stock of a warehouse",
                "A. Author and B. Author",
                "Abstract",
                "How much to keep — and why.",
                "Model",
                "The stock Q covers the demand  (see [eq:q]) at 95% service.",
                "Q = \\sqrt{\\frac{2DS}{H}} \\label{eq:q}",
                "\\begin{align}\n  a &= b \\\\\n  c &= d\n\\end{align}",
                "• first",
                "• second",
                "1. deep",
                "Part \tCost \t",
                "Bolt \t0.10 \t",
                "Two parts",
                "SELECT 1; % kept",
                "Uses \\mymacro{x} and [picture plan.pdf], [file other.tex, not opened].",
                "\\begin{tikzpicture}\n  \\draw (0,0) -- (1,1);\n\\end{tikzpicture}",
            ]
        );
        assert_eq!((b[0].heading, b[4].heading, b[10].depth), (1, 2, 1));
        assert!(b[6].formula && b[7].formula && b[14].code && b[16].code);
        let row = b[12].row.as_ref().unwrap();
        assert!(!row.head && row.last && *row.widths == [4, 4]);
        assert!(look_of(&b[5], "Q").math);
        assert!(look_of(&b[5], "demand").italic);
        assert!(look_of(&b[15], "\\mymacro{x}").code);
        let line = |s: &str| PAPER.lines().position(|l| l.contains(s)).unwrap();
        assert_eq!(b[4].line, line("\\section"));
        assert_eq!(b[8].line, line("\\item first"));
        assert!(b.is_sorted_by_key(|b| if b.heading == 1 { 0 } else { b.line }));
    }

    #[test]
    fn windows_line_endings_change_nothing() {
        // The checkout may already have them.
        let unix = PAPER.replace("\r\n", "\n");
        assert_eq!(latex(&unix), latex(&unix.replace('\n', "\r\n")));
    }

    #[test]
    fn signs_and_marks() {
        let b = latex(
            "50\\% \\& \\$5, ``so'' \\'e \\\"{u} a--b % gone\n\\textbf{b {\\it both}} n\\\\two",
        );
        assert_eq!(
            b[0].text,
            "50% & $5, “so” e\u{301} u\u{308} a–b b both n\ntwo"
        );
        let both = look_of(&b[0], "both");
        assert!(both.bold && both.italic);
        assert_eq!(*look_of(&b[0], "n"), Look::default());
    }

    /// While it is typed, a text is unfinished: the rest stays readable.
    #[test]
    fn unfinished_text_stays_readable() {
        for start in [
            "$x + 1",
            "$$ x",
            "\\[ x",
            "\\begin{equation} x",
            "\\begin{",
            "\\begin{itemize}",
            "\\textbf{",
            "\\section{",
            "\\foo{",
            "\\verb|a",
            "}}}",
            "\\",
            "\\end{table}",
        ] {
            let b = latex(&format!("{start}\n\nafter the gap\n"));
            assert!(
                texts(&b).iter().any(|t| t.contains("after the gap")),
                "{start}: {b:?}"
            );
        }
    }

    /// Deep nesting and a lot of everything ends, and soon.
    #[test]
    fn hostile_text_ends() {
        for part in [
            "{",
            "}",
            "\\x{",
            "$",
            "$$",
            "\\[",
            "\\begin{",
            "\\begin{itemize}",
            "\\begin{tabular}{l}",
            "\\begin{equation}",
            "\\begin{q}",
            "\\textbf{",
            "&",
            "\\\\",
            "\\title{\\maketitle}\\maketitle",
            "\\item[",
            "\\'",
            "\\footnote{",
            "\\section{",
        ] {
            latex(&part.repeat(20_000));
        }
        let mut seed = 7u64;
        let parts = [
            "\\",
            "{",
            "}",
            "$",
            "&",
            "é",
            "\n",
            "\\begin{tabular}{l}",
            "\\end{tabular}",
            "\\\\",
            "\\item ",
            "[",
            "]",
            "\\verb",
            "%",
            "\\begin{",
            "\\[",
            "\\]",
            "x",
            "\\\"",
            "*",
        ];
        for _ in 0..3_000 {
            let mut t = String::new();
            for _ in 0..40 {
                seed = seed
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                t.push_str(parts[(seed >> 33) as usize % parts.len()]);
            }
            for b in latex(&t) {
                assert!(
                    b.runs.iter().all(|(r, _)| b.text.get(r.clone()).is_some()),
                    "{t}"
                );
                let cells = b.row.iter().flat_map(|r| &r.cells);
                assert!(
                    cells.into_iter().all(|c| b.text.get(c.clone()).is_some()),
                    "{t}"
                );
            }
        }
    }
}
