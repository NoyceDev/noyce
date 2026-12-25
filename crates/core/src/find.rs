//! Finding text inside one chat: what each message shows on screen, and how often it holds the
//! words asked for. The console marks the same places with `web/app-ui/ui/find-in-chat.ts`, so
//! both follow the same rules; `fixtures/find/shown.json` holds them together.

use crate::{ChatEvent, ChatRole, redact};
use std::collections::HashSet;

/// Stands between two pieces of text drawn apart (paragraphs, table cells): no words match across.
const APART: char = '\0';

/// The words looked for, folded the way [`Needle::count_in`] folds the text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Needle(String);

impl Needle {
    /// `None` when there is nothing to look for.
    #[must_use]
    pub fn new(query: &str) -> Option<Self> {
        let folded = fold(query.trim());
        (!folded.is_empty()).then_some(Self(folded))
    }

    /// How many times `shown` holds the words, counted without overlaps.
    #[must_use]
    pub fn count_in(&self, shown: &str) -> usize {
        fold(shown).matches(&self.0).count()
    }
}

/// Lower case, with every run of white space as one space. A letter whose small form is several
/// characters stays as it is, so the console can fold the same way and still know each place.
fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c.is_whitespace() {
            if !out.ends_with(' ') {
                out.push(' ');
            }
            continue;
        }
        let mut small = c.to_lowercase();
        match (small.next(), small.next()) {
            (Some(one), None) => out.push(one),
            _ => out.push(c),
        }
    }
    out
}

/// The text a chat shows for `event`, `None` for one it does not show.
#[must_use]
pub fn shown_text(event: &ChatEvent) -> Option<String> {
    let text = event.content.as_str();
    let thought = event.status.as_deref() == Some("thinking");
    if event.role == ChatRole::Tool && !thought {
        let tool = event.tool_name.as_deref().filter(|name| !name.is_empty());
        return (tool != Some("image"))
            .then(|| format!("{}{APART}{}", tool.unwrap_or("Tool"), text.trim()));
    }
    if text.trim().is_empty() {
        return None;
    }
    match event.role {
        ChatRole::User if !thought => Some(typed_text(text)),
        ChatRole::System if !thought => None,
        _ => Some(markdown_text(text)),
    }
}

/// A person's message as its bubble shows it: their words as typed, then the names of the files
/// sent along. Noyce's own brief in front of a side chat and the `[Image]` stand-ins are not words.
fn typed_text(text: &str) -> String {
    let lines: Vec<&str> = redact::strip_side_chat_context(text).lines().collect();
    let file = |line: &'_ str| {
        let path = line.strip_prefix("- ")?.trim();
        (!path.is_empty()).then(|| path.to_owned())
    };
    let (mut kept, mut files) = (Vec::new(), Vec::new());
    let mut at = 0;
    while at < lines.len() {
        let listed = lines[at + 1..].iter().map_while(|line| file(line)).count();
        if lines[at] == "Attached files:" && listed > 0 {
            files.extend(
                lines[at + 1..=at + listed]
                    .iter()
                    .filter_map(|line| file(line)),
            );
            at += listed;
        } else {
            kept.push(lines[at]);
        }
        at += 1;
    }
    while kept.last().is_some_and(|line| line.is_empty()) {
        kept.pop();
    }
    while kept.last().is_some_and(|line| {
        let line = line.trim();
        line == "[Image]" || (line.starts_with("[Image:") && line.ends_with(']'))
    }) {
        kept.pop();
    }
    let mut shown = kept.join("\n").trim_end().to_owned();
    for path in files
        .iter()
        .filter(|path| !crate::file_preview::is_made(path))
    {
        shown.push(APART);
        shown.push_str(path.rsplit(['/', '\\']).next().unwrap_or(path));
    }
    shown
}

