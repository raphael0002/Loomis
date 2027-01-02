use std::{
    fs,
    io::{Cursor, Write},
    path::{Path, PathBuf},
    time::Instant,
};

use domain::{CopySize, FileKind, Quality};
use image::{DynamicImage, ImageFormat, Rgb, RgbImage, Rgba, RgbaImage};
use protocol::FileCopy;

use super::{
    helper::{Answer, Job, Passage, WORDS, Words, copy_name},
    pictures::{has_place, is_drawing, trouble, with_profile},
    reader::{self, Trouble},
    store::{Room, free_space, hex, unhex},
    words::Kept,
    *,
};

/// A folder of its own for one test.
struct Dir(PathBuf);

impl Dir {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("loomis-files-{}", uuid::Uuid::now_v7()));
        fs::create_dir_all(dir.join("out")).unwrap();
        Self(dir)
    }

    fn file(&self, bytes: &[u8]) -> PathBuf {
        let path = self.0.join("in");
        fs::write(&path, bytes).unwrap();
        path
    }

    fn work(&self, kind: FileKind, bytes: &[u8], copies: &[FileCopy]) -> Result<Answer, Trouble> {
        self.work_at(kind, bytes, copies, Quality::High)
    }

    fn work_at(
        &self,
        kind: FileKind,
        bytes: &[u8],
        copies: &[FileCopy],
        quality: Quality,
    ) -> Result<Answer, Trouble> {
        reader::work(&Job {
            file: self.file(bytes),
            out: self.0.join("out"),
            kind,
            quality,
            copies: copies.to_vec(),
            words: true,
        })
    }

    fn made(&self, copy: FileCopy) -> Vec<u8> {
        fs::read(self.0.join("out").join(copy_name(copy, Quality::High))).unwrap()
    }

    fn passages(&self) -> Vec<Passage> {
        serde_json::from_slice(&fs::read(self.0.join("out").join(WORDS)).unwrap()).unwrap()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).ok();
    }
}

const fn copy(size: CopySize) -> FileCopy {
    FileCopy {
        size,
        square: false,
        page: None,
    }
}

const fn square(size: CopySize) -> FileCopy {
    FileCopy {
        size,
        square: true,
        page: None,
    }
}

fn encoded(image: &DynamicImage, format: ImageFormat) -> Vec<u8> {
    let mut bytes = Cursor::new(Vec::new());
    image.write_to(&mut bytes, format).unwrap();
    bytes.into_inner()
}

/// Something like a photo: no two neighbours alike.
fn photo(width: u32, height: u32) -> DynamicImage {
    let mut seed = 7_u32;
    RgbImage::from_fn(width, height, |x, y| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        let noise = u8::try_from(seed >> 28).unwrap();
        let shade = |n: u32| u8::try_from(n % 200).unwrap() + noise;
        Rgb([shade(x / 4), shade(y / 4), shade((x + y) / 8)])
    })
    .into()
}

fn drawing(width: u32, height: u32) -> DynamicImage {
    RgbImage::from_fn(width, height, |x, _| {
        if x < width / 2 {
            Rgb([200, 0, 0])
        } else {
            Rgb([0, 0, 200])
        }
    })
    .into()
}

/// A JPEG with camera data after its first marker.
fn with_exif(jpeg: &[u8], entries: &[(u16, u16, u32)]) -> Vec<u8> {
    let mut tiff = b"Exif\0\0MM\0*\0\0\0\x08".to_vec();
    tiff.extend(u16::try_from(entries.len()).unwrap().to_be_bytes());
    for &(tag, kind, value) in entries {
        tiff.extend(tag.to_be_bytes());
        tiff.extend(kind.to_be_bytes());
        tiff.extend(1_u32.to_be_bytes());
        tiff.extend(value.to_be_bytes());
    }
    tiff.extend([0; 4]);
    let mut file = jpeg[..2].to_vec();
    file.extend([0xff, 0xe1]);
    file.extend(u16::try_from(tiff.len() + 2).unwrap().to_be_bytes());
    file.extend(&tiff);
    file.extend(&jpeg[2..]);
    file
}

