//! The words in texts and office files, in the helper process.
use std::{
    fs::File,
    io::{BufReader, Read},
    path::Path,
};

use domain::{FILE_TEXT_MAX_BYTES, FileKind};
use quick_xml::{Reader, events::Event};
use zip::ZipArchive;

use super::{
    helper::Passage,
    reader::Trouble::{self, Unreadable},
};

/// Longest part of a page, in bytes. PostgreSQL indexes no text over a megabyte.
const PART_MAX: usize = 64 * 1024;
/// Most that one file inside an office file may unpack to.
const UNPACKED_MAX: u64 = 256 * 1024 * 1024;

/// Collects words page by page, as many as are kept of one file.
#[derive(Default)]
pub(super) struct Kept {
    pub(super) passages: Vec<Passage>,
    /// There was more.
    pub(super) cut: bool,
    page: i32,
    bytes: usize,
}

impl Kept {
    /// Adds the next page; one without words only counts.
    pub(super) fn page(&mut self, text: &str) {
        self.page += 1;
        // PostgreSQL takes no text with a zero in it.
        let text = text.replace('\0', "");
        let mut rest = text.trim();
        let room = FILE_TEXT_MAX_BYTES - self.bytes;
        if rest.len() > room {
            rest = &rest[..rest.floor_char_boundary(room)];
            self.cut = true;
        }
        self.bytes += rest.len();
        let mut part = 0;
        while !rest.is_empty() {
            let (now, later) = rest.split_at(break_at(rest));
            self.passages.push(Passage {
                page: self.page,
                part,
                text: now.to_owned(),
            });
            part += 1;
            rest = later;
        }
    }
}

/// Where to end a part: at the last space that fits, so no word is torn.
fn break_at(text: &str) -> usize {
    if text.len() <= PART_MAX {
        return text.len();
    }
    let fits = text.floor_char_boundary(PART_MAX);
    text[..fits]
        .rfind(char::is_whitespace)
        .filter(|&at| at > 0)
        .unwrap_or(fits)
}

/// The words in a file, and whether some were left out.
pub(super) fn read(kind: FileKind, path: &Path) -> Result<(Vec<Passage>, bool), Trouble> {
    let mut kept = Kept::default();
    match kind {
        FileKind::Text => plain(path, &mut kept)?,
        FileKind::Word => {
            let mut letter = open(path)?;
            let text = letter.text("word/document.xml", &[])?;
            kept.page(&text);
            kept.cut |= letter.cut;
        }
        FileKind::Excel => {
            let mut book = open(path)?;
            let shared = if book.has("xl/sharedStrings.xml") {
                book.shared()?
            } else {
                Vec::new()
            };
            for sheet in book.numbered("xl/worksheets/sheet") {
                let text = book.text(&sheet, &shared)?;
                kept.page(&text);
            }
            // The texts are in the order they were first typed, so any cell may miss its own.
            kept.cut |= book.cut;
        }
        FileKind::PowerPoint => {
            let mut talk = open(path)?;
            for slide in talk.numbered("ppt/slides/slide") {
                let text = talk.text(&slide, &[])?;
                kept.page(&text);
            }
            kept.cut |= talk.cut;
        }
        _ => return Err(Unreadable),
    }
    Ok((kept.passages, kept.cut))
}

fn plain(path: &Path, kept: &mut Kept) -> Result<(), Trouble> {
    let file = File::open(path)?;
    // In UTF-16 a text takes up to twice the room.
    let most = u64::try_from(FILE_TEXT_MAX_BYTES * 2 + 2).unwrap_or(u64::MAX);
    let longer = file.metadata().is_ok_and(|file| file.len() > most);
    let mut bytes = Vec::new();
    file.take(most)
        .read_to_end(&mut bytes)
        .map_err(|_| Unreadable)?;
    kept.page(&decode(&bytes));
    kept.cut |= longer;
    Ok(())
}

/// UTF-8, UTF-16 with its mark, or else the older encoding of western Windows.
pub(super) fn decode(bytes: &[u8]) -> String {
    let wide = |rest: &[u8], unit: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = rest.as_chunks().0.iter().map(|&pair| unit(pair)).collect();
        String::from_utf16_lossy(&units)
    };
    if let Some(rest) = bytes.strip_prefix(b"\xff\xfe") {
        return wide(rest, u16::from_le_bytes);
    }
    if let Some(rest) = bytes.strip_prefix(b"\xfe\xff") {
        return wide(rest, u16::from_be_bytes);
    }
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        // Only a letter cut off at the end.
        Err(error) if error.error_len().is_none() => String::from_utf8_lossy(bytes).into_owned(),
        Err(_) => bytes.iter().map(|&b| char::from(b)).collect(),
    }
}

struct Office {
    archive: ZipArchive<BufReader<File>>,
    /// Whether a part was left before its end.
    cut: bool,
}