/// The words a reply shows once its Markdown is drawn, as the console draws it (markdown-it,
/// no HTML). Only what is read is kept: marks, link targets and table lines are not.
#[must_use]
pub fn markdown_text(markdown: &str) -> String {
    let lines: Vec<&str> = markdown.lines().collect();
    let mut drawn = Drawn {
        out: String::with_capacity(markdown.len()),
        labels: lines.iter().filter_map(|line| definition(line)).collect(),
    };
    drawn.blocks(&lines, 0);
    drawn.out
}

/// Deeper lists and quotes than this are read as plain lines.
const MAX_DEPTH: usize = 32;

struct Drawn {
    out: String,
    /// The labels of `[label]: address` lines, which make `[label]` a link.
    labels: HashSet<String>,
}

impl Drawn {
    fn blocks(&mut self, lines: &[&str], depth: usize) {
        let mut at = 0;
        while at < lines.len() {
            let line = lines[at];
            if line.trim().is_empty() {
                at += 1;
                continue;
            }
            if indent(line) >= 4 {
                while at < lines.len() && (lines[at].trim().is_empty() || indent(lines[at]) >= 4) {
                    self.code(strip(lines[at], 4));
                    at += 1;
                }
                self.out.push(APART);
                continue;
            }
            let text = line.trim_start();
            if let Some((mark, len)) = fence(text) {
                at += 1;
                while at < lines.len() {
                    let line = lines[at];
                    at += 1;
                    let end = line.trim();
                    if indent(line) < 4 && end.len() >= len && end.chars().all(|c| c == mark) {
                        break;
                    }
                    self.code(line);
                }
                self.out.push(APART);
            } else if let Some(title) = heading(text) {
                self.inline(title);
                self.out.push(APART);
                at += 1;
            } else if is_rule(text) {
                at += 1;
            } else if depth < MAX_DEPTH && text.starts_with('>') {
                let mut inner = Vec::new();
                while at < lines.len() {
                    let line = lines[at];
                    match line.trim_start().strip_prefix('>') {
                        Some(rest) if indent(line) < 4 => {
                            inner.push(rest.strip_prefix(' ').unwrap_or(rest));
                        }
                        _ if goes_on(&inner) && !starts_block(line) => inner.push(line),
                        _ => break,
                    }
                    at += 1;
                }
                self.blocks(&inner, depth + 1);
            } else if let Some(item) = item(line).filter(|_| depth < MAX_DEPTH) {
                let mut inner = vec![item.rest];
                at += 1;
                while at < lines.len() {
                    let line = lines[at];
                    if line.trim().is_empty() {
                        inner.push("");
                    } else if indent(line) >= item.width {
                        inner.push(strip(line, item.width));
                    } else if goes_on(&inner) && !starts_block(line) && self::item(line).is_none() {
                        inner.push(line);
                    } else {
                        break;
                    }
                    at += 1;
                }
                self.blocks(&inner, depth + 1);
            } else if let Some(columns) = table(&lines[at..]) {
                self.row(line, columns);
                at += 2;
                while at < lines.len() && !starts_block(lines[at]) && indent(lines[at]) < 4 {
                    self.row(lines[at], columns);
                    at += 1;
                }
            } else {
                at += self.paragraph(&lines[at..]);
            }
        }
    }

    /// Draws the paragraph `lines` start with and says how many of them it took.
    fn paragraph(&mut self, lines: &[&str]) -> usize {
        let mut at = lines
            .iter()
            .take_while(|line| definition(line).is_some())
            .count();
        if at > 0 {
            return at;
        }
        let mut text = String::new();
        while at < lines.len() {
            let line = lines[at];
            let mark = line.trim();
            if at > 0 {
                let title = !mark.is_empty()
                    && (mark.chars().all(|c| c == '=') || mark.chars().all(|c| c == '-'));
                if title && indent(line) < 4 {
                    at += 1;
                    break;
                }
                if starts_block(line) || table(&lines[at..]).is_some() {
                    break;
                }
                text.push('\n');
            }
            text.push_str(line.trim_start());
            at += 1;
        }
        self.inline(text.trim_end());
        self.out.push(APART);
        at
    }

