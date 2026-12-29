//! Markdown that arrives a little at a time (a chat reply being written).
//!
//! [`MarkdownStream`] receives text fragments and exposes [`Block`]s ready to
//! lay out. A block followed by a blank line is final: it is never parsed
//! again, so a long reply costs only its last block per fragment and nothing
//! already on screen moves. The last block is provisional: an emphasis marker
//! that has no closing pair yet is applied instead of shown, so `**` does not
//! flash before the bold text completes.
//!
//! It covers what a reply uses (headings, paragraphs, lists, quotes, fenced
//! code, tables, rules, emphasis, inline code, links). It does not render
//! HTML or images: their source shows as plain text.

/// A run of inline text with one emphasis.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Inline {
    /// The visible text.
    pub text: String,
    /// Bold.
    pub strong: bool,
    /// Italic.
    pub emphasis: bool,
    /// Inline code.
    pub code: bool,
    /// The link target, only for `http`, `https` and `mailto`.
    pub link: Option<String>,
}

/// One laid-out unit of a document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    /// A paragraph.
    Paragraph(Vec<Inline>),
    /// A heading and its level, 1 to 6.
    Heading(u8, Vec<Inline>),
    /// One list item.
    Item {
        /// Nesting depth, from 0.
        depth: u8,
        /// The number of an ordered item; `None` for a bullet.
        number: Option<u32>,
        /// The item's text.
        text: Vec<Inline>,
    },
    /// A quote.
    Quote(Vec<Inline>),
    /// Fenced code.
    Code {
        /// The language tag, possibly empty.
        language: String,
        /// The code, without the fences.
        text: String,
    },
    /// A table; the first row is the header.
    Table(Vec<Vec<Vec<Inline>>>),
    /// A horizontal rule.
    Rule,
}

impl Block {
    /// The visible text, as copied to the clipboard.
    #[must_use]
    pub fn plain_text(&self) -> String {
        match self {
            Self::Paragraph(text)
            | Self::Heading(_, text)
            | Self::Quote(text)
            | Self::Item { text, .. } => plain(text),
            Self::Code { text, .. } => text.clone(),
            Self::Table(rows) => rows
                .iter()
                .map(|row| {
                    row.iter()
                        .map(|cell| plain(cell))
                        .collect::<Vec<_>>()
                        .join("\t")
                })
                .collect::<Vec<_>>()
                .join("\n"),
            Self::Rule => String::new(),
        }
    }
}

fn plain(runs: &[Inline]) -> String {
    runs.iter().map(|run| run.text.as_str()).collect()
}

/// An incrementally parsed document.
#[derive(Clone, Debug, Default)]
pub struct MarkdownStream {
    blocks: Vec<Block>,
    settled: usize,
    tail: String,
}

impl MarkdownStream {
    /// An empty document.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Parses a complete text.
    #[must_use]
    pub fn complete(text: &str) -> Self {
        let mut stream = Self::new();
        stream.push(text);
        stream.finish();
        stream
    }

    /// Appends a fragment, which may end anywhere.
    pub fn push(&mut self, fragment: &str) {
        self.tail.push_str(fragment);
        self.blocks.truncate(self.settled);
        let cut = settled_len(&self.tail);
        if cut > 0 {
            let ready: String = self.tail.drain(..cut).collect();
            parse(&ready, false, &mut self.blocks);
            self.settled = self.blocks.len();
        }
        parse(&self.tail, true, &mut self.blocks);
    }

    /// Marks the text as complete: provisional emphasis becomes literal.
    pub fn finish(&mut self) {
        self.blocks.truncate(self.settled);
        let tail = std::mem::take(&mut self.tail);
        parse(&tail, false, &mut self.blocks);
        self.settled = self.blocks.len();
    }

    /// Every block, the provisional one last.
    #[must_use]
    pub fn blocks(&self) -> &[Block] {
        &self.blocks
    }

    /// How many leading blocks are final (their layout can be cached).
    #[must_use]
    pub const fn settled(&self) -> usize {
        self.settled
    }
}

/// Bytes up to the last blank line that is outside a code fence.
fn settled_len(text: &str) -> usize {
    let (mut cut, mut at, mut fence) = (0, 0, None);
    for line in text.split_inclusive('\n') {
        at += line.len();
        let complete = line.ends_with('\n');
        match fence {
            Some(open) if closes_fence(line, open) => fence = None,
            Some(_) => {}
            None => fence = open_fence(line).map(|(mark, _)| mark),
        }
        if complete && fence.is_none() && line.trim().is_empty() {
            cut = at;
        }
    }
    cut
}

