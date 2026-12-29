//! What the marks in a message mean: `**bold**`, `*italic*` or `_italic_`, `~~struck~~`,
//! `` `code` ``, ```` ```code``` ````, `> quote`, `- ` and `1. ` lists, `||hidden||` and
//! `[words](https://…)`. Marks that make no pair, or stand inside a word or an address, are text
//! like any other, so nothing somebody wrote is ever lost. Reading takes time in proportion to the
//! length, whatever the text.
use std::{cell::LazyCell, collections::HashMap};

use reqwest::Url;

/// Opens and closes a block of code.
const FENCE: &str = "```";
/// A longer address is no link, only text.
const ADDRESS_MAX: usize = 2_048;
/// Up to this many emoji on their own are shown large.
const LARGE_MAX: usize = 10;
/// Most characters of one emoji; joined ones with skin tones have up to ten.
const EMOJI_CHARS: usize = 12;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    /// May hold line breaks.
    Text(Vec<Span>),
    /// May hold line breaks.
    Quote(Vec<Span>),
    List {
        /// The number of the first item; `None` for a list without numbers.
        from: Option<u32>,
        items: Vec<Vec<Span>>,
    },
    Code {
        /// As it was written after the opening marks; may be empty.
        language: String,
        text: String,
    },
}

/// A piece of text that looks the same all through.
#[allow(
    clippy::struct_excessive_bools,
    reason = "each is one independent look of the text"
)]
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Span {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub struck: bool,
    pub code: bool,
    /// Shown only once someone asks for it.
    pub hidden: bool,
    /// Where these words lead: http, https or mailto. They may say something else.
    pub link: Option<String>,
}

pub fn read(raw: &str) -> Vec<Block> {
    let mut blocks = Vec::new();
    // What comes before `done` is in `blocks`; the next fence is looked for from `from` on.
    let (mut done, mut from) = (0, 0);
    // Where the line of the last fence begins, and that fence.
    let (mut line, mut seen) = (0, 0);
    while let Some(open) = find(raw, FENCE, from) {
        line = raw[seen..open].rfind('\n').map_or(line, |at| seen + at + 1);
        seen = open;
        // Code in a quote stays with it.
        if raw[line..open].starts_with("> ") {
            from = find(raw, "\n", open).unwrap_or(raw.len());
            continue;
        }
        let inside = open + FENCE.len();
        let Some(close) = find(raw, FENCE, inside) else {
            break;
        };
        let body = &raw[inside..close];
        if body.trim().is_empty() {
            from = close;
            continue;
        }
        lines(&raw[done..open], &mut blocks);
        blocks.push(code_block(body));
        done = close + FENCE.len();
        (from, line, seen) = (done, done, done);
    }
    lines(&raw[done..], &mut blocks);
    blocks
}

fn find(raw: &str, what: &str, from: usize) -> Option<usize> {
    raw[from..].find(what).map(|at| from + at)
}

fn code_block(body: &str) -> Block {
    let named = |c: char| c.is_alphanumeric() || matches!(c, '+' | '#' | '-' | '_' | '.');
    let (language, text) = match body.split_once('\n') {
        Some((first, rest)) if first.trim().is_empty() => ("", rest),
        Some((first, rest)) if first.trim().chars().all(named) && !rest.trim().is_empty() => {
            (first.trim(), rest)
        }
        _ => ("", body),
    };
    Block::Code {
        language: language.to_owned(),
        text: text.trim_end_matches(['\n', '\r']).to_owned(),
    }
}