    fn code(&mut self, line: &str) {
        self.out.push_str(line);
        self.out.push('\n');
    }

    fn row(&mut self, line: &str, columns: usize) {
        for cell in cells(line).iter().take(columns) {
            self.inline(cell.trim());
            self.out.push(APART);
        }
    }

    fn inline(&mut self, text: &str) {
        let chars: Vec<char> = text.chars().collect();
        let drawn = self.line(&chars, 0);
        self.out.push_str(&drawn);
    }

    /// The words of one run of text, without its emphasis, code, link and escape marks.
    fn line(&self, text: &[char], depth: usize) -> String {
        let mut pieces = vec![Piece::Text(String::new())];
        let mut at = 0;
        while at < text.len() {
            let c = text[at];
            let run = |mark| text[at..].iter().take_while(|c| **c == mark).count();
            let next = text.get(at + 1).copied();
            match c {
                '\\' if next.is_some_and(|c| c.is_ascii_punctuation()) => {
                    push(&mut pieces, next.unwrap_or(c));
                    at += 2;
                }
                '\\' if next == Some('\n') => at += 1,
                '`' => {
                    let len = run('`');
                    let code = code_end(&text[at + len..], len).map(|end| at + len..at + len + end);
                    match code {
                        Some(code) => {
                            at = code.end + len;
                            // One space inside each end lets code start or end with a backtick.
                            text[code].iter().for_each(|c| push(&mut pieces, *c));
                        }
                        None => {
                            (0..len).for_each(|_| push(&mut pieces, '`'));
                            at += len;
                        }
                    }
                }
                '*' | '_' | '~' => {
                    let mut len = run(c);
                    let before = at.checked_sub(1).map_or(' ', |at| text[at]);
                    let after = text.get(at + len).copied().unwrap_or(' ');
                    at += len;
                    if c == '~' && len % 2 == 1 {
                        push(&mut pieces, '~');
                        len -= 1;
                    }
                    if len > 0 {
                        pieces.push(Piece::Marks(Marks::new(c, len, before, after)));
                        pieces.push(Piece::Text(String::new()));
                    }
                }
                '&' => match entity(&text[at..]) {
                    Some((shown, len)) => {
                        push(&mut pieces, shown);
                        at += len;
                    }
                    None => {
                        push(&mut pieces, '&');
                        at += 1;
                    }
                },
                '<' => match address_in_angles(&text[at..]) {
                    Some(len) => {
                        text[at + 1..at + len - 1]
                            .iter()
                            .for_each(|c| push(&mut pieces, *c));
                        at += len;
                    }
                    None => {
                        push(&mut pieces, '<');
                        at += 1;
                    }
                },
                'h' if web_address(&text[at..]) > 0 => {
                    let len = web_address(&text[at..]);
                    text[at..at + len]
                        .iter()
                        .for_each(|c| push(&mut pieces, *c));
                    at += len;
                }
                '!' if next == Some('[') => match self.link(&text[at + 1..]) {
                    Some(link) => {
                        let name = &text[at + 2..at + 1 + link.close];
                        let shown: String = if name.is_empty() {
                            link.target
                                .rsplit(['/', '\\'])
                                .next()
                                .filter(|name| !name.is_empty())
                                .unwrap_or("Picture")
                                .to_owned()
                        } else {
                            name.iter().collect()
                        };
                        shown.chars().for_each(|c| push(&mut pieces, c));
                        at += 1 + link.len;
                    }
                    None => {
                        push(&mut pieces, '!');
                        at += 1;
                    }
                },
                '[' if depth < MAX_DEPTH => match self.link(&text[at..]) {
                    Some(link) => {
                        self.line(&text[at + 1..at + link.close], depth + 1)
                            .chars()
                            .for_each(|c| push(&mut pieces, c));
                        at += link.len;
                    }
                    None => {
                        push(&mut pieces, '[');
                        at += 1;
                    }
                },
                _ => {
                    push(&mut pieces, c);
                    at += 1;
                }
            }
        }
        pair_marks(&mut pieces);
        pieces.into_iter().fold(String::new(), |mut out, piece| {
            match piece {
                Piece::Text(text) => out.push_str(&text),
                Piece::Marks(it) => out.extend(std::iter::repeat_n(it.mark, it.len)),
            }
            out
        })
    }

