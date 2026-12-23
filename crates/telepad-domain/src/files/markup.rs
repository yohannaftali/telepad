//! Formatted view of a text (#252, #327, #328): Markdown (here) and LaTeX
//! ([`super::latex`]) as blocks to draw, each
//! with the line it comes from. Links are shown with their address and never
//! opened, pictures by their text only: nothing is loaded from outside.

use std::borrow::Cow;
use std::ops::Range;
use std::sync::Arc;

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

use super::syntax::Lang;

/// Long code is cut into pieces of this many lines, so that only what is on
/// screen has to be drawn.
const CODE_LINES: usize = 40;

/// How a piece of a text looks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Look {
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub link: bool,
    pub weak: bool,
    pub struck: bool,
    /// The text is a formula in TeX, without its `$`.
    pub math: bool,
}

/// A row of a table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// The cells, as ranges of the block's text.
    pub cells: Vec<Range<usize>>,
    /// The longest text of each column in characters, the same in every row.
    pub widths: Arc<Vec<usize>>,
    pub head: bool,
    pub last: bool,
}

/// Longer formulas are shown as text.
pub const FORMULA_MAX: usize = 4_000;

/// A paragraph, heading, list item or (a piece of) a block of code.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Block {
    pub text: String,
    pub runs: Vec<(Range<usize>, Look)>,
    /// 1 = the largest heading, 0 = none.
    pub heading: u8,
    pub code: bool,
    /// Code: goes on from the block before, and in the block after.
    pub from_before: bool,
    pub goes_on: bool,
    pub rule: bool,
    pub row: Option<Row>,
    /// The whole text is a formula in TeX on a line of its own.
    pub formula: bool,
    pub depth: usize,
    /// Where it starts in the source (0 = the first line).
    pub line: usize,
}

impl Block {
    /// Drawn the same, wherever it stands in the source.
    pub fn same_look(&self, other: &Block) -> bool {
        self.text == other.text
            && self.runs == other.runs
            && self.row == other.row
            && (self.heading, self.code, self.rule, self.depth, self.formula)
                == (
                    other.heading,
                    other.code,
                    other.rule,
                    other.depth,
                    other.formula,
                )
            && (self.from_before, self.goes_on) == (other.from_before, other.goes_on)
    }
}

/// Texts of this language have a formatted view.
pub fn has_preview(lang: Lang) -> bool {
    matches!(lang, Lang::Markdown | Lang::Latex)
}

/// The formatted view of a text; none for a language without one.
pub fn blocks(lang: Lang, text: &str) -> Vec<Block> {
    match lang {
        Lang::Markdown => markdown(text),
        Lang::Latex => super::latex::latex(text),
        _ => Vec::new(),
    }
}

/// Without the `\r` of Windows line endings; every line keeps its number.
pub(super) fn unix_lines(text: &str) -> Cow<'_, str> {
    if text.contains("\r\n") {
        Cow::Owned(text.replace("\r\n", "\n"))
    } else {
        Cow::Borrowed(text)
    }
}

/// How many blocks at the start and at the end two texts have in common.
pub fn unchanged(old: &[Block], new: &[Block]) -> (usize, usize) {
    let same = |(a, b): &(&Block, &Block)| a.same_look(b);
    let head = old.iter().zip(new).take_while(same).count();
    let tail = old[head..]
        .iter()
        .rev()
        .zip(new[head..].iter().rev())
        .take_while(same)
        .count();
    (head, tail)
}

/// Lines block `i` covers: up to the next block, at least one.
fn span(blocks: &[Block], i: usize, lines: usize) -> (f64, f64) {
    let from = blocks[i].line;
    let to = blocks.get(i + 1).map_or(lines, |b| b.line);
    (from as f64, to.max(from + 1) as f64)
}

/// The block at a source line (with its fraction) and how far into it.
pub fn block_at(blocks: &[Block], line: f64, lines: usize) -> (usize, f32) {
    let after = blocks.partition_point(|b| b.line as f64 <= line);
    let Some(i) = after.checked_sub(1) else {
        return (0, 0.0);
    };
    let (from, to) = span(blocks, i, lines);
    (i, ((line - from) / (to - from)).clamp(0.0, 1.0) as f32)
}

