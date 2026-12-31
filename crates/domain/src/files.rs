//! Files: what a file is by what is in it, how large it may be, when it is erased, and the
//! smaller copies made for looking at it.
use serde::{Deserialize, Serialize};

use crate::{
    Actor, DomainError, attachment_name, can_run_workspace, is_program,
    planning::ATTACHMENT_NAME_MAX,
};

/// Largest file, unless a workspace allows less.
pub const FILE_MAX_BYTES: i64 = 100 * 1024 * 1024;
/// Largest file of a server that keeps files in its database, where each is held in memory whole.
pub const DATABASE_FILE_MAX_BYTES: i64 = 50 * 1024 * 1024;
/// The least a workspace may allow as its largest file.
const FILE_MAX_BYTES_MIN: i64 = 1024 * 1024;
/// How many bytes from its start [`file_type`] needs of a file.
pub const FILE_HEAD: usize = 4096;
/// Most bytes one person may upload to a workspace in an hour.
pub const PERSON_HOUR_BYTES: i64 = 5 * 1024 * 1024 * 1024;
/// Pictures with more pixels have no copies: opening one could take gigabytes.
pub const PICTURE_PIXELS_MAX: u64 = 50_000_000;
/// Most text kept of one file, for searching.
pub const FILE_TEXT_MAX_BYTES: usize = 5 * 1024 * 1024;
/// Longest time a workspace may keep removed files.
const TRASH_DAYS_MAX: i32 = 365;

/// What a file is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileKind {
    Picture,
    Pdf,
    /// Also code, CSV, HTML and SVG, which are shown as text and never run.
    Text,
    Word,
    Excel,
    PowerPoint,
    Video,
    Sound,
    /// Also a kind from a newer server.
    #[serde(other)]
    Other,
}

impl FileKind {
    pub const ALL: [Self; 9] = [
        Self::Picture,
        Self::Pdf,
        Self::Text,
        Self::Word,
        Self::Excel,
        Self::PowerPoint,
        Self::Video,
        Self::Sound,
        Self::Other,
    ];

    /// As it is stored and sent.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Picture => "picture",
            Self::Pdf => "pdf",
            Self::Text => "text",
            Self::Word => "word",
            Self::Excel => "excel",
            Self::PowerPoint => "power_point",
            Self::Video => "video",
            Self::Sound => "sound",
            Self::Other => "other",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.name() == name)
    }

    /// The kind of a stored file, from the media type it was stored with.
    pub fn of_type(mime: &str) -> Self {
        let is = |part: &str| mime.contains(part);
        match mime.split_once('/').map_or(mime, |(family, _)| family) {
            "text" => Self::Text,
            "image" if mime == "image/svg+xml" => Self::Text,
            "image" => Self::Picture,
            "video" => Self::Video,
            "audio" => Self::Sound,
            _ if mime == "application/pdf" => Self::Pdf,
            _ if WRITTEN.contains(&mime) => Self::Text,
            _ if is("wordprocessingml") || is("msword") => Self::Word,
            _ if is("spreadsheetml") || is("ms-excel") => Self::Excel,
            _ if is("presentationml") || is("ms-powerpoint") => Self::PowerPoint,
            _ => Self::Other,
        }
    }
}

/// A file's kind and its media type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileType {
    pub kind: FileKind,
    pub mime: String,
}

const UNKNOWN: &str = "application/octet-stream";
/// Texts whose type does not say so.
const WRITTEN: [&str; 3] = [
    "application/json",
    "application/xml",
    "application/javascript",
];