    /// The link that starts at the `[` in front of `text`.
    fn link(&self, text: &[char]) -> Option<Link> {
        let close = bracket_end(text)?;
        if let Some((target, len)) = text.get(close + 1..).and_then(target) {
            return safe_target(&target).then_some(Link {
                close,
                len: close + 1 + len,
                target,
            });
        }
        let label = |chars: &[char]| label(&chars.iter().collect::<String>());
        let known = |end, name| {
            self.labels.contains(&name).then(|| Link {
                close,
                len: end,
                target: String::new(),
            })
        };
        let own = label(&text[1..close]);
        if text.get(close + 1) == Some(&'[')
            && let Some(end) = bracket_end(&text[close + 1..])
        {
            let name = label(&text[close + 2..close + 1 + end]);
            let name = if name.is_empty() { own } else { name };
            return known(close + 2 + end, name);
        }
        known(close + 1, own)
    }
}

/// A link or picture: where its words close, how many characters it takes, where it leads.
struct Link {
    close: usize,
    len: usize,
    target: String,
}

enum Piece {
    Text(String),
    Marks(Marks),
}

/// A run of `*`, `_` or `~` that may open or close emphasis; `len` is what stays visible.
struct Marks {
    mark: char,
    len: usize,
    whole: usize,
    opens: bool,
    closes: bool,
}

impl Marks {
    /// The CommonMark rules for which side of a word a run stands on.
    fn new(mark: char, len: usize, before: char, after: char) -> Self {
        let punctuation = |c: char| !c.is_whitespace() && !c.is_alphanumeric();
        let left = !after.is_whitespace()
            && (!punctuation(after) || before.is_whitespace() || punctuation(before));
        let right = !before.is_whitespace()
            && (!punctuation(before) || after.is_whitespace() || punctuation(after));
        let word = mark == '_';
        Self {
            mark,
            len,
            whole: len,
            opens: left && (!word || !right || punctuation(before)),
            closes: right && (!word || !left || punctuation(after)),
        }
    }

    fn pairs_with(&self, closer: &Self) -> bool {
        self.mark == closer.mark
            && (self.mark == '~'
                || !((self.closes || closer.opens)
                    && (self.whole + closer.whole).is_multiple_of(3)
                    && !(self.whole.is_multiple_of(3) && closer.whole.is_multiple_of(3))))
    }
}

/// Takes away the marks that pair up as emphasis; the others stay as text.
fn pair_marks(pieces: &mut [Piece]) {
    let mut open: Vec<usize> = Vec::new();
    for at in 0..pieces.len() {
        let (before, rest) = pieces.split_at_mut(at);
        let Some(Piece::Marks(closer)) = rest.first_mut() else {
            continue;
        };
        while closer.closes && closer.len > 0 {
            let found = open.iter().rposition(
                |it| matches!(&before[*it], Piece::Marks(opener) if opener.pairs_with(closer)),
            );
            let Some(found) = found else { break };
            let Piece::Marks(opener) = &mut before[open[found]] else {
                break;
            };
            let used = if opener.len >= 2 && closer.len >= 2 {
                2
            } else {
                1
            };
            opener.len -= used;
            closer.len -= used;
            open.truncate(if opener.len == 0 { found } else { found + 1 });
        }
        if closer.opens && closer.len > 0 {
            open.push(at);
        }
    }
}