/// The source line `part` (0 to 1) of the way through block `i`.
pub fn line_at(blocks: &[Block], i: usize, part: f32, lines: usize) -> f64 {
    if i >= blocks.len() {
        return lines as f64;
    }
    let (from, to) = span(blocks, i, lines);
    from + f64::from(part.clamp(0.0, 1.0)) * (to - from)
}

/// Collects blocks; knows on which line a place in the source is.
pub(super) struct Build {
    pub out: Vec<Block>,
    pub b: Block,
    /// Where each line starts.
    starts: Vec<usize>,
    /// Cells of the row being read, and where the table starts in `out`.
    cells: Vec<Range<usize>>,
    cell_from: usize,
    pub table: usize,
}

impl Build {
    pub fn new(text: &str) -> Build {
        let ends = text.match_indices('\n').map(|(i, _)| i + 1);
        Build {
            out: Vec::new(),
            b: Block::default(),
            starts: std::iter::once(0).chain(ends).collect(),
            cells: Vec::new(),
            cell_from: 0,
            table: 0,
        }
    }

    pub fn line(&self, at: usize) -> usize {
        self.starts.partition_point(|s| *s <= at).saturating_sub(1)
    }

    pub fn push(&mut self, text: &str, look: Look, at: usize) {
        if self.b.text.is_empty() {
            self.b.line = self.line(at);
        }
        let from = self.b.text.len();
        self.b.text.push_str(text);
        self.b.runs.push((from..self.b.text.len(), look));
    }

    /// The end of a table cell. A tab keeps the texts apart when copied.
    pub fn cell(&mut self) {
        let from = self.cell_from;
        let end = from + self.b.text[from..].trim_end().len();
        self.cells.push(from..end);
        self.b.text.push('\t');
        self.cell_from = self.b.text.len();
        for (r, _) in &mut self.b.runs {
            if r.start >= from {
                *r = r.start.min(end)..r.end.min(end);
            }
        }
    }

    /// Forgets the row being read.
    pub fn no_row(&mut self) {
        (self.b, self.cell_from) = (Block::default(), 0);
        self.cells.clear();
    }

    pub fn row(&mut self, head: bool, depth: usize) {
        self.cell_from = 0;
        let row = Row {
            cells: std::mem::take(&mut self.cells),
            widths: Arc::default(),
            head,
            last: false,
        };
        // Kept as it is: the ranges of empty cells at its end stay right.
        if !self.b.runs.is_empty() {
            let mut b = std::mem::take(&mut self.b);
            (b.row, b.depth) = (Some(row), depth);
            self.out.push(b);
        }
        self.b = Block::default();
    }

    /// The end of a table: its rows learn the widths of its columns.
    pub fn table(&mut self) {
        let from = self.table.min(self.out.len());
        let rows = &mut self.out[from..];
        let mut widths: Vec<usize> = Vec::new();
        for b in rows.iter() {
            for (n, c) in b.row.iter().flat_map(|r| r.cells.iter().enumerate()) {
                let long = b.text[c.clone()].chars().count();
                match widths.get_mut(n) {
                    Some(w) => *w = long.max(*w),
                    None => widths.push(long),
                }
            }
        }
        let widths = Arc::new(widths);
        for r in rows.iter_mut().filter_map(|b| b.row.as_mut()) {
            r.widths = widths.clone();
        }
        if let Some(r) = rows.last_mut().and_then(|b| b.row.as_mut()) {
            r.last = true;
        }
    }

    /// The end of a block: what was collected becomes one.
    pub fn flush(&mut self, code: bool, depth: usize) {
        let mut done = std::mem::take(&mut self.b);
        if done.text.trim().is_empty() {
            return;
        }
        done.text.truncate(done.text.trim_end().len());
        let n = done.text.len();
        for (r, _) in &mut done.runs {
            *r = r.start.min(n)..r.end.min(n);
        }
        (done.code, done.depth) = (code, depth);
        if code {
            self.code(done);
        } else {
            self.out.push(done);
        }
    }