/// What a file is, from its first [`FILE_HEAD`] bytes. Its name decides only what the content
/// leaves open: which office program an archive is for, and what sort of text a text is. `claimed`
/// is the type the upload came with, kept only where it contradicts nothing.
pub fn file_type(name: &str, head: &[u8], claimed: Option<&str>) -> FileType {
    let ending = (name.rsplit_once('.')).map_or("", |(_, ending)| ending);
    let ending = ending.to_ascii_lowercase();
    let claimed = crate::attachment_mime(claimed);
    let known = |kind, mime: &str| FileType {
        kind,
        mime: mime.to_owned(),
    };
    if let Some((kind, mime)) = by_content(head) {
        return known(kind, mime);
    }
    if head.starts_with(b"PK\x03\x04") {
        const OPEN_XML: &str = "application/vnd.openxmlformats-officedocument";
        return match ending.as_str() {
            "docx" => known(
                FileKind::Word,
                &format!("{OPEN_XML}.wordprocessingml.document"),
            ),
            "xlsx" => known(FileKind::Excel, &format!("{OPEN_XML}.spreadsheetml.sheet")),
            "pptx" => known(
                FileKind::PowerPoint,
                &format!("{OPEN_XML}.presentationml.presentation"),
            ),
            _ => known(FileKind::Other, "application/zip"),
        };
    }
    let by_ending = match ending.as_str() {
        "md" | "markdown" => Some("text/markdown"),
        "csv" => Some("text/csv"),
        "html" | "htm" => Some("text/html"),
        "svg" => Some("image/svg+xml"),
        "txt" | "log" => Some("text/plain"),
        _ => None,
    };
    let says_text = claimed.starts_with("text/");
    if is_text(head, by_ending.is_some() || says_text) {
        let written = WRITTEN.contains(&claimed.as_str());
        let mime = match by_ending {
            Some(mime) => mime,
            None if says_text || written => &claimed,
            None => "text/plain",
        };
        return known(FileKind::Text, mime);
    }
    // It is none of what the types below say, or it would have been known by now.
    let wrong = says_text
        || ["image/", "video/", "audio/"]
            .iter()
            .any(|kind| claimed.starts_with(kind))
        || claimed == "application/pdf";
    known(FileKind::Other, if wrong { UNKNOWN } else { &claimed })
}

/// Kinds that say what they are in their first bytes.
fn by_content(head: &[u8]) -> Option<(FileKind, &'static str)> {
    use FileKind::{Pdf, Picture, Sound, Video};
    let at = |from: usize, len: usize| head.get(from..from + len).unwrap_or_default();
    let brand = at(8, 4);
    Some(match head {
        _ if head.starts_with(b"\x89PNG\r\n\x1a\n") => (Picture, "image/png"),
        _ if head.starts_with(b"\xff\xd8\xff") => (Picture, "image/jpeg"),
        _ if head.starts_with(b"GIF87a") || head.starts_with(b"GIF89a") => (Picture, "image/gif"),
        _ if head.starts_with(b"II*\0") || head.starts_with(b"MM\0*") => (Picture, "image/tiff"),
        // Its two reserved numbers are 0, which words that begin with "BM" are not.
        _ if head.starts_with(b"BM") && at(6, 4) == [0; 4] => (Picture, "image/bmp"),
        _ if head.starts_with(b"%PDF-") => (Pdf, "application/pdf"),
        _ if head.starts_with(b"RIFF") => match brand {
            b"WEBP" => (Picture, "image/webp"),
            b"WAVE" => (Sound, "audio/wav"),
            b"AVI " => (Video, "video/x-msvideo"),
            _ => return None,
        },
        _ if at(4, 4) == b"ftyp" => match brand {
            b"heic" | b"heix" | b"hevc" | b"heim" | b"heis" | b"mif1" | b"msf1" => {
                (Picture, "image/heic")
            }
            b"avif" | b"avis" => (Picture, "image/avif"),
            b"M4A " | b"M4B " => (Sound, "audio/mp4"),
            b"qt  " => (Video, "video/quicktime"),
            _ => (Video, "video/mp4"),
        },
        _ if head.starts_with(b"\x1a\x45\xdf\xa3") => (Video, "video/webm"),
        _ if head.starts_with(b"ID3") => (Sound, "audio/mpeg"),
        [0xff, 0xf2 | 0xf3 | 0xfa | 0xfb, ..] => (Sound, "audio/mpeg"),
        _ if head.starts_with(b"OggS") => (Sound, "audio/ogg"),
        _ if head.starts_with(b"fLaC") => (Sound, "audio/flac"),
        _ => return None,
    })
}