fn push(pieces: &mut [Piece], c: char) {
    if let Some(Piece::Text(text)) = pieces.last_mut() {
        text.push(c);
    }
}

/// Columns of white space in front of `line`; a tab reaches the next multiple of four.
fn indent(line: &str) -> usize {
    let mut columns = 0;
    for c in line.chars() {
        match c {
            ' ' => columns += 1,
            '\t' => columns += 4 - columns % 4,
            _ => break,
        }
    }
    columns
}

/// `line` without its first `columns` columns of white space.
fn strip(line: &str, columns: usize) -> &str {
    let mut seen = 0;
    for (at, c) in line.char_indices() {
        if seen >= columns {
            return &line[at..];
        }
        match c {
            ' ' => seen += 1,
            '\t' => seen += 4 - seen % 4,
            _ => return &line[at..],
        }
    }
    ""
}

/// The mark and length of a code fence that opens on this line.
fn fence(text: &str) -> Option<(char, usize)> {
    let mark = text.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let len = text.chars().take_while(|c| *c == mark).count();
    (len >= 3 && !(mark == '`' && text[len..].contains('`'))).then_some((mark, len))
}

fn heading(text: &str) -> Option<&str> {
    let title = text.trim_start_matches('#');
    let level = text.len() - title.len();
    if !(1..=6).contains(&level) || !(title.is_empty() || title.starts_with([' ', '\t'])) {
        return None;
    }
    let title = title.trim();
    let open = title.trim_end_matches('#');
    Some(if open.is_empty() || open.ends_with([' ', '\t']) {
        open.trim_end()
    } else {
        title
    })
}

fn is_rule(text: &str) -> bool {
    let mut marks = text.chars().filter(|c| !c.is_whitespace());
    let Some(mark) = marks.next().filter(|c| matches!(c, '-' | '*' | '_')) else {
        return false;
    };
    let mut len = 1;
    marks.all(|c| {
        len += 1;
        c == mark
    }) && len >= 3
}

struct Item<'a> {
    /// Columns a line needs in front to belong to the item.
    width: usize,
    rest: &'a str,
    /// Whether it may follow a line of text without an empty line between.
    interrupts: bool,
}

fn item(line: &str) -> Option<Item<'_>> {
    let lead = indent(line);
    let text = line.trim_start();
    let digits = text.chars().take_while(char::is_ascii_digit).count();
    let marker = match text[digits..].chars().next()? {
        '-' | '+' | '*' if digits == 0 => 1,
        '.' | ')' if (1..=9).contains(&digits) => digits + 1,
        _ => return None,
    };
    let rest = &text[marker..];
    if lead >= 4 || !(rest.is_empty() || rest.starts_with([' ', '\t'])) {
        return None;
    }
    let gap = if rest.trim().is_empty() || indent(rest) > 4 {
        1
    } else {
        indent(rest)
    };
    Some(Item {
        width: lead + marker + gap,
        rest: strip(rest, gap),
        interrupts: !rest.trim().is_empty() && (digits == 0 || &text[..digits] == "1"),
    })
}

/// Whether `line` ends a paragraph in front of it.
fn starts_block(line: &str) -> bool {
    let text = line.trim_start();
    text.is_empty()
        || (indent(line) < 4
            && (text.starts_with('>')
                || fence(text).is_some()
                || heading(text).is_some()
                || is_rule(text)
                || item(line).is_some_and(|it| it.interrupts)))
}

/// Whether a line without its mark still belongs to the text above it in a quote or list.
fn goes_on(lines: &[&str]) -> bool {
    lines.last().is_some_and(|line| !line.trim().is_empty())
}