const TURNED_RIGHT: (u16, u16, u32) = (0x0112, 3, 6 << 16);
const PLACE: (u16, u16, u32) = (0x8825, 4, 0);

#[test]
fn a_photo_gets_smaller_copies_in_its_shape_and_a_square() {
    let dir = Dir::new();
    let bytes = encoded(&photo(1600, 1200), ImageFormat::Jpeg);
    let wanted = [
        copy(CopySize::Small),
        copy(CopySize::Screen),
        square(CopySize::Small),
        copy(CopySize::Large),
    ];
    let answer = dir.work(FileKind::Picture, &bytes, &wanted).unwrap();
    assert_eq!((answer.width, answer.height), (Some(1600), Some(1200)));
    assert!(!answer.located);
    let sizes = wanted.map(|copy| {
        let made = dir.made(copy);
        if made.is_empty() {
            return (0, 0);
        }
        assert_eq!(&made[12..15], b"VP8");
        let made = image::load_from_memory(&made).unwrap();
        (made.width(), made.height())
    });
    assert_eq!(&sizes[..3], &[(320, 240), (1280, 960), (320, 320)]);
    assert!(
        matches!(sizes[3], (0, 0) | (1600, 1200)),
        "never made larger: {sizes:?}"
    );
}

#[test]
fn a_photo_is_packed_with_loss_and_a_drawing_without() {
    let dir = Dir::new();
    dir.work(
        FileKind::Picture,
        &encoded(&photo(800, 600), ImageFormat::Jpeg),
        &[copy(CopySize::Small)],
    )
    .unwrap();
    assert_eq!(&dir.made(copy(CopySize::Small))[12..16], b"VP8 ");
    dir.work(
        FileKind::Picture,
        &encoded(&drawing(800, 600), ImageFormat::Bmp),
        &[copy(CopySize::Small)],
    )
    .unwrap();
    let made = dir.made(copy(CopySize::Small));
    assert_eq!(&made[12..16], b"VP8L");
    let made = image::load_from_memory(&made).unwrap().to_rgb8();
    assert_eq!(made.get_pixel(5, 5), &Rgb([200, 0, 0]), "to the last bit");
    assert!(is_drawing(&drawing(50, 50)) && !is_drawing(&photo(50, 50)));
}

#[test]
fn see_through_parts_stay_see_through() {
    let dir = Dir::new();
    let mut image = RgbaImage::from_pixel(700, 700, Rgba([10, 200, 10, 255]));
    for x in 0..350 {
        for y in 0..700 {
            image.put_pixel(x, y, Rgba([0, 0, 0, 0]));
        }
    }
    let bytes = encoded(&image.into(), ImageFormat::Png);
    dir.work(FileKind::Picture, &bytes, &[square(CopySize::Small)])
        .unwrap();
    let made = image::load_from_memory(&dir.made(square(CopySize::Small)))
        .unwrap()
        .to_rgba8();
    assert_eq!(made.get_pixel(10, 10)[3], 0);
    assert_eq!(made.get_pixel(300, 10), &Rgba([10, 200, 10, 255]));
}

#[test]
fn a_picture_that_is_small_already_is_shown_itself() {
    let dir = Dir::new();
    let bytes = encoded(&drawing(40, 40), ImageFormat::Png);
    dir.work(FileKind::Picture, &bytes, &[copy(CopySize::Screen)])
        .unwrap();
    let made = dir.made(copy(CopySize::Screen));
    assert!(made.len() < bytes.len(), "{} {}", made.len(), bytes.len());
}