/// What a line is by how it starts.
enum Line<'a> {
    Text,
    Quote(&'a str),
    Item(Option<u32>, &'a str),
}

impl<'a> Line<'a> {
    fn of(line: &'a str) -> Self {
        let filled = |words: &&str| !words.trim().is_empty();
        if let Some(words) = line.strip_prefix("> ").filter(filled) {
            return Self::Quote(words);
        }
        let line = line.trim_start();
        if let Some(words) = line.strip_prefix("- ").filter(filled) {
            return Self::Item(None, words);
        }
        let digits = line.bytes().take(10).take_while(u8::is_ascii_digit).count();
        let (number, rest) = line.split_at(digits);
        // "007." would come back as "7.".
        let number = Some(number).filter(|n| n.len() < 10 && (!n.starts_with('0') || *n == "0"));
        let number = number.and_then(|n| n.parse().ok());
        match (number, rest.strip_prefix(". ").filter(filled)) {
            (Some(number), Some(words)) => Self::Item(Some(number), words),
            _ => Self::Text,
        }
    }
}

/// The block that the next line may still belong to.
enum Open<'a> {
    Nothing,
    /// From where to where in the text.
    Text(usize, usize),
    Quote(Vec<&'a str>),
    List(Option<u32>, Vec<&'a str>),
}

impl Open<'_> {
    fn close(self, text: &str, blocks: &mut Vec<Block>) {
        match self {
            Self::Nothing => {}
            Self::Text(from, to) => {
                let text = text[from..to].trim_matches(['\n', '\r']);
                if !text.trim().is_empty() {
                    blocks.push(Block::Text(spans(text)));
                }
            }
            Self::Quote(lines) => blocks.push(Block::Quote(spans(&lines.join("\n")))),
            Self::List(from, items) => blocks.push(Block::List {
                from,
                items: items.into_iter().map(spans).collect(),
            }),
        }
    }
}

/// Reads text without blocks of code.
fn lines(text: &str, blocks: &mut Vec<Block>) {
    let mut open = Open::Nothing;
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let end = at + line.len();
        let line = line.trim_end_matches(['\n', '\r']);
        open = match (open, Line::of(line)) {
            (Open::Text(from, _), Line::Text) => Open::Text(from, end),
            (Open::Quote(mut lines), Line::Quote(words)) => {
                lines.push(words);
                Open::Quote(lines)
            }
            // An empty line of a quote.
            (Open::Quote(mut lines), Line::Text) if line.trim_end() == ">" => {
                lines.push("");
                Open::Quote(lines)
            }
            (Open::List(from, mut items), Line::Item(number, words))
                if number == following(from, items.len()) =>
            {
                items.push(words);
                Open::List(from, items)
            }
            (before, line) => {
                before.close(text, blocks);
                match line {
                    Line::Text => Open::Text(at, end),
                    Line::Quote(words) => Open::Quote(vec![words]),
                    Line::Item(number, words) => Open::List(number, vec![words]),
                }
            }
        };
        at = end;
    }
    open.close(text, blocks);
}

/// The number after `count` items: another one begins a new list, so each shows as written.
fn following(from: Option<u32>, count: usize) -> Option<u32> {
    from?.checked_add(u32::try_from(count).ok()?)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mark {
    Bold,
    Star,
    Underscore,
    Struck,
    Hidden,
}

impl Mark {
    const COUNT: usize = 5;

    /// What `count` times `c` in a row stands for.
    const fn of(c: char, count: usize) -> &'static [Self] {
        match (c, count) {
            ('*', 1) => &[Self::Star],
            ('*', 2) => &[Self::Bold],
            ('*', 3) => &[Self::Bold, Self::Star],
            ('_', 1) => &[Self::Underscore],
            ('~', 2) => &[Self::Struck],
            ('|', 2) => &[Self::Hidden],
            _ => &[],
        }
    }

    const fn width(self) -> usize {
        match self {
            Self::Star | Self::Underscore => 1,
            Self::Bold | Self::Struck | Self::Hidden => 2,
        }
    }
}