/// The number of columns when `lines` start with a table.
fn table(lines: &[&str]) -> Option<usize> {
    let [head, under, ..] = lines else {
        return None;
    };
    let rule = under.trim();
    if !head.contains('|') || indent(under) >= 4 || !rule.starts_with(['|', '-', ':']) {
        return None;
    }
    let columns = cells(rule);
    let is_line = |cell: &String| {
        let cell = cell.trim();
        let cell = cell.strip_prefix(':').unwrap_or(cell);
        let cell = cell.strip_suffix(':').unwrap_or(cell);
        !cell.is_empty() && cell.chars().all(|c| c == '-')
    };
    (columns.iter().all(is_line) && cells(head).len() == columns.len()).then_some(columns.len())
}

/// The cells of a table line; `\|` is a bar inside a cell.
fn cells(line: &str) -> Vec<String> {
    let mut cells = vec![String::new()];
    let mut escaped = false;
    for c in line.trim().chars() {
        if c == '|' && !escaped {
            cells.push(String::new());
        } else if let Some(cell) = cells.last_mut() {
            if c == '|' {
                cell.pop();
            }
            cell.push(c);
        }
        escaped = c == '\\';
    }
    if cells.first().is_some_and(String::is_empty) {
        cells.remove(0);
    }
    if cells.last().is_some_and(String::is_empty) {
        cells.pop();
    }
    cells
}

/// The label a `[label]: address` line defines.
fn definition(line: &str) -> Option<String> {
    let text = line.trim_start().strip_prefix('[')?;
    let (name, address) = text.split_once("]:")?;
    let address = address.trim();
    let name = (!name.contains(['[', ']'])).then(|| label(name))?;
    (indent(line) < 4
        && !name.is_empty()
        && !address.is_empty()
        && (address.starts_with('<')
            || address
                .split_once(char::is_whitespace)
                .is_none_or(|(_, title)| title.trim_start().starts_with(['"', '\'', '(']))))
    .then_some(name)
}

fn label(name: &str) -> String {
    fold(name.trim())
}

/// How far into `text` the code that a run of `len` backticks opened ends.
fn code_end(text: &[char], len: usize) -> Option<usize> {
    let mut at = 0;
    while at < text.len() {
        let run = text[at..].iter().take_while(|c| **c == '`').count();
        if run == len {
            return Some(at);
        }
        at += run.max(1);
    }
    None
}

/// Where the `[` in front of `text` closes. A label is short; the look ahead is bounded.
fn bracket_end(text: &[char]) -> Option<usize> {
    let mut depth = 0_usize;
    let mut at = 0;
    while at < text.len().min(4096) {
        match text[at] {
            '\\' => at += 1,
            '`' => {
                let len = text[at..].iter().take_while(|c| **c == '`').count();
                at += len - 1;
                at += code_end(&text[at + 1..], len).map_or(0, |end| end + len);
            }
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0 {
                    return Some(at);
                }
            }
            _ => {}
        }
        at += 1;
    }
    None
}

/// Reads `(address "title")` in front of `text`: the address and the characters it all takes.
fn target(text: &[char]) -> Option<(String, usize)> {
    let blank = |at: usize| {
        at + text[at.min(text.len())..]
            .iter()
            .take_while(|c| c.is_whitespace())
            .count()
    };
    let mut at = (text.first() == Some(&'(')).then(|| blank(1))?;
    let start = at;
    let address: String = if text.get(at) == Some(&'<') {
        at += text[at..].iter().position(|c| *c == '>')? + 1;
        text[start + 1..at - 1].iter().collect()
    } else {
        let mut depth = 0_usize;
        while let Some(c) = text.get(at).filter(|c| !c.is_whitespace()) {
            match c {
                '(' => depth += 1,
                ')' if depth == 0 => break,
                ')' => depth -= 1,
                _ => {}
            }
            at += 1;
        }
        text[start..at.min(text.len())].iter().collect()
    };
    let gap = blank(at);
    if gap > at
        && let Some(open) = text.get(gap).filter(|c| matches!(c, '"' | '\'' | '('))
    {
        let close = if *open == '(' { ')' } else { *open };
        let title = text[gap + 1..].iter().position(|c| *c == close)?;
        at = blank(gap + title + 2);
    } else {
        at = gap;
    }
    (text.get(at) == Some(&')')).then_some((address, at + 1))
}