#[test]
fn a_turned_photo_stands_upright_and_its_place_stays_out_of_the_copy() {
    let dir = Dir::new();
    let jpeg = encoded(&drawing(600, 300), ImageFormat::Jpeg);
    let bytes = with_exif(&jpeg, &[TURNED_RIGHT, PLACE]);
    let answer = dir
        .work(FileKind::Picture, &bytes, &[copy(CopySize::Small)])
        .unwrap();
    assert_eq!((answer.width, answer.height), (Some(300), Some(600)));
    assert!(answer.located);
    let made = dir.made(copy(CopySize::Small));
    assert!(!made.is_empty(), "the original would tell the place");
    assert!(!made.windows(4).any(|part| part == b"Exif"));
    let made = image::load_from_memory(&made).unwrap().to_rgb8();
    assert_eq!(made.dimensions(), (160, 320));
    // What was left is on top now.
    assert!(made.get_pixel(80, 20)[0] > 150 && made.get_pixel(80, 300)[2] > 150);
}

#[test]
fn a_place_is_found_in_either_byte_order_and_never_past_the_end() {
    let big = b"MM\0*\0\0\0\x08\0\x01\x88\x25\0\x04\0\0\0\x01\0\0\0\0";
    let little = b"II*\0\x08\0\0\0\x01\0\x25\x88\x04\0\x01\0\0\0\0\0\0\0";
    assert!(has_place(big) && has_place(little));
    assert!(!has_place(
        b"MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\0\0\0"
    ));
    for broken in [
        &b""[..],
        b"MM",
        b"MM\0*\xff\xff\xff\xff",
        b"II*\0\x08\0\0\0\xff\xff",
    ] {
        assert!(!has_place(broken));
    }
}

#[test]
fn a_colour_profile_travels_with_the_copy() {
    let pixels = drawing(20, 10);
    let made = webp::Encoder::from_rgb(pixels.as_bytes(), 20, 10).encode_lossless();
    let bytes = with_profile(&made, b"a profile", (20, 10), false);
    let size = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
    assert_eq!(usize::try_from(size).unwrap() + 8, bytes.len());
    let mut decoder = image::codecs::webp::WebPDecoder::new(Cursor::new(&bytes)).unwrap();
    let profile = image::ImageDecoder::icc_profile(&mut decoder).unwrap();
    assert_eq!(profile.as_deref(), Some(&b"a profile"[..]));
    let read = DynamicImage::from_decoder(decoder).unwrap();
    assert_eq!(read.to_rgb8(), pixels.to_rgb8());
}

#[test]
fn a_picture_that_would_fill_the_memory_is_not_opened() {
    let dir = Dir::new();
    // Says it is 60,000 by 60,000 and holds nothing.
    let mut bytes = encoded(&drawing(10, 10), ImageFormat::Bmp);
    bytes[18..22].copy_from_slice(&60_000_u32.to_le_bytes());
    bytes[22..26].copy_from_slice(&60_000_u32.to_le_bytes());
    let wanted = [copy(CopySize::Small)];
    assert!(dir.work(FileKind::Picture, &bytes, &wanted).is_err());
    let cut = encoded(&photo(300, 300), ImageFormat::Png);
    assert!(dir.work(FileKind::Picture, &cut[..500], &wanted).is_err());
    assert!(dir.work(FileKind::Picture, b"nothing", &wanted).is_err());
}

/// A PDF with one page for each text, 200 by 400 points, turned as `rotate` says.
fn pdf(pages: &[&str], rotate: u32) -> Vec<u8> {
    let kids: Vec<String> = (0..pages.len())
        .map(|n| format!("{} 0 R", 4 + n * 2))
        .collect();
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        format!(
            "<< /Type /Pages /Count {} /Kids [{}] >>",
            pages.len(),
            kids.join(" ")
        ),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
    ];
    for (n, text) in pages.iter().enumerate() {
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 400] /Rotate {rotate} \
             /Resources << /Font << /F1 3 0 R >> >> /Contents {} 0 R >>",
            5 + n * 2
        ));
        objects.push(format!(
            "<< /Length {} >>\nstream\n{text}\nendstream",
            text.len()
        ));
    }
    let mut file = b"%PDF-1.4\n".to_vec();
    let mut places = Vec::new();
    for (n, object) in objects.iter().enumerate() {
        places.push(file.len());
        write!(file, "{} 0 obj\n{object}\nendobj\n", n + 1).unwrap();
    }
    let table = file.len();
    write!(file, "xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).unwrap();
    for place in places {
        writeln!(file, "{place:010} 00000 n ").unwrap();
    }
    write!(
        file,
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{table}\n%%EOF",
        objects.len() + 1
    )
    .unwrap();
    file
}