/// Whether a file that starts with `head` is text; `called_text` when its name or type say so,
/// which older single-byte text needs, as any bytes could be that.
fn is_text(head: &[u8], called_text: bool) -> bool {
    if head.starts_with(b"\xff\xfe") || head.starts_with(b"\xfe\xff") {
        return true;
    }
    let head = head.get(..FILE_HEAD).unwrap_or(head);
    if head
        .iter()
        .any(|&b| b < 0x20 && !matches!(b, b'\t' | b'\n' | b'\r' | 0x0c | 0x1b))
    {
        return false;
    }
    match std::str::from_utf8(head) {
        Ok(_) => true,
        // Only a letter cut off at the end of the piece.
        Err(error) if error.error_len().is_none() => true,
        Err(_) => called_text,
    }
}

/// Whether pictures of a file can be made: the picture itself smaller, or the pages of a PDF.
pub fn has_copies(kind: FileKind, mime: &str) -> bool {
    kind == FileKind::Pdf
        || kind == FileKind::Picture && !matches!(mime, "image/heic" | "image/avif")
}

/// Whether the words in a file can be read.
pub const fn has_words(kind: FileKind) -> bool {
    matches!(
        kind,
        FileKind::Pdf | FileKind::Text | FileKind::Word | FileKind::Excel | FileKind::PowerPoint
    )
}

/// How good the smaller copies are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Quality {
    Balanced,
    #[default]
    High,
    Lossless,
}

impl Quality {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Balanced => "balanced",
            Self::High => "high",
            Self::Lossless => "lossless",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        [Self::Balanced, Self::High, Self::Lossless]
            .into_iter()
            .find(|quality| quality.name() == name)
    }
}

/// The sizes copies come in. Any other size could be asked for by the thousand.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CopySize {
    /// For cards, lists and chat.
    Small,
    /// For the preview screen.
    Screen,
    /// For big and sharp screens.
    Large,
}

impl CopySize {
    /// The longer side, in pixels.
    pub const fn pixels(self) -> u32 {
        match self {
            Self::Small => 320,
            Self::Screen => 1280,
            Self::Large => 2560,
        }
    }
}

/// The size of a copy of a picture of `width` by `height`: never larger than it, never nothing.
pub fn copy_size(width: u32, height: u32, size: CopySize) -> (u32, u32) {
    let longer = u64::from(width.max(height)).max(1);
    let most = u64::from(size.pixels()).min(longer);
    let fit = |side: u32| {
        let scaled = (u64::from(side) * most + longer / 2) / longer;
        u32::try_from(scaled).unwrap_or(u32::MAX).max(1)
    };
    (fit(width), fit(height))
}

/// The largest square of a picture, as its left, top and side: from the middle, or from the top
/// of a page.
pub fn square_of(width: u32, height: u32, page: bool) -> (u32, u32, u32) {
    let side = width.min(height);
    let top = if page { 0 } else { (height - side) / 2 };
    ((width - side) / 2, top, side)
}

/// What a workspace has settled about its files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileRules {
    pub quality: Quality,
    /// Largest file, in bytes; `None` for the server's own limit.
    pub max_bytes: Option<i64>,
    /// The kinds allowed; `None` for all. Programs never are.
    pub kinds: Option<Vec<FileKind>>,
    /// How long a removed file can come back; then it is erased.
    pub trash_days: i32,
    /// Most bytes of all files together; `None` for as many as the server has room for.
    pub space_bytes: Option<i64>,
}

impl Default for FileRules {
    fn default() -> Self {
        Self {
            quality: Quality::default(),
            max_bytes: None,
            kinds: None,
            trash_days: 30,
            space_bytes: None,
        }
    }
}

impl FileRules {
    pub fn check(&self) -> Result<(), DomainError> {
        let largest = self
            .max_bytes
            .is_none_or(|max| (FILE_MAX_BYTES_MIN..=FILE_MAX_BYTES).contains(&max));
        let kinds = self.kinds.as_ref().is_none_or(|kinds| !kinds.is_empty());
        let trash = (1..=TRASH_DAYS_MAX).contains(&self.trash_days);
        let space = self.space_bytes.is_none_or(|space| space > 0);
        if largest && kinds && trash && space {
            Ok(())
        } else {
            Err(DomainError::InvalidFileRules)
        }
    }