/// Addresses the console refuses to link; it shows such a link as it was written.
fn safe_target(target: &str) -> bool {
    let target = target.trim().to_ascii_lowercase();
    !["javascript:", "vbscript:", "data:"]
        .iter()
        .any(|scheme| target.starts_with(scheme))
        || ["gif", "png", "jpeg", "webp"]
            .iter()
            .any(|kind| target.starts_with(&format!("data:image/{kind};")))
}

/// The length of `<https://address>` or `<name@host>` in front of `text`, with its brackets.
fn address_in_angles(text: &[char]) -> Option<usize> {
    let end = text
        .iter()
        .take(2048)
        .position(|c| *c == '>' || c.is_whitespace())?;
    let inner: String = text[1..end].iter().collect();
    let scheme = inner.split_once(':').is_some_and(|(scheme, _)| {
        (2..=32).contains(&scheme.len())
            && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c))
    });
    let mail = inner
        .split_once('@')
        .is_some_and(|(name, host)| !name.is_empty() && !host.is_empty() && !host.contains('@'));
    (text[end] == '>' && !inner.contains('<') && (scheme || mail)).then_some(end + 1)
}

/// The length of a web address written in the text, whose `_` and `*` are not emphasis.
fn web_address(text: &[char]) -> usize {
    let starts = |scheme: &str| text.iter().take(scheme.len()).copied().eq(scheme.chars());
    if !starts("https://") && !starts("http://") {
        return 0;
    }
    let len = text
        .iter()
        .take_while(|c| !c.is_whitespace() && !matches!(c, '<' | '>' | '"' | '`' | '|' | ')' | ']'))
        .count();
    let tail = text[..len]
        .iter()
        .rev()
        .take_while(|c| {
            matches!(
                c,
                '*' | '_' | '~' | '.' | ',' | ';' | ':' | '!' | '?' | '\''
            )
        })
        .count();
    len - tail
}