#[test]
fn the_pages_of_a_pdf_are_drawn_and_read() {
    let dir = Dir::new();
    let first = "BT /F1 12 Tf 20 350 Td (Offer for the bridge) Tj 0 -20 Td (Second line) Tj ET \
                 1 0 0 rg 0 0 200 100 re f";
    let second = "BT /F1 12 Tf 20 350 Td [(Wo) 20 (rd) -600 (gap)] TJ ET";
    let page = |page, square| FileCopy {
        size: CopySize::Small,
        square,
        page: Some(page),
    };
    let wanted = [page(1, false), page(2, true)];
    let answer = dir
        .work(FileKind::Pdf, &pdf(&[first, second], 0), &wanted)
        .unwrap();
    assert_eq!(answer.pages, Some(2));
    assert_eq!((answer.width, answer.height), (Some(200), Some(400)));
    assert_eq!(answer.words, Some(Words::All));
    let read: Vec<(i32, String)> = dir
        .passages()
        .into_iter()
        .map(|passage| (passage.page, passage.text))
        .collect();
    assert_eq!(
        read,
        [
            (1, "Offer for the bridge\nSecond line".to_owned()),
            (2, "Word gap".to_owned())
        ]
    );
    let made = image::load_from_memory(&dir.made(wanted[0]))
        .unwrap()
        .to_rgb8();
    assert_eq!(made.dimensions(), (160, 320));
    assert_eq!(made.get_pixel(80, 300), &Rgb([255, 0, 0]));
    assert_eq!(made.get_pixel(150, 200), &Rgb([255, 255, 255]));
    let made = image::load_from_memory(&dir.made(wanted[1])).unwrap();
    assert_eq!((made.width(), made.height()), (320, 320));
}

#[test]
fn a_pdf_page_that_lies_on_its_side_is_turned() {
    let dir = Dir::new();
    let wanted = [FileCopy {
        size: CopySize::Small,
        square: false,
        page: Some(1),
    }];
    let answer = dir
        .work(FileKind::Pdf, &pdf(&["0 0 10 10 re f"], 90), &wanted)
        .unwrap();
    assert_eq!((answer.width, answer.height), (Some(400), Some(200)));
    assert_eq!(answer.words, Some(Words::Empty), "nothing to search");
    let missing = [FileCopy {
        page: Some(2),
        ..wanted[0]
    }];
    assert!(dir.work(FileKind::Pdf, &pdf(&["f"], 0), &missing).is_err());
    assert!(dir.work(FileKind::Pdf, b"%PDF-1.7 broken", &[]).is_err());
}

/// An office file with these parts.
fn office(parts: &[(&str, &str)]) -> Vec<u8> {
    let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, text) in parts {
        archive
            .start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        archive.write_all(text.as_bytes()).unwrap();
    }
    archive.finish().unwrap().into_inner()
}

fn texts(kind: FileKind, bytes: &[u8]) -> Vec<(i32, String)> {
    let dir = Dir::new();
    let answer = dir.work(kind, bytes, &[]).unwrap();
    assert_eq!(answer.words, Some(Words::All));
    dir.passages()
        .into_iter()
        .map(|passage| (passage.page, passage.text))
        .collect()
}