    /// The largest file here, where the server itself takes at most `server`.
    pub fn largest(&self, server: i64) -> i64 {
        self.max_bytes.map_or(server, |max| max.min(server))
    }
}

/// Changing [`FileRules`].
pub fn can_change_file_rules(actor: &Actor) -> bool {
    can_run_workspace(actor)
}

/// How much is stored already.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileUse {
    /// Bytes of all files in the workspace.
    pub space: i64,
    /// Bytes this person uploaded in the last hour.
    pub hour: i64,
}

/// Why a file is not stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileRefusal {
    TooLarge,
    /// A kind the workspace does not allow.
    Kind,
    /// The workspace is full.
    Space,
    /// This person uploaded as much as one may in an hour.
    Hour,
}

/// How much text of its files one workspace may keep for the search.
const TEXTS_MAX_BYTES: i64 = 1024 * 1024 * 1024;

/// Whether one more file of `size` bytes may be stored, on a server that takes at most `server`.
pub fn may_store(
    rules: &FileRules,
    server: i64,
    kind: FileKind,
    size: i64,
    used: FileUse,
) -> Result<(), FileRefusal> {
    if size > rules.largest(server) {
        Err(FileRefusal::TooLarge)
    } else if (rules.kinds.as_ref()).is_some_and(|kinds| !kinds.contains(&kind)) {
        Err(FileRefusal::Kind)
    } else if (rules.space_bytes).is_some_and(|space| used.space.saturating_add(size) > space) {
        Err(FileRefusal::Space)
    } else if used.hour.saturating_add(size) > PERSON_HOUR_BYTES {
        Err(FileRefusal::Hour)
    } else {
        Ok(())
    }
}

/// Whether copies of files, which can be made again, may take more of the disk: a fifth stays free,
/// or 50 GB of a large one.
pub fn copies_have_room(free: u64, total: u64) -> bool {
    free >= (total / 5).min(50 << 30)
}

/// How much text of a file of `size` bytes is kept for the search, where the texts of its workspace
/// take `taken` already. A small archive can hold hundreds of times its size.
pub fn text_room(size: i64, taken: i64) -> usize {
    let own = size.saturating_mul(20).max(256 * 1024);
    let left = TEXTS_MAX_BYTES.saturating_sub(taken).max(0);
    usize::try_from(own.min(left)).unwrap_or(0)
}

/// Whether `size` more bytes leave a tenth of the disk free, which the rest of the server needs.
pub fn disk_has_room(free: u64, total: u64, size: u64) -> bool {
    free.saturating_sub(size) >= total / 10 && free >= size
}

/// A name a stored file may be given: one that needs no cleaning, and not a program's.
pub fn file_name(name: &str) -> Result<String, DomainError> {
    if attachment_name(name) != name || is_program(name, &[]) {
        return Err(DomainError::InvalidFileName);
    }
    Ok(name.to_owned())
}

/// `wanted`, or with a number before its ending while a file already has that name.
pub fn free_file_name(wanted: &str, taken: impl Fn(&str) -> bool) -> String {
    let (stem, ending) = match wanted.rfind('.').filter(|&at| at > 0) {
        Some(at) => wanted.split_at(at),
        None => (wanted, ""),
    };
    let mut name = wanted.to_owned();
    let mut number = 2_usize;
    while taken(&name) {
        let end = format!(" ({number}){ending}");
        let room = ATTACHMENT_NAME_MAX.saturating_sub(end.chars().count());
        let start: String = stem.chars().take(room).collect();
        name = format!("{}{end}", start.trim_end());
        number += 1;
    }
    name
}

/// The name `typed` gives a file called `old`: the ending stays when only the rest is typed.
pub fn file_rename(old: &str, typed: &str) -> Result<String, DomainError> {
    let ending = |name: &str| {
        let at = name.rfind('.').filter(|&at| at > 0)?;
        let ending = &name[at..];
        // "Budget v1.2" ends in a number, not in a kind of file.
        let kind = ending.len() > 1 && !ending.contains(' ');
        (kind && !ending[1..].bytes().all(|b| b.is_ascii_digit())).then(|| ending.to_owned())
    };
    let typed = file_name(typed.trim())?;
    match ending(old) {
        Some(kept) if ending(&typed).is_none() => {
            file_name(&format!("{}{kept}", typed.trim_end_matches('.')))
        }
        _ => Ok(typed),
    }
}