fn open(path: &Path) -> Result<Office, Trouble> {
    let file = File::open(path)?;
    let archive = ZipArchive::new(BufReader::new(file)).map_err(|_| Unreadable)?;
    Ok(Office {
        archive,
        cut: false,
    })
}

impl Office {
    fn has(&self, name: &str) -> bool {
        self.archive.file_names().flatten().any(|file| file == name)
    }

    /// `<start><number>.xml` in the order of the numbers.
    fn numbered(&self, start: &str) -> Vec<String> {
        let mut found: Vec<(u32, String)> = (self.archive.file_names().flatten())
            .filter_map(|name| {
                let number = name.strip_prefix(start)?.strip_suffix(".xml")?;
                Some((number.parse().ok()?, name.into_owned()))
            })
            .collect();
        found.sort_unstable();
        found.into_iter().map(|(_, name)| name).collect()
    }

    /// The text of one part, with a line for each paragraph or row. `shared` are a workbook's
    /// texts, which its cells name by number.
    fn text(&mut self, name: &str, shared: &[String]) -> Result<String, Trouble> {
        let mut text = String::new();
        self.walk(name, |piece| {
            match piece {
                Piece::Text(words) => text.push_str(words),
                Piece::Shared(at) => {
                    text.push_str(shared.get(at).map_or("", String::as_str));
                }
                Piece::Space => text.push(' '),
                Piece::Line => text.push('\n'),
                Piece::SharedEnd => {}
            }
            text.len() <= FILE_TEXT_MAX_BYTES
        })?;
        Ok(text)
    }

    fn shared(&mut self) -> Result<Vec<String>, Trouble> {
        let (mut all, mut one, mut bytes) = (Vec::new(), String::new(), 0);
        self.walk("xl/sharedStrings.xml", |piece| {
            match piece {
                Piece::Text(words) => {
                    bytes += words.len();
                    one.push_str(words);
                }
                Piece::SharedEnd => all.push(std::mem::take(&mut one)),
                Piece::Shared(_) | Piece::Space | Piece::Line => {}
            }
            bytes <= FILE_TEXT_MAX_BYTES
        })?;
        Ok(all)
    }

    /// Goes through one part without holding it in memory, for as long as `take` wants more.
    fn walk(&mut self, name: &str, mut take: impl FnMut(Piece<'_>) -> bool) -> Result<(), Trouble> {
        let part = self.archive.by_name(name).map_err(|_| Unreadable)?;
        let mut reader = Reader::from_reader(BufReader::new(part.take(UNPACKED_MAX)));
        let (mut buffer, mut words, mut by_number) = (Vec::new(), false, false);
        loop {
            buffer.clear();
            let event = reader
                .read_event_into(&mut buffer)
                .map_err(|_| Unreadable)?;
            let more = match event {
                Event::Eof => {
                    self.cut |= reader.get_ref().get_ref().limit() == 0;
                    return Ok(());
                }
                Event::Start(tag) => {
                    match tag.local_name().as_ref() {
                        // A cell says whether its value is the number of a shared text.
                        b"c" => {
                            let kind = tag.try_get_attribute("t").ok().flatten();
                            by_number = kind.is_some_and(|kind| kind.value.as_ref() == b"s");
                        }
                        b"t" | b"v" => words = true,
                        _ => {}
                    }
                    true
                }
                Event::Empty(tag) => match tag.local_name().as_ref() {
                    b"tab" => take(Piece::Space),
                    b"br" | b"cr" => take(Piece::Line),
                    _ => true,
                },
                Event::End(tag) => match tag.local_name().as_ref() {
                    b"t" | b"v" => {
                        words = false;
                        true
                    }
                    b"c" => take(Piece::Space),
                    b"p" | b"row" => take(Piece::Line),
                    b"si" => take(Piece::SharedEnd),
                    _ => true,
                },
                Event::Text(text) if words => {
                    let text = text.decode().map_err(|_| Unreadable)?;
                    if by_number {
                        text.trim()
                            .parse()
                            .map_or(true, |at| take(Piece::Shared(at)))
                    } else {
                        take(Piece::Text(&text))
                    }
                }
                Event::GeneralRef(name) if words => {
                    let letter = match name.resolve_char_ref() {
                        Ok(Some(letter)) => Some(letter),
                        _ => match &*name {
                            b"amp" => Some('&'),
                            b"lt" => Some('<'),
                            b"gt" => Some('>'),
                            b"quot" => Some('"'),
                            b"apos" => Some('\''),
                            _ => None,
                        },
                    };
                    letter.is_none_or(|letter| take(Piece::Text(letter.encode_utf8(&mut [0; 4]))))
                }
                _ => true,
            };
            if !more {
                self.cut = true;
                return Ok(());
            }
        }
    }
}

enum Piece<'a> {
    Text(&'a str),
    /// The number of a workbook's shared text.
    Shared(usize),
    Space,
    Line,
    /// The end of one shared text.
    SharedEnd,
}