#[test]
fn words_are_read_from_office_files() {
    let word = office(&[(
        "word/document.xml",
        "<?xml version=\"1.0\"?><w:document xmlns:w=\"w\"><w:body><w:p><w:r><w:t>Tom &amp; </w:t></w:r>\
         <w:r><w:t>J&#233;r&#xF4;me</w:t><w:tab/><w:t>5</w:t></w:r></w:p><w:p><w:r><w:instrText>PAGE</w:instrText>\
         <w:t>Next</w:t></w:r></w:p></w:body></w:document>",
    )]);
    assert_eq!(
        texts(FileKind::Word, &word),
        [(1, "Tom & J\u{e9}r\u{f4}me 5\nNext".to_owned())]
    );
    let excel = office(&[
        (
            "xl/sharedStrings.xml",
            "<sst><si><t>Item</t></si><si><r><t>Ce</t></r><r><t>ment</t></r></si></sst>",
        ),
        (
            "xl/worksheets/sheet10.xml",
            "<worksheet><sheetData><row><c><v>10</v></c></row></sheetData></worksheet>",
        ),
        (
            "xl/worksheets/sheet2.xml",
            "<worksheet><sheetData><row><c t=\"s\"><v>1</v></c><c><v>42.5</v></c></row>\
             <row><c t=\"inlineStr\"><is><t>here</t></is></c><c t=\"s\"><v>99</v></c></row></sheetData></worksheet>",
        ),
    ]);
    assert_eq!(
        texts(FileKind::Excel, &excel),
        [(1, "Cement 42.5 \nhere".to_owned()), (2, "10".to_owned())],
        "sheets in the order of their numbers"
    );
    let slide = |text: &str| format!("<p:sld><a:p><a:r><a:t>{text}</a:t></a:r></a:p></p:sld>");
    let talk = office(&[
        ("ppt/slides/slide1.xml", &slide("Hello")),
        ("ppt/slides/slide2.xml", &slide("")),
        ("ppt/slides/slide3.xml", &slide("Bye")),
    ]);
    assert_eq!(
        texts(FileKind::PowerPoint, &talk),
        [(1, "Hello".to_owned()), (3, "Bye".to_owned())]
    );
}

#[test]
fn a_broken_document_has_no_words_and_stops_nothing() {
    let dir = Dir::new();
    let not_xml = office(&[("word/document.xml", "<w:p><w:t>a</w:p>")]);
    let empty = office(&[("other.xml", "")]);
    for bytes in [&not_xml[..], &empty, b"PK\x03\x04 broken"] {
        let answer = dir.work(FileKind::Word, bytes, &[]).unwrap();
        assert_eq!(answer.words, Some(Words::Unreadable));
    }
}

#[test]
fn only_so_much_text_is_kept_and_no_word_is_torn() {
    let dir = Dir::new();
    let long = "words and ".repeat(600_000);
    let answer = dir.work(FileKind::Text, long.as_bytes(), &[]).unwrap();
    assert_eq!(answer.words, Some(Words::Cut));
    let passages = dir.passages();
    let all: usize = passages.iter().map(|passage| passage.text.len()).sum();
    assert!(all <= domain::FILE_TEXT_MAX_BYTES && all > domain::FILE_TEXT_MAX_BYTES - 100);
    assert!(
        passages
            .iter()
            .all(|passage| passage.text.len() <= 64 * 1024)
    );
    let whole = |passage: &Passage| passage.text.trim().starts_with(['w', 'a']);
    assert!(passages.iter().all(whole));
    assert!(
        passages
            .iter()
            .zip(0..)
            .all(|(passage, part)| passage.part == part)
    );

    // An archive that unpacks to far more than it is.
    let bomb = format!("<w:t>{}</w:t>", "aaaaaaaa ".repeat(2_000_000));
    let answer = dir
        .work(
            FileKind::Word,
            &office(&[("word/document.xml", &bomb)]),
            &[],
        )
        .unwrap();
    assert_eq!(answer.words, Some(Words::Cut));

    let mut kept = Kept::default();
    kept.page(&"\u{e9}".repeat(40_000));
    kept.page("a\0b");
    assert_eq!(
        kept.passages.len(),
        3,
        "a word longer than a part is cut between letters"
    );
    assert_eq!(kept.passages[2].text, "ab");
}