/// `name` without the end of its stem, when it is longer than every disk and program takes: with
/// its folders, many programs of Windows read no more than 260 units.
fn shortened(name: &str) -> String {
    const UNITS: usize = 120;
    const BYTES: usize = 240;
    let at = name.rfind('.').filter(|at| name.len() - at <= 20);
    let (mut stem, ending) = name.split_at(at.unwrap_or(name.len()));
    let units = |text: &str| text.encode_utf16().count();
    while units(stem) + units(ending) > UNITS || stem.len() + ending.len() > BYTES {
        let mut letters = stem.chars();
        letters.next_back();
        stem = letters.as_str();
    }
    format!("{stem}{ending}")
}

/// What a file may be called on a person's disk. Whatever its name in Loomis is, this one names a
/// file in the folder it is put in: no path, no device of Windows, no hidden stream, and nothing
/// that turns the reading direction so that its ending seems another.
pub fn disk_name(name: &str) -> String {
    const DEVICES: [&str; 6] = ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"];
    let name: String = attachment_name(name)
        .chars()
        .filter(|c| !matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        .map(|c| if "<>:\"/\\|?*".contains(c) { '_' } else { c })
        .collect();
    let name = shortened(&name);
    // Windows drops these, and another name would come out than the one that was checked.
    let name = name.trim_matches([' ']).trim_end_matches(['.', ' ']);
    let stem = name.split('.').next().unwrap_or_default().trim_end();
    let numbered = |stem: &str| {
        let mut letters = stem.chars();
        let last = letters.next_back();
        let port = letters.as_str();
        (port.eq_ignore_ascii_case("COM") || port.eq_ignore_ascii_case("LPT"))
            && last.is_some_and(|last| last.is_ascii_digit() || "¹²³".contains(last))
    };
    if name.is_empty() {
        "file".to_owned()
    } else if DEVICES
        .iter()
        .any(|device| stem.eq_ignore_ascii_case(device))
        || numbered(stem)
    {
        format!("_{name}")
    } else {
        name.to_owned()
    }
}

/// Kinds of files that only show or play something when they are opened: documents, text,
/// pictures, sound, video and archives. No page, no macros and no source that its language runs.
const HARMLESS_ENDINGS: [&str; 79] = [
    "doc", "docx", "epub", "fig", "ics", "key", "numbers", "odg", "odp", "ods", "odt", "pages",
    "pdf", "ppt", "pptx", "rtf", "vcf", "xls", "xlsx", "eml", "msg", "csv", "json", "log",
    "markdown", "md", "toml", "tsv", "txt", "yaml", "yml", "ai", "avif", "bmp", "dng", "gif",
    "heic", "heif", "ico", "indd", "jpeg", "jpg", "png", "psd", "sketch", "tif", "tiff", "webp",
    "xd", "aac", "aiff", "flac", "m4a", "mp3", "oga", "ogg", "opus", "wav", "weba", "wma", "avi",
    "m4v", "mkv", "mov", "mp4", "mpeg", "mpg", "ogv", "webm", "wmv", "7z", "bz2", "gz", "rar",
    "tar", "tgz", "xz", "zip", "zst",
];

/// Whether a file may be handed to the program that opens its kind: only a kind known to be
/// harmless, or one without an ending, which the person then picks a program for. Whatever its
/// name says, never a program.
pub fn opens_outside(name: &str, head: &[u8]) -> bool {
    let kept = disk_name(name);
    let harmless = kept.rsplit_once('.').is_none_or(|(_, ending)| {
        HARMLESS_ENDINGS.contains(&ending.trim().to_ascii_lowercase().as_str())
    });
    harmless && !is_program(name, head)
}

/// The text in the bytes of a text file, whatever wrote it: UTF-8, UTF-16 with its mark, or else
/// one letter to a byte.
pub fn file_text(bytes: &[u8]) -> String {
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

#[cfg(test)]
mod tests;