enum Token<'a> {
    Text(&'a str),
    Code(&'a str),
    Link(&'a str, String),
    /// Marks in a row, with those of them that found their pair.
    Marks {
        raw: &'a str,
        paired: Vec<Mark>,
        closing: bool,
    },
}

/// Marks that wait for their pair, the last one last.
#[derive(Default)]
struct Waiting {
    /// With the token each is in.
    marks: Vec<(Mark, usize)>,
    count: [usize; Mark::COUNT],
}

impl Waiting {
    fn push(&mut self, mark: Mark, token: usize) {
        self.count[mark as usize] += 1;
        self.marks.push((mark, token));
    }

    /// The token `mark` was opened in. What was opened after it stays text, save its neighbour in
    /// the same token: `***` opens two at once, in no order.
    fn close(&mut self, mark: Mark) -> Option<usize> {
        if self.count[mark as usize] == 0 {
            return None;
        }
        let mut last = None;
        while let Some((other, token)) = self.marks.pop() {
            self.count[other as usize] -= 1;
            if other == mark {
                if let Some((beside, within)) = last
                    && within == token
                {
                    self.push(beside, token);
                }
                return Some(token);
            }
            last = Some((other, token));
        }
        None
    }

    /// Which of `marks` to close first: the one opened last.
    fn nearest(&self, marks: &[Mark]) -> Option<Mark> {
        let awaited = marks.iter().any(|&mark| self.count[mark as usize] > 0);
        let mut waiting = self.marks.iter().rev().map(|&(mark, _)| mark);
        awaited
            .then(|| waiting.find(|mark| marks.contains(mark)))
            .flatten()
    }
}

/// Reads the marks inside a block.
fn spans(text: &str) -> Vec<Span> {
    let mut reader = Reader {
        text,
        tokens: Vec::new(),
        waiting: Waiting::default(),
        done: 0,
    };
    let codes = codes(text);
    let mut codes = codes.into_iter().peekable();
    let brackets = LazyCell::new(|| brackets(text));
    let mut at = 0;
    while let Some(next) = text[at..].find(['*', '_', '~', '|', '`', '[', 'h', 'H']) {
        at += next;
        let rest = &text[at..];
        let c = rest.chars().next().unwrap_or_default();
        // Not for a letter: a long row of one would be counted again at each of them.
        let row = match c {
            '[' | 'h' | 'H' => 1,
            _ => rest.len() - rest.trim_start_matches(c).len(),
        };
        while codes.next_if(|code| code.start < at).is_some() {}
        at = match c {
            '`' => match codes.next_if(|code| code.start == at) {
                Some(code) => reader.token(at, code.end, Token::Code(code.inside(text))),
                None => at + row,
            },
            '[' => {
                let before = codes.peek().map_or(text.len(), |code| code.start);
                match link(text, at, before, &brackets) {
                    Some((words, address, end)) => {
                        reader.token(at, end, Token::Link(words, address))
                    }
                    None => at + 1,
                }
            }
            'h' | 'H' => at + address_length(text, at).unwrap_or(1),
            _ => {
                reader.marks(at, at + row, Mark::of(c, row));
                at + row
            }
        };
    }
    reader.finish()
}

struct Reader<'a> {
    text: &'a str,
    tokens: Vec<Token<'a>>,
    waiting: Waiting,
    /// What comes before is in `tokens`.
    done: usize,
}

impl<'a> Reader<'a> {
    /// Puts `token` for what stands from `from` to `to`, and gives `to` back.
    fn token(&mut self, from: usize, to: usize, token: Token<'a>) -> usize {
        if self.done < from {
            let text = &self.text[self.done..from];
            self.tokens.push(Token::Text(text));
        }
        self.tokens.push(token);
        self.done = to;
        to
    }

    fn marks(&mut self, from: usize, to: usize, marks: &[Mark]) {
        let before = self.text[..from].chars().next_back();
        let after = self.text[to..].chars().next();
        // A backslash keeps a mark as it is, and stays: ¯\_(ツ)_/¯ is no italics.
        if marks.is_empty() || before == Some('\\') {
            return;
        }
        let blank = |c: Option<char>| c.is_none_or(char::is_whitespace);
        let mut paired = Vec::new();
        if !blank(before) && !after.is_some_and(is_in_word) {
            let mut left = marks.to_vec();
            while let Some(mark) = self.waiting.nearest(&left) {
                let Some(opened) = self.waiting.close(mark) else {
                    break;
                };
                if let Some(Token::Marks { paired, .. }) = self.tokens.get_mut(opened) {
                    paired.push(mark);
                }
                paired.push(mark);
                left.retain(|&other| other != mark);
            }
        }
        let closing = !paired.is_empty();
        let opening = !closing && !blank(after) && !before.is_some_and(is_in_word);
        if !closing && !opening {
            return;
        }
        let raw = &self.text[from..to];
        self.token(
            from,
            to,
            Token::Marks {
                raw,
                paired,
                closing,
            },
        );
        if opening {
            let token = self.tokens.len() - 1;
            for &mark in marks {
                self.waiting.push(mark, token);
            }
        }
    }

    fn finish(mut self) -> Vec<Span> {
        let end = self.text.len();
        if self.done < end {
            self.token(end, end, Token::Text(""));
        }
        let mut spans = Vec::new();
        let mut depth = [0_usize; Mark::COUNT];
        for token in self.tokens {
            match token {
                Token::Text(text) => put(&mut spans, text, looks(depth)),
                Token::Code(text) => {
                    let code = true;
                    put(
                        &mut spans,
                        text,
                        Span {
                            code,
                            ..looks(depth)
                        },
                    );
                }
                Token::Link(words, address) => {
                    let link = Some(address);
                    put(
                        &mut spans,
                        words,
                        Span {
                            link,
                            ..looks(depth)
                        },
                    );
                }
                Token::Marks {
                    raw,
                    paired,
                    closing,
                } => {
                    let used: usize = paired.iter().map(|mark| mark.width()).sum();
                    // Marks left over stay outside the pair.
                    let left = &raw[..raw.len() - used];
                    if !closing {
                        put(&mut spans, left, looks(depth));
                    }
                    for mark in paired {
                        let depth = &mut depth[mark as usize];
                        *depth = if closing { *depth - 1 } else { *depth + 1 };
                    }
                    if closing {
                        put(&mut spans, left, looks(depth));
                    }
                }
            }
        }
        spans
    }
}

/// How text looks inside this many marks of each kind.
fn looks(depth: [usize; Mark::COUNT]) -> Span {
    let inside = |mark: Mark| depth[mark as usize] > 0;
    Span {
        bold: inside(Mark::Bold),
        italic: inside(Mark::Star) || inside(Mark::Underscore),
        struck: inside(Mark::Struck),
        hidden: inside(Mark::Hidden),
        ..Span::default()
    }
}

/// Adds `text`, to the last span if it looks the same.
fn put(spans: &mut Vec<Span>, text: &str, look: Span) {
    if text.is_empty() {
        return;
    }
    if let Some(last) = spans.last_mut()
        && last.link.is_none()
        && look.link.is_none()
        && (last.bold, last.italic, last.struck, last.code, last.hidden)
            == (look.bold, look.italic, look.struck, look.code, look.hidden)
    {
        last.text.push_str(text);
        return;
    }
    spans.push(Span {
        text: text.to_owned(),
        ..look
    });
}

/// Whether a mark beside `c` is inside a word. Scripts that put no space between words, or hang
/// endings on them, have their marks anywhere.
fn is_in_word(c: char) -> bool {
    c.is_alphanumeric()
        && !matches!(c,
            '\u{0E00}'..='\u{0EFF}' | '\u{1000}'..='\u{109F}' | '\u{1780}'..='\u{17FF}'
            | '\u{3040}'..='\u{30FF}' | '\u{3400}'..='\u{9FFF}' | '\u{AC00}'..='\u{D7A3}'
            | '\u{F900}'..='\u{FAFF}' | '\u{20000}'..='\u{3FFFF}')
}

/// Code in a line, with its marks.
struct Code {
    start: usize,
    end: usize,
    marks: usize,
}

impl Code {
    fn inside<'a>(&self, text: &'a str) -> &'a str {
        let code = &text[self.start + self.marks..self.end - self.marks];
        // Two marks hold code that has one itself, set apart by a space.
        let apart = code.strip_prefix(' ').and_then(|c| c.strip_suffix(' '));
        apart.filter(|_| self.marks > 1).unwrap_or(code)
    }
}