#[test]
fn a_range_is_what_was_asked_for_or_the_whole_file() {
    for (header, expected) in [
        ("bytes=0-0", Part::Range(0, 1)),
        ("bytes=2-", Part::Range(2, 10)),
        ("bytes=2-99", Part::Range(2, 10)),
        ("bytes=-3", Part::Range(7, 10)),
        ("bytes=-99", Part::Range(0, 10)),
        ("bytes=10-", Part::Outside),
        ("bytes=-0", Part::Outside),
        ("bytes=5-2", Part::Whole),
        ("bytes=0-1,4-5", Part::Whole),
        ("lines=0-1", Part::Whole),
        ("bytes=a-b", Part::Whole),
        ("bytes=-", Part::Whole),
    ] {
        assert_eq!(part(header, 10), expected, "{header}");
    }
    assert_eq!(part("bytes=0-", 0), Part::Outside);
}

#[test]
fn free_space_is_read_whatever_the_names_hold() {
    let answer = "Filesystem     1024-blocks    Used Available Capacity Mounted on\n\
                  /dev/my disk       1000     400       500      45% /srv/the files\n";
    let expected = Room {
        free: 500 * 1024,
        total: 1000 * 1024,
    };
    assert_eq!(free_space(answer), Some(expected));
    assert_eq!(free_space("df: no such file"), None);
    assert_eq!(free_space("a\n45% x"), None);
}

#[test]
fn names_on_the_disk_are_only_our_own() {
    let sha = std::array::from_fn(|n| u8::try_from(n * 8 % 256).unwrap());
    let name = hex(&sha);
    assert_eq!(name.len(), 64);
    assert_eq!(unhex(&name), Some(sha));
    for wrong in ["", "..", &name[1..], &name.to_uppercase(), &"é".repeat(32)] {
        assert_eq!(unhex(wrong), None, "{wrong}");
    }
    let mut page = square(CopySize::Large);
    assert_eq!(copy_name(page, Quality::High), "2560s-high.webp");
    page.page = Some(12);
    assert_eq!(
        copy_name(page, Quality::Lossless),
        "p12-2560s-lossless.webp"
    );
    assert!(
        Path::new(&copy_name(page, Quality::High))
            .extension()
            .is_some()
    );
}