    /// A formula on a line of its own.
    pub fn formula(&mut self, tex: &str, at: usize, depth: usize) {
        let tex = tex.trim();
        if tex.is_empty() {
            return;
        }
        let line = self.line(at);
        self.out.push(Block {
            text: tex.into(),
            formula: true,
            line,
            depth,
            ..Default::default()
        });
    }

    fn code(&mut self, done: Block) {
        let lines: Vec<&str> = done.text.split('\n').collect();
        let pieces = lines.len().div_ceil(CODE_LINES);
        for (n, part) in lines.chunks(CODE_LINES).enumerate() {
            self.out.push(Block {
                text: part.join("\n"),
                runs: Vec::new(),
                from_before: n > 0,
                goes_on: n + 1 < pieces,
                line: done.line + n * CODE_LINES,
                ..done.clone()
            });
        }
    }
}

/// Markdown as blocks: headings, emphasis, code, lists, tables and quotes.
pub fn markdown(text: &str) -> Vec<Block> {
    let text = &*unix_lines(text);
    let opts = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_MATH;
    let mut o = Build::new(text);
    let mut look = Look::default();
    let mut links: Vec<String> = Vec::new();
    let mut lists: Vec<Option<u64>> = Vec::new();
    let mut quote = 0usize;
    let mut code = false;
    let mut table = false;
    let weak = Look {
        weak: true,
        ..Default::default()
    };
    for (ev, place) in Parser::new_ext(text, opts).into_offset_iter() {
        let at = place.start;
        let now = Look {
            link: !links.is_empty(),
            weak: quote > 0,
            ..look
        };
        let depth = lists.len().saturating_sub(1) + quote;
        match ev {
            Event::Start(Tag::Heading { level, .. }) => {
                o.flush(false, depth);
                o.b.heading = level as u8;
            }
            Event::Start(Tag::Strong) => look.bold = true,
            Event::End(TagEnd::Strong) => look.bold = false,
            Event::Start(Tag::Strikethrough) => look.struck = true,
            Event::End(TagEnd::Strikethrough) => look.struck = false,
            Event::Start(Tag::Emphasis) => look.italic = true,
            Event::End(TagEnd::Emphasis) => look.italic = false,
            Event::Start(Tag::BlockQuote(_)) => {
                o.flush(false, depth);
                quote += 1;
            }
            Event::End(TagEnd::BlockQuote(_)) => {
                o.flush(false, depth);
                quote = quote.saturating_sub(1);
            }
            Event::Start(Tag::CodeBlock(_)) => {
                o.flush(false, depth);
                code = true;
            }
            Event::End(TagEnd::CodeBlock) => {
                o.flush(true, depth);
                code = false;
            }
            Event::Start(Tag::List(first)) => {
                o.flush(false, depth);
                lists.push(first);
            }
            Event::End(TagEnd::List(_)) => {
                o.flush(false, depth);
                lists.pop();
            }
            Event::Start(Tag::Item) => {
                o.flush(false, depth);
                let mark = match lists.last_mut() {
                    Some(Some(n)) => {
                        *n += 1;
                        format!("{}. ", *n - 1)
                    }
                    _ => "• ".to_string(),
                };
                o.push(&mark, now, at);
            }
            Event::End(
                TagEnd::Heading(_) | TagEnd::Item | TagEnd::Paragraph | TagEnd::HtmlBlock,
            ) => o.flush(false, depth),
            Event::Start(Tag::Table(_)) => {
                o.flush(false, depth);
                o.table = o.out.len();
                table = true;
            }
            Event::End(TagEnd::TableCell) => o.cell(),
            Event::End(TagEnd::TableHead) => o.row(true, depth),
            Event::End(TagEnd::TableRow) => o.row(false, depth),
            Event::End(TagEnd::Table) => {
                o.table();
                table = false;
            }
            Event::Start(Tag::Link { dest_url, .. }) => links.push(dest_url.to_string()),
            Event::End(TagEnd::Link) => {
                if let Some(url) = links.pop() {
                    o.push(&format!(" ({url})"), weak, at);
                }
            }
            Event::Start(Tag::Image { dest_url, .. }) => {
                o.push(&format!("[picture {dest_url}: "), weak, at);
            }
            Event::End(TagEnd::Image) => o.push("]", weak, at),
            Event::Text(t) => o.push(&t, if code { Look::default() } else { now }, at),
            // "$5/$10" are prices: a formula does not end before a digit.
            Event::InlineMath(t)
                if t.len() > FORMULA_MAX
                    || text[place.end..].starts_with(|c: char| c.is_ascii_digit()) =>
            {
                o.push(&format!("${t}$"), now, at)
            }
            Event::InlineMath(t) => o.push(&t, Look { math: true, ..now }, at),
            // In a table or a heading it stays where it is.
            Event::DisplayMath(t) if table || o.b.heading > 0 => {
                o.push(&t, Look { math: true, ..now }, at)
            }
            Event::DisplayMath(t) => {
                o.flush(false, depth);
                o.formula(&t, at, depth);
            }
            Event::Code(t) => o.push(&t, Look { code: true, ..now }, at),
            Event::SoftBreak => o.push(" ", now, at),
            Event::HardBreak => o.push("\n", now, at),
            Event::TaskListMarker(done) => o.push(if done { "[x] " } else { "[ ] " }, now, at),
            Event::Rule => {
                o.flush(false, depth);
                let line = o.line(at);
                o.out.push(Block {
                    rule: true,
                    line,
                    ..Default::default()
                });
            }
            Event::Html(t) | Event::InlineHtml(t) => o.push(&t, weak, at),
            _ => {}
        }
    }
    o.flush(code, 0);
    o.out
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOC: &str = "# Title\n\nSee **this** [page](https://example.org).\n\n- one\n  1. deep\n\n\
                       ```\nlet x;\n```\n\n![logo](https://example.org/a.png)\n";

    #[test]
    fn markdown_becomes_blocks_and_links_stay_text() {
        let b = markdown(DOC);
        let text: Vec<&str> = b.iter().map(|b| b.text.as_str()).collect();
        assert_eq!(
            text,
            [
                "Title",
                "See this page (https://example.org).",
                "• one",
                "1. deep",
                "let x;",
                "[picture https://example.org/a.png: logo]"
            ]
        );
        assert_eq!((b[0].heading, b[3].depth, b[4].code), (1, 1, true));
        let bold = Look {
            bold: true,
            ..Default::default()
        };
        assert!(b[1].runs.contains(&(4..8, bold)));
        assert!(
            b.iter()
                .all(|b| b.runs.iter().all(|r| r.0.end <= b.text.len()))
        );
    }

    #[test]
    fn windows_line_endings_change_nothing() {
        let t = "# A\n\none\ntwo\n\n```sh\na\n\nb\n```\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n$$\nx\n+ y\n$$\n\n<b>\nraw\n</b>\n";
        assert_eq!(markdown(t), markdown(&t.replace('\n', "\r\n")));
    }

    #[test]
    fn blocks_know_their_lines() {
        let lines: Vec<usize> = markdown(DOC).iter().map(|b| b.line).collect();
        assert_eq!(lines, [0, 2, 4, 5, 8, 11]);
        let b = markdown("a\n\n---\n\n> q\n\n| x | y |\n|---|---|\n| 1 | 2 |\n\n- [x] done\n");
        let got: Vec<(usize, &str)> = b.iter().map(|b| (b.line, b.text.as_str())).collect();
        assert_eq!(
            got,
            [
                (0, "a"),
                (2, ""),
                (4, "q"),
                (6, "x\ty\t"),
                (8, "1\t2\t"),
                (10, "• [x] done")
            ]
        );
    }

    #[test]
    fn tables_have_cells_and_columns() {
        let b =
            markdown("| a | long one |\n|---|---|\n| **bold** | |\n| | é |\n\nafter ~~gone~~\n");
        let cells = |b: &Block| -> Vec<String> {
            let r = b.row.as_ref().expect("a row");
            r.cells.iter().map(|c| b.text[c.clone()].into()).collect()
        };
        assert_eq!(cells(&b[0]), ["a", "long one"]);
        assert_eq!(cells(&b[1]), ["bold", ""]);
        assert_eq!(cells(&b[2]), ["", "é"]);
        let heads: Vec<bool> = b.iter().flat_map(|b| &b.row).map(|r| r.head).collect();
        assert_eq!(heads, [true, false, false]);
        for r in b.iter().flat_map(|b| &b.row) {
            assert_eq!(*r.widths, [4, 8]);
        }
        assert!(b[3].row.is_none());
        assert!(
            b[3].runs
                .iter()
                .any(|(r, l)| l.struck && &b[3].text[r.clone()] == "gone")
        );
    }

    #[test]
    fn formulas_are_not_prices() {
        let b =
            markdown("Is $a^2$ or $5 and $10, $5/$10?\n\n$$\n\\frac{1}{2}\n$$\n\n| $x$ |\n|---|\n");
        let math = |b: &Block| -> Vec<String> {
            let r = b.runs.iter().filter(|r| r.1.math);
            r.map(|r| b.text[r.0.clone()].to_string()).collect()
        };
        assert_eq!(math(&b[0]), ["a^2"]);
        assert!(
            b[0].text.ends_with("or $5 and $10, $5/$10?"),
            "{}",
            b[0].text
        );
        assert_eq!(
            (b[1].text.as_str(), b[1].formula, b[1].line),
            ("\\frac{1}{2}", true, 2)
        );
        assert_eq!(math(&b[2]), ["x"]);
        let long = format!("${}$", "x".repeat(FORMULA_MAX + 1));
        assert!(math(&markdown(&long)[0]).is_empty());
    }

    /// Raw HTML does not swallow the paragraph after it.
    #[test]
    fn html_ends_its_block() {
        let b = markdown("<br>\n\nText\n");
        let text: Vec<&str> = b.iter().map(|b| b.text.as_str()).collect();
        assert_eq!(text, ["<br>", "Text"]);
    }

    #[test]
    fn long_code_is_cut_into_pieces() {
        let code: Vec<String> = (0..95).map(|n| format!("line {n}")).collect();
        let b = markdown(&format!("```\n{}\n```\n", code.join("\n")));
        let got: Vec<_> = b
            .iter()
            .map(|b| (b.line, b.from_before, b.goes_on))
            .collect();
        assert_eq!(got, [(1, false, true), (41, true, true), (81, true, false)]);
        let all: Vec<&str> = b.iter().map(|b| b.text.as_str()).collect();
        assert_eq!(all.join("\n"), code.join("\n"));
    }

    #[test]
    fn a_line_finds_its_block_and_back() {
        let b = markdown(DOC);
        assert_eq!(block_at(&b, 0.0, 12), (0, 0.0));
        assert_eq!(block_at(&b, 1.0, 12), (0, 0.5));
        assert_eq!(block_at(&b, 9.5, 12), (4, 0.5));
        assert_eq!(block_at(&b, 99.0, 12), (5, 1.0));
        assert_eq!(block_at(&[], 3.0, 12), (0, 0.0));
        for line in [0.0, 1.5, 4.0, 5.25, 9.0, 11.5] {
            let (i, part) = block_at(&b, line, 12);
            assert!((line_at(&b, i, part, 12) - line).abs() < 0.01, "{line}");
        }
        assert_eq!(line_at(&b, 99, 0.0, 12), 12.0);
    }

    #[test]
    fn only_what_changed_is_drawn_again() {
        let old = markdown("a\n\nb\n\nc\n");
        assert_eq!(unchanged(&old, &markdown("a\n\nb2\n\nnew\n\nc\n")), (1, 1));
        assert_eq!(unchanged(&old, &markdown("\n\na\n\nb\n\nc\n")), (3, 0));
        assert_eq!(unchanged(&old, &markdown("a\n\na\n\nb\n\nc\n")), (1, 2));
        assert_eq!(unchanged(&[], &old), (0, 0));
    }
}