/// Every piece of code in a text: from some backticks to the next row of as many.
fn codes(text: &str) -> Vec<Code> {
    let mut rows: Vec<(usize, usize)> = Vec::new();
    for (at, _) in text.match_indices('`') {
        match rows.last_mut() {
            Some((start, marks)) if *start + *marks == at => *marks += 1,
            _ => rows.push((at, 1)),
        }
    }
    let mut last = HashMap::new();
    let mut pairs: Vec<Option<usize>> = Vec::with_capacity(rows.len());
    for (index, &(_, marks)) in rows.iter().enumerate().rev() {
        pairs.push(last.insert(marks, index));
    }
    pairs.reverse();
    let mut codes = Vec::new();
    let mut from = 0;
    for (index, (&(start, marks), pair)) in rows.iter().zip(pairs).enumerate() {
        let Some(pair) = pair.filter(|_| index >= from) else {
            continue;
        };
        let end = rows[pair].0 + marks;
        if !text[start + marks..end - marks].trim().is_empty() {
            codes.push(Code { start, end, marks });
            from = pair + 1;
        }
    }
    codes
}

/// Where each round bracket closes, if that is before the next space.
fn brackets(text: &str) -> HashMap<usize, usize> {
    let mut closes = HashMap::new();
    let mut open = Vec::new();
    for (at, c) in text.char_indices() {
        match c {
            '(' => open.push(at),
            ')' => {
                if let Some(from) = open.pop() {
                    closes.insert(from, at);
                }
            }
            c if c.is_whitespace() => open.clear(),
            _ => {}
        }
    }
    closes
}