/// A server with `store`, a workspace, and its owner signed in with the token `ada`.
async fn served(
    pool: &sqlx::PgPool,
    store: &FileStore,
) -> (
    std::net::SocketAddr,
    WorkspaceId,
    tokio::task::JoinHandle<std::io::Result<()>>,
) {
    use sha2::Digest;

    let (workspace, ada) = crate::bootstrap(pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let hash = |token: &str| sha2::Sha256::digest(token).to_vec();
    sqlx::query(
        "INSERT INTO sessions (id, user_id, access_hash, refresh_hash, access_expires_at, \
             refresh_expires_at) \
         VALUES ($1, $2, $3, $4, now() + interval '1 hour', now() + interval '1 day')",
    )
    .bind(uuid::Uuid::now_v7())
    .bind(ada.as_uuid())
    .bind(hash("ada"))
    .bind(hash("again"))
    .execute(pool)
    .await
    .unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let running = tokio::spawn(crate::serve_with_files(
        listener,
        pool.clone(),
        None,
        None,
        None,
        store.clone(),
        std::future::pending(),
    ));
    (address, workspace, running)
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_full_disk_takes_no_uploads(pool: sqlx::PgPool) {
    use std::time::Instant;

    let dir = Dir::new();
    let store = FileStore::open(&pool, Some(dir.0.clone()), "unused".into())
        .await
        .unwrap();
    let free = |free| {
        let known = Instant::now() + Duration::from_secs(600);
        *store.folder.as_ref().unwrap().room.lock().unwrap() =
            Some((known, Some(Room { free, total: 1_000 })));
    };
    let (address, workspace, running) = served(&pool, &store).await;
    let upload = async || {
        let (id, nowhere) = (uuid::Uuid::now_v7(), uuid::Uuid::now_v7());
        reqwest::Client::new()
            .post(format!(
                "http://{address}/attachments?workspace={workspace}&id={id}&project={nowhere}&name=a"
            ))
            .bearer_auth("ada")
            .body("five!")
            .send()
            .await
            .unwrap()
            .status()
    };
    free(104);
    assert_eq!(upload().await, StatusCode::INSUFFICIENT_STORAGE);
    free(105);
    assert_eq!(
        upload().await,
        StatusCode::NOT_FOUND,
        "there is room, but no such project"
    );
    running.abort();
}

#[test]
fn trouble_with_the_disk_is_not_the_files_fault() {
    let dir = Dir::new();
    let job = |file: PathBuf, out: PathBuf, kind| Job {
        file,
        out,
        kind,
        quality: Quality::High,
        copies: Vec::new(),
        words: true,
    };
    let disk = |job: &Job| matches!(reader::work(job), Err(Trouble::Disk(_)));
    for kind in [
        FileKind::Picture,
        FileKind::Pdf,
        FileKind::Text,
        FileKind::Word,
    ] {
        assert!(
            disk(&job(dir.0.join("lost"), dir.0.clone(), kind)),
            "{kind:?}"
        );
    }
    let text = dir.0.join("a.txt");
    std::fs::write(&text, "words").unwrap();
    assert!(disk(&job(text, dir.0.join("nowhere"), FileKind::Text)));
}

#[sqlx::test(migrations = "../../migrations")]
async fn whoever_waited_does_not_repeat_what_was_just_refused(pool: sqlx::PgPool) {
    let dir = Dir::new();
    // There is no such helper, so running it would be answered with 500.
    let store = FileStore::open(&pool, Some(dir.0.clone()), dir.0.join("none"))
        .await
        .unwrap();
    // However full the disk of this computer is.
    let known = Instant::now() + Duration::from_secs(600);
    let room = Room {
        free: 900,
        total: 1_000,
    };
    *store.folder.as_ref().unwrap().room.lock().unwrap() = Some((known, Some(room)));
    let (address, workspace, running) = served(&pool, &store).await;
    let (project, id) = (uuid::Uuid::now_v7(), uuid::Uuid::now_v7());
    let content: Sha = [7; 32];
    let mut tx = db::begin_files(&pool, workspace).await.unwrap();
    for sql in [
        "INSERT INTO projects (id, workspace_id, key, name, color) \
         VALUES ($1, $2, 'WEB', 'Web', '#112233') RETURNING $3::uuid, $4::bytea",
        "INSERT INTO file_contents (workspace_id, sha256, size, kind, picture, words, pages) \
         SELECT $2, $4, 5, 'pdf', 'ready', 'none', 1 WHERE $1 <> $3",
        "INSERT INTO attachments (id, workspace_id, project_id, filename, size, mime, \
             uploader_id, content) \
         SELECT $3, $2, $1, 'a.pdf', 5, 'application/pdf', user_id, $4 FROM memberships",
    ] {
        sqlx::query(sql)
            .bind(project)
            .bind(workspace.as_uuid())
            .bind(id)
            .bind(&content[..])
            .execute(&mut *tx)
            .await
            .unwrap();
    }
    tx.commit().await.unwrap();

    let folder = store.folder.as_ref().unwrap();
    let turn = folder.helper.turn().await.unwrap();
    let asked = tokio::spawn(
        reqwest::Client::new()
            .get(format!(
                "http://{address}/attachments/{id}/copy?workspace={workspace}&size=small"
            ))
            .bearer_auth("ada")
            .send(),
    );
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(!asked.is_finished(), "it waits for its turn");
    let wanted = FileCopy {
        size: CopySize::Small,
        square: false,
        page: Some(1),
    };
    let copy = folder
        .copies(workspace, &content)
        .join(copy_name(wanted, Quality::High));
    store::mark(&copy.with_extension("none")).await.unwrap();
    drop(turn);
    let answer = asked.await.unwrap().unwrap();
    assert_eq!(answer.status(), StatusCode::UNSUPPORTED_MEDIA_TYPE);
    running.abort();
}

#[test]
fn a_workbook_with_more_texts_than_are_read_is_cut() {
    let long = "word ".repeat(domain::FILE_TEXT_MAX_BYTES / 5 + 1);
    let shared =
        format!("<sst><si><t>first</t></si><si><t>{long}</t></si><si><t>last</t></si></sst>");
    let excel = office(&[
        ("xl/sharedStrings.xml", &shared),
        (
            "xl/worksheets/sheet1.xml",
            "<worksheet><sheetData><row><c t=\"s\"><v>0</v></c><c t=\"s\"><v>2</v></c></row>\
             </sheetData></worksheet>",
        ),
    ]);
    let dir = Dir::new();
    let answer = dir.work(FileKind::Excel, &excel, &[]).unwrap();
    assert_eq!(answer.words, Some(Words::Cut), "the last text is not there");
    assert_eq!(dir.passages()[0].text, "first");
}

#[test]
fn a_disk_that_fails_is_not_a_bad_picture() {
    use image::ImageError::IoError;
    use std::io::{Error, ErrorKind};

    let disk = trouble(IoError(Error::from_raw_os_error(5)));
    assert!(matches!(disk, Trouble::Disk(_)));
    let short = trouble(IoError(Error::from(ErrorKind::UnexpectedEof)));
    assert!(matches!(short, Trouble::Unreadable));
}

#[cfg(unix)]
#[test]
fn a_helper_that_was_told_to_stop_says_nothing_about_the_file() {
    use std::os::unix::process::ExitStatusExt;

    let ended = std::process::ExitStatus::from_raw;
    assert!(super::helper::told_to_stop(ended(15)));
    assert!(super::helper::told_to_stop(ended(2)));
    // Out of memory, a crash, and an ordinary end.
    for other in [9, 6, 11, 1 << 8] {
        assert!(!super::helper::told_to_stop(ended(other)));
    }
}

#[tokio::test]
async fn pages_that_cannot_be_shown_are_counted_for_a_day() {
    let dir = Dir::new();
    let place = dir.0.join("copies").join("p1-256-high.webp");
    assert_eq!(store::refusals(&place).await, 0);
    for page in 1..=3 {
        let refused = place.with_file_name(format!("p{page}-256-high.none"));
        store::mark(&refused).await.unwrap();
    }
    store::mark(&place).await.unwrap();
    assert_eq!(store::refusals(&place).await, 3);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_question_never_asks_for_everything(pool: sqlx::PgPool) {
    let (workspace, _) = crate::bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let mut tx = db::begin_read(&pool, workspace).await.unwrap();
    for (typed, wanted) in [
        ("the -zz ", "'the' & !'zz'"),
        ("-zz the ", "!'zz' & 'the'"),
        (
            "payment -late ",
            "'payment' & !'late' | 'payment' & !'late'",
        ),
        ("pay", "'pay':* | 'pay'"),
    ] {
        assert_eq!(
            search::question(&mut tx, typed).await.unwrap().as_deref(),
            Some(wanted),
            "{typed}"
        );
    }
    let time: String = sqlx::query_scalar("SHOW statement_timeout")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert_eq!(time, search::SEARCH_TIME);
}

#[test]
fn a_moving_picture_is_never_its_own_copy() {
    // One plain colour: nothing made from it is smaller.
    let tiny = DynamicImage::ImageRgba8(RgbaImage::from_pixel(1, 1, Rgba([1, 2, 3, 255])));
    for format in [ImageFormat::Gif, ImageFormat::WebP] {
        let dir = Dir::new();
        let bytes = encoded(&tiny, format);
        dir.work(FileKind::Picture, &bytes, &[copy(CopySize::Small)])
            .unwrap();
        assert!(!dir.made(copy(CopySize::Small)).is_empty(), "{format:?}");
    }
}