/// The character `&name;` or `&#code;` in front of `text` stands for, and its length.
fn entity(text: &[char]) -> Option<(char, usize)> {
    let end = text.iter().take(12).position(|c| *c == ';')?;
    let name: String = text[1..end].iter().collect();
    let shown = match name.as_str() {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        "copy" => '\u{a9}',
        "middot" => '\u{b7}',
        "ndash" => '\u{2013}',
        "mdash" => '\u{2014}',
        "hellip" => '\u{2026}',
        "rarr" => '\u{2192}',
        _ => {
            let code = name.strip_prefix('#')?;
            let code = match code.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16),
                None => code.parse(),
            };
            char::from_u32(code.ok()?).filter(|c| *c != '\0')?
        }
    };
    Some((shown, end + 1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    fn count(query: &str, text: &str) -> usize {
        Needle::new(query).expect("query").count_in(text)
    }

    fn event(role: ChatRole, content: &str, tool: Option<&str>) -> ChatEvent {
        ChatEvent {
            event_id: "e".into(),
            session_id: "s".into(),
            turn_index: 0,
            role,
            content: content.into(),
            created_at: Utc::now(),
            tool_name: tool.map(str::to_owned),
            status: None,
        }
    }

    #[test]
    fn matching_is_what_ctrl_f_does() {
        assert_eq!(count("retry", "Retry the RETRY; no-retrying"), 3);
        assert_eq!(count("foo_bar()", "call foo_bar() or foo_bar(1)"), 1);
        assert_eq!(count("src/app", "see web/src/app.ts"), 1);
        assert_eq!(count("C:\\Users", "in c:\\users\\me"), 1);
        assert_eq!(count("100%", "at 100% now"), 1);
        assert_eq!(count("検索", "日本語検索と検索"), 2);
        assert_eq!(count("ÉTÉ", "cet été-là"), 1);
        assert_eq!(count("aa", "aaaa"), 2);
        // A line break or a run of spaces is one space, on both sides.
        assert_eq!(count(" two   words ", "two\n  words"), 1);
        assert_eq!(count("absent", "present"), 0);
        assert_eq!(Needle::new(" \n "), None);
        // Words that stand in two paragraphs or two cells are not one phrase.
        assert_eq!(count("one two", &markdown_text("one\n\ntwo")), 0);
        assert_eq!(count("one two", &markdown_text("one\ntwo")), 1);
    }

    #[test]
    fn a_reply_is_searched_as_it_is_drawn() {
        let cases: Vec<serde_json::Value> =
            serde_json::from_str(include_str!("../../../fixtures/find/shown.json"))
                .expect("fixture");
        for case in &cases {
            let words = |text: &str| {
                text.replace(APART, " ")
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
            };
            let md = case["md"].as_str().expect("md");
            assert_eq!(
                words(&markdown_text(md)),
                case["shown"].as_str().expect("shown"),
                "{md:?}"
            );
        }
    }

    #[test]
    fn a_message_is_searched_by_what_the_chat_shows_of_it() {
        let shown = |role, content: &str, tool| shown_text(&event(role, content, tool));
        // The person's words are shown as typed, attached files by name.
        let mine = shown(
            ChatRole::User,
            "see **this**\n\nAttached files:\n- /home/me/secret-folder/plan.pdf\n- /home/me/a.heic\n- /home/me/a.heic.noyce.jpg",
            None,
        )
        .expect("shown");
        assert!(mine.contains("**this**") && mine.contains("plan.pdf"));
        assert!(!mine.contains("secret-folder") && !mine.contains("noyce.jpg"));
        assert!(!mine.contains("Attached files"));
        // Noyce's own brief in front of a side chat, and the stand-ins of pasted pictures.
        let side = "<noyce_side_chat main=\"Main\">brief words</noyce_side_chat>\n\nwhy?\n[Image]";
        assert_eq!(shown(ChatRole::User, side, None).as_deref(), Some("why?"));
        // A tool step shows its tool and its line.
        let step = shown(ChatRole::Tool, " npm run *build* ", Some("Bash")).expect("step");
        assert_eq!(
            (count("bash", &step), count("npm run *build*", &step)),
            (1, 1)
        );
        // Pictures, notes and empty messages show no words.
        assert_eq!(shown(ChatRole::Tool, "[Image]", Some("image")), None);
        assert_eq!(
            shown(ChatRole::System, "Conversation compacted", None),
            None
        );
        assert_eq!(shown(ChatRole::Assistant, "  ", None), None);
        // What the agent thought is on screen too.
        let mut thought = event(ChatRole::System, "maybe *so*", None);
        thought.status = Some("thinking".into());
        assert_eq!(shown_text(&thought).as_deref(), Some("maybe so\0"));
    }

    /// Whatever an agent writes, reading it neither stops nor takes long.
    #[test]
    fn odd_text_is_read_quickly() {
        let started = std::time::Instant::now();
        for bit in [
            "[", "*a ", "_", "`", "``a` ", "> ", "- ", "|", "~~x", "<", "&", "![", "](", "\\",
            "a_ *b ",
        ] {
            let _ = markdown_text(&bit.repeat(20_000));
            let _ = markdown_text(&format!("{bit}\n").repeat(2_000));
        }
        assert!(started.elapsed().as_secs() < 20, "{:?}", started.elapsed());
    }

    #[test]
    fn every_cut_of_a_reply_is_read_without_a_fault() {
        let all = include_str!("../../../fixtures/find/shown.json");
        for case in serde_json::from_str::<Vec<serde_json::Value>>(all).expect("fixture") {
            let md = case["md"].as_str().expect("md");
            for (at, _) in md.char_indices() {
                let _ = markdown_text(&md[at..]);
                let _ = markdown_text(&md[..at]);
            }
        }
    }
}