/// The fence character and length, and the language tag.
fn open_fence(line: &str) -> Option<((char, usize), &str)> {
    let line = line.trim();
    let mark = line.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let count = line.chars().take_while(|c| *c == mark).count();
    let rest = &line[count..];
    (count >= 3 && !rest.contains(mark)).then(|| ((mark, count), rest.trim()))
}

fn closes_fence(line: &str, (mark, count): (char, usize)) -> bool {
    let line = line.trim();
    line.chars().count() >= count && line.chars().all(|c| c == mark)
}

fn parse(text: &str, open: bool, out: &mut Vec<Block>) {
    let lines: Vec<&str> = text.lines().collect();
    let mut at = 0;
    while at < lines.len() {
        let line = lines[at];
        if line.trim().is_empty() {
            at += 1;
        } else if let Some((mark, language)) = open_fence(line) {
            let body = lines[at + 1..]
                .iter()
                .take_while(|l| !closes_fence(l, mark))
                .count();
            out.push(Block::Code {
                language: language.to_owned(),
                text: lines[at + 1..at + 1 + body].join("\n"),
            });
            at += body + 2;
        } else if is_table(&lines[at..]) {
            let rows = lines[at..]
                .iter()
                .take_while(|l| l.trim().starts_with('|'))
                .count();
            let last = at + rows == lines.len();
            out.push(table(&lines[at..at + rows], open && last));
            at += rows;
        } else {
            at += parse_text(&lines[at..], open, out);
        }
    }
}

/// Parses one non-fenced, non-table block and returns the lines it used.
fn parse_text(lines: &[&str], open: bool, out: &mut Vec<Block>) -> usize {
    let line = lines[0].trim();
    let single = open && lines.len() == 1;
    if is_rule(line) {
        out.push(Block::Rule);
        return 1;
    }
    if let Some((level, text)) = heading(line) {
        out.push(Block::Heading(level, inline(text, single)));
        return 1;
    }
    let quote = line.starts_with('>');
    let used = 1 + lines[1..]
        .iter()
        .take_while(|next| {
            let next = next.trim();
            !next.is_empty() && (quote || !next.starts_with('>')) && !starts_block(next)
        })
        .count();
    let open = open && used == lines.len();
    let joined = |first: &str| {
        let mut text = first.trim().to_owned();
        for next in &lines[1..used] {
            text.push(if next.starts_with("  ") { '\n' } else { ' ' });
            text.push_str(next.trim().trim_start_matches('>').trim_start());
        }
        text
    };
    if quote {
        out.push(Block::Quote(inline(
            &joined(line.trim_start_matches('>')),
            open,
        )));
    } else if let Some((number, text)) = item(line) {
        let indent = lines[0].chars().take_while(|c| c.is_whitespace()).count();
        let depth = u8::try_from(indent / 2).unwrap_or(u8::MAX).min(5);
        let text = inline(&joined(text).replace('\n', " "), open);
        out.push(Block::Item {
            depth,
            number,
            text,
        });
    } else {
        out.push(Block::Paragraph(inline(&joined(line), open)));
    }
    used
}

fn starts_block(line: &str) -> bool {
    is_rule(line)
        || heading(line).is_some()
        || item(line).is_some()
        || open_fence(line).is_some()
        || line.starts_with('|')
}

fn is_rule(line: &str) -> bool {
    line.len() >= 3
        && ['-', '*', '_']
            .iter()
            .any(|mark| line.chars().all(|c| c == *mark))
}

fn heading(line: &str) -> Option<(u8, &str)> {
    let level = line.chars().take_while(|c| *c == '#').count();
    let text = line.get(level..)?.strip_prefix(' ')?;
    (1..=6)
        .contains(&level)
        .then_some((u8::try_from(level).ok()?, text.trim()))
}

fn item(line: &str) -> Option<(Option<u32>, &str)> {
    for mark in ["- ", "* ", "+ "] {
        if let Some(text) = line.strip_prefix(mark) {
            return Some((None, text));
        }
    }
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    let number = line[..digits].parse().ok()?;
    let text = line[digits..]
        .strip_prefix(". ")
        .or_else(|| line[digits..].strip_prefix(") "))?;
    Some((Some(number), text))
}

fn is_table(lines: &[&str]) -> bool {
    let separator = |line: &&str| {
        let line = line.trim();
        line.starts_with('|') && line.contains('-') && line.chars().all(|c| "|-: ".contains(c))
    };
    lines[0].trim().starts_with('|') && lines.get(1).is_some_and(separator)
}