/// The words and the address of the link that begins at `at`, and its end, which is not past
/// `before`, where code begins.
fn link<'a>(
    text: &'a str,
    at: usize,
    before: usize,
    brackets: &HashMap<usize, usize>,
) -> Option<(&'a str, String, usize)> {
    let from = at + 1;
    let to = from + text[from..].find(['[', ']', '\n'])?;
    let words = &text[from..to];
    let round = to + 1;
    if !text[to..].starts_with("](") || words.trim().is_empty() {
        return None;
    }
    let close = *brackets.get(&round)?;
    if close >= before {
        return None;
    }
    Some((words, address(&text[round + 1..close])?, close + 1))
}

/// `raw` as an address one may open. Letters that only look like others are written out.
fn address(raw: &str) -> Option<String> {
    if raw.len() > ADDRESS_MAX || raw.chars().any(char::is_control) {
        return None;
    }
    let mail = starts_with(raw, "mailto:");
    if !mail && !starts_with(raw, "http://") && !starts_with(raw, "https://") {
        return None;
    }
    let url = Url::parse(raw).ok()?;
    if mail && !url.path().contains('@') {
        return None;
    }
    Some(if raw.is_ascii() {
        raw.to_owned()
    } else {
        url.into()
    })
}

fn starts_with(raw: &str, scheme: &str) -> bool {
    let start = raw.as_bytes().get(..scheme.len());
    start.is_some_and(|start| start.eq_ignore_ascii_case(scheme.as_bytes()))
}

/// How long the bare address at `at` is, if one begins there. Marks and stops at its end are not
/// part of it.
fn address_length(text: &str, at: usize) -> Option<usize> {
    let rest = &text[at..];
    let before = text[..at].chars().next_back();
    if before.is_some_and(char::is_alphanumeric)
        || !starts_with(rest, "http://") && !starts_with(rest, "https://")
    {
        return None;
    }
    let ends = |c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '`' | '|');
    let whole = &rest[..rest.find(ends).unwrap_or(rest.len())];
    let trailing = |c: char| "*_~.,;:!?)]}'".contains(c);
    Some(whole.trim_end_matches(trailing).len())
}

/// A message in one line without its marks, for lists and notices; hidden text stays hidden.
pub fn plain(raw: &str) -> String {
    let mut line = String::new();
    for block in read(raw) {
        match block {
            Block::Text(spans) | Block::Quote(spans) => put_plain(&mut line, &spans),
            Block::List { from, items } => {
                for (index, item) in items.iter().enumerate() {
                    if let Some(number) = following(from, index) {
                        line.push_str(&number.to_string());
                        line.push_str(". ");
                    }
                    put_plain(&mut line, item);
                }
            }
            Block::Code { text, .. } => line.push_str(&text),
        }
        line.push(' ');
    }
    line.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn put_plain(line: &mut String, spans: &[Span]) {
    let mut hidden = false;
    for span in spans {
        if !span.hidden {
            line.push_str(&span.text);
        } else if !hidden {
            line.push_str("Hidden text");
        }
        hidden = span.hidden;
    }
    line.push(' ');
}

/// Whether a message is 1 to 10 emoji and nothing else, to show them large.
pub fn only_emoji(raw: &str) -> bool {
    let mut rest = raw.trim();
    for _ in 0..LARGE_MAX {
        let ends = rest.char_indices().map(|(at, c)| at + c.len_utf8());
        let ends: Vec<usize> = ends.take(EMOJI_CHARS).collect();
        let mut longest = ends.into_iter().rev();
        let Some(end) = longest.find(|&end| emojis::get(&rest[..end]).is_some()) else {
            return false;
        };
        rest = rest[end..].trim_start();
        if rest.is_empty() {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests;