fn table(lines: &[&str], open: bool) -> Block {
    let row = |line: &str, open: bool| {
        let line = line.trim();
        let line = line.strip_prefix('|').unwrap_or(line);
        let line = line.strip_suffix('|').unwrap_or(line);
        line.split('|')
            .map(|cell| inline(cell.trim(), open))
            .collect::<Vec<_>>()
    };
    let last = lines.len() - 1;
    let mut rows: Vec<_> = lines
        .iter()
        .enumerate()
        .filter(|(index, _)| *index != 1)
        .map(|(index, line)| row(line, open && index == last))
        .collect();
    let columns = rows[0].len();
    for row in &mut rows {
        row.resize(columns, Vec::new());
    }
    Block::Table(rows)
}

/// Splits `text` into emphasised runs. With `open`, a marker without its pair
/// yet is applied to the rest of the text instead of shown.
fn inline(text: &str, open: bool) -> Vec<Inline> {
    let text = if open {
        text.trim_end_matches(['*', '`'])
    } else {
        text
    };
    let mut out = Vec::new();
    inline_into(text, open, &Inline::default(), &mut out);
    out
}

fn inline_into(text: &str, open: bool, style: &Inline, out: &mut Vec<Inline>) {
    let (mut at, mut from) = (0, 0);
    while at < text.len() {
        let rest = &text[at..];
        if let Some(escaped) = rest.strip_prefix('\\').and_then(|r| r.chars().next()) {
            if escaped.is_ascii_punctuation() {
                emit(&text[from..at], style, out);
                from = at + 1;
                at += 2;
                continue;
            }
        }
        let before = text[..at].chars().next_back();
        if let Some((inner, used, next)) = styled(rest, before, open, style) {
            emit(&text[from..at], style, out);
            if next.code {
                emit(inner, &next, out);
            } else {
                inline_into(inner, open && used == rest.len(), &next, out);
            }
            at += used;
            from = at;
            continue;
        }
        at += rest.chars().next().map_or(1, char::len_utf8);
    }
    emit(&text[from..], style, out);
}

/// The styled run at the start of `rest`: its inside, its length and style.
fn styled<'a>(
    rest: &'a str,
    before: Option<char>,
    open: bool,
    style: &Inline,
) -> Option<(&'a str, usize, Inline)> {
    if rest.starts_with('[') {
        return link(rest, open, style);
    }
    let (mark, word) = [
        ("`", false),
        ("**", false),
        ("__", true),
        ("*", false),
        ("_", true),
    ]
    .into_iter()
    .find(|(mark, _)| rest.starts_with(mark))?;
    // `snake_case` is not emphasis.
    if word && before.is_some_and(char::is_alphanumeric) {
        return None;
    }
    let inside = &rest[mark.len()..];
    let code = mark == "`";
    if inside.is_empty() || (!code && inside.starts_with(char::is_whitespace)) {
        return None;
    }
    let next = Inline {
        strong: style.strong || mark.len() == 2,
        emphasis: style.emphasis || (!code && mark.len() == 1),
        code,
        ..style.clone()
    };
    let close = inside
        .match_indices(mark)
        .map(|(index, _)| index)
        .find(|index| {
            let after = inside[index + mark.len()..].chars().next();
            *index > 0
                && (code || !inside[..*index].ends_with(char::is_whitespace))
                && !(word && after.is_some_and(char::is_alphanumeric))
                && !(mark == "*" && (after == Some('*') || inside[..*index].ends_with('*')))
        });
    match close {
        Some(end) => Some((&inside[..end], end + 2 * mark.len(), next)),
        None if open => Some((inside, rest.len(), next)),
        None => None,
    }
}

fn link<'a>(rest: &'a str, open: bool, style: &Inline) -> Option<(&'a str, usize, Inline)> {
    let label = rest.find("](")?;
    let target = &rest[label + 2..];
    let (url, used) = match target.find(')') {
        Some(end) => (safe_url(&target[..end]), label + 3 + end),
        None if open => (None, rest.len()),
        None => return None,
    };
    let next = Inline {
        link: url,
        ..style.clone()
    };
    Some((&rest[1..label], used, next))
}

/// Text written by a model is not trusted: only plain web and mail targets.
fn safe_url(url: &str) -> Option<String> {
    let lower = url.trim().to_ascii_lowercase();
    ["https://", "http://", "mailto:"]
        .iter()
        .any(|scheme| lower.starts_with(scheme))
        .then(|| url.trim().to_owned())
}

fn emit(text: &str, style: &Inline, out: &mut Vec<Inline>) {
    if text.is_empty() {
        return;
    }
    let run = Inline {
        text: String::new(),
        ..style.clone()
    };
    match out.last_mut() {
        Some(last)
            if (Inline {
                text: String::new(),
                ..last.clone()
            }) == run =>
        {
            last.text.push_str(text);
        }
        _ => out.push(Inline {
            text: text.to_owned(),
            ..run
        }),
    }
}
