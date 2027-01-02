use super::*;

const MB: i64 = 1024 * 1024;

fn kind(name: &str, head: &[u8]) -> (FileKind, String) {
    let found = file_type(name, head, Some("application/x-claimed"));
    (found.kind, found.mime)
}

#[test]
fn the_kind_comes_from_the_content_not_the_name() {
    let mp4 = b"\0\0\0\x20ftypisom\0\0\x02\0";
    let heic = b"\0\0\0\x18ftypheic\0\0\0\0";
    let cases: [(&str, &[u8], FileKind, &str); 18] = [
        (
            "a.txt",
            b"\x89PNG\r\n\x1a\n rest",
            FileKind::Picture,
            "image/png",
        ),
        (
            "a.pdf",
            b"\xff\xd8\xff\xe0\0\x10JFIF",
            FileKind::Picture,
            "image/jpeg",
        ),
        ("a", b"GIF89a\x01\0", FileKind::Picture, "image/gif"),
        (
            "a",
            b"RIFF\x10\0\0\0WEBPVP8 ",
            FileKind::Picture,
            "image/webp",
        ),
        (
            "a",
            b"BM\x10\0\0\0\0\0\0\0\x36\0\0\0",
            FileKind::Picture,
            "image/bmp",
        ),
        ("a", b"II*\0\x08\0\0\0", FileKind::Picture, "image/tiff"),
        ("a", b"MM\0*\0\0\0\x08", FileKind::Picture, "image/tiff"),
        ("a.jpg", heic, FileKind::Picture, "image/heic"),
        ("a.png", b"%PDF-1.7\n", FileKind::Pdf, "application/pdf"),
        ("a", mp4, FileKind::Video, "video/mp4"),
        (
            "a",
            b"\x1a\x45\xdf\xa3\x01\0",
            FileKind::Video,
            "video/webm",
        ),
        ("a", b"RIFF\x10\0\0\0WAVEfmt ", FileKind::Sound, "audio/wav"),
        ("a", b"ID3\x04\0\0\0", FileKind::Sound, "audio/mpeg"),
        ("a", b"OggS\0\x02", FileKind::Sound, "audio/ogg"),
        ("a", b"fLaC\0\0\0\x22", FileKind::Sound, "audio/flac"),
        ("a.md", b"# Title\n", FileKind::Text, "text/markdown"),
        ("a.png", b"just words", FileKind::Text, "text/plain"),
        ("a.csv", b"a;b\n1;2\n", FileKind::Text, "text/csv"),
    ];
    for (name, head, expected, mime) in cases {
        assert_eq!(
            kind(name, head),
            (expected, mime.to_owned()),
            "{name} {mime}"
        );
    }
}

#[test]
fn office_files_are_known_by_the_archive_and_the_ending_together() {
    let zip = b"PK\x03\x04\x14\0\x06\0";
    assert_eq!(kind("offer.DOCX", zip).0, FileKind::Word);
    assert_eq!(kind("plan.xlsx", zip).0, FileKind::Excel);
    assert_eq!(kind("talk.pptx", zip).0, FileKind::PowerPoint);
    assert_eq!(kind("all.zip", zip).0, FileKind::Other);
    assert_eq!(kind("offer.docx", b"\0\x01\x02").0, FileKind::Other);
}

#[test]
fn scripts_in_pictures_and_pages_stay_text() {
    let svg = b"<svg xmlns=\"http://www.w3.org/2000/svg\"><script/></svg>";
    assert_eq!(kind("a.svg", svg), (FileKind::Text, "image/svg+xml".into()));
    assert_eq!(kind("a.png", svg), (FileKind::Text, "text/plain".into()));
    let page = b"<!doctype html><script></script>";
    assert_eq!(kind("a.html", page), (FileKind::Text, "text/html".into()));
}

#[test]
fn a_claimed_type_stands_only_where_the_content_does_not_say() {
    let claims = |name, head: &[u8], claimed| file_type(name, head, Some(claimed)).mime;
    assert_eq!(
        claims("a.json", b"{}", "application/json"),
        "application/json"
    );
    assert_eq!(claims("a.bin", b"\0\x01", "x/y"), "x/y");
    assert_eq!(
        claims("a.bin", b"\0\x01", "image/png"),
        "application/octet-stream"
    );
    assert_eq!(
        claims("a.bin", b"\0\x01", "text/html"),
        "application/octet-stream"
    );
    assert_eq!(claims("a.txt", b"hello", "image/png"), "text/plain");
}

#[test]
fn text_is_text_in_other_encodings_and_when_cut_inside_a_letter() {
    assert_eq!(kind("a.txt", b"\xff\xfeh\0i\0").0, FileKind::Text);
    assert_eq!(
        kind("a.csv", b"M\xfcller;1").0,
        FileKind::Text,
        "Latin-1 by its ending"
    );
    assert_eq!(kind("a.bin", b"M\xfcller;1").0, FileKind::Other);
    let mut head = vec![b'a'; FILE_HEAD - 1];
    head.push(0xc3);
    assert_eq!(kind("a", &head).0, FileKind::Text);
    assert_eq!(kind("empty", b"").0, FileKind::Text);
}

#[test]
fn which_kinds_have_copies_and_text() {
    assert!(has_copies(FileKind::Picture, "image/png"));
    assert!(!has_copies(FileKind::Picture, "image/heic"));
    assert!(!has_copies(FileKind::Picture, "image/avif"));
    assert!(has_copies(FileKind::Pdf, "application/pdf"));
    assert!(!has_copies(FileKind::Text, "image/svg+xml"));
    for kind in [
        FileKind::Pdf,
        FileKind::Text,
        FileKind::Word,
        FileKind::Excel,
        FileKind::PowerPoint,
    ] {
        assert!(has_words(kind), "{kind:?}");
    }
    assert!(!has_words(FileKind::Picture) && !has_words(FileKind::Video));
}

#[test]
fn a_file_is_refused_for_what_it_is_and_for_want_of_room() {
    let rules = FileRules {
        max_bytes: Some(10 * MB),
        kinds: Some(vec![FileKind::Picture]),
        space_bytes: Some(100 * MB),
        ..FileRules::default()
    };
    let used = |space, hour| FileUse { space, hour };
    let largest = FILE_MAX_BYTES;
    let check = |kind, size, now| may_store(&rules, largest, kind, size, now);
    assert_eq!(check(FileKind::Picture, 10 * MB, used(0, 0)), Ok(()));
    assert_eq!(
        check(FileKind::Picture, 10 * MB + 1, used(0, 0)),
        Err(FileRefusal::TooLarge)
    );
    assert_eq!(check(FileKind::Pdf, 1, used(0, 0)), Err(FileRefusal::Kind));
    assert_eq!(check(FileKind::Picture, MB, used(99 * MB, 0)), Ok(()));
    assert_eq!(
        check(FileKind::Picture, MB + 1, used(99 * MB, 0)),
        Err(FileRefusal::Space)
    );
    let person = used(0, PERSON_HOUR_BYTES - MB);
    assert_eq!(check(FileKind::Picture, MB, person), Ok(()));
    assert_eq!(
        check(FileKind::Picture, MB + 1, person),
        Err(FileRefusal::Hour)
    );
    let open = FileRules::default();
    assert_eq!(
        may_store(&open, largest, FileKind::Other, largest, used(i64::MAX, 0)),
        Ok(())
    );
    assert_eq!(
        open.largest(5 * MB),
        5 * MB,
        "a server's own limit is never passed"
    );
    assert_eq!(rules.largest(largest), 10 * MB);
}

#[test]
fn a_tenth_of_the_disk_stays_free() {
    assert!(disk_has_room(200, 1000, 100));
    assert!(!disk_has_room(200, 1000, 101));
    assert!(!disk_has_room(50, 1000, 0));
    assert!(disk_has_room(u64::MAX, u64::MAX, 0));
}

#[test]
fn rules_are_checked() {
    let good = FileRules::default();
    assert!(good.check().is_ok());
    assert_eq!((good.quality, good.trash_days), (Quality::High, 30));
    let bad = [
        FileRules {
            max_bytes: Some(MB - 1),
            ..FileRules::default()
        },
        FileRules {
            max_bytes: Some(FILE_MAX_BYTES + 1),
            ..FileRules::default()
        },
        FileRules {
            trash_days: 0,
            ..FileRules::default()
        },
        FileRules {
            trash_days: 366,
            ..FileRules::default()
        },
        FileRules {
            space_bytes: Some(0),
            ..FileRules::default()
        },
        FileRules {
            kinds: Some(Vec::new()),
            ..FileRules::default()
        },
    ];
    for rules in bad {
        assert!(rules.check().is_err(), "{rules:?}");
    }
}

#[test]
fn copies_have_three_sizes_and_a_square() {
    let pixels = [CopySize::Small, CopySize::Screen, CopySize::Large].map(CopySize::pixels);
    assert_eq!(pixels, [320, 1280, 2560]);
    assert_eq!(copy_size(4000, 3000, CopySize::Screen), (1280, 960));
    assert_eq!(
        copy_size(100, 50, CopySize::Small),
        (100, 50),
        "never made larger"
    );
    assert_eq!(
        copy_size(50_000, 10, CopySize::Small),
        (320, 1),
        "never nothing"
    );
    assert_eq!(square_of(400, 300, false), (50, 0, 300));
    assert_eq!(square_of(300, 400, false), (0, 50, 300));
    assert_eq!(
        square_of(300, 400, true),
        (0, 0, 300),
        "a page shows its top"
    );
}

#[test]
fn names_on_the_wire_round_trip() {
    for kind in FileKind::ALL {
        assert_eq!(FileKind::parse(kind.name()), Some(kind));
    }
    for quality in [Quality::Balanced, Quality::High, Quality::Lossless] {
        assert_eq!(Quality::parse(quality.name()), Some(quality));
    }
    assert_eq!(FileKind::parse("unknown"), None);
}

#[test]
fn a_new_name_keeps_the_ending_and_makes_no_program() {
    let cases = [
        ("brief.pdf", "Brief 2027", Ok("Brief 2027.pdf")),
        ("brief.pdf", "Brief 2027.pdf", Ok("Brief 2027.pdf")),
        ("brief.pdf", " v1.2 of it ", Ok("v1.2 of it.pdf")),
        ("notes.txt", "notes.md", Ok("notes.md")),
        ("README", "LIESMICH", Ok("LIESMICH")),
        (".env", "settings", Ok("settings")),
        ("brief.pdf", "brief.", Ok("brief.pdf")),
        ("brief.pdf", "", Err(())),
        ("brief.pdf", "  ", Err(())),
        ("brief.pdf", "..", Err(())),
        ("brief.pdf", "a/b", Err(())),
        ("brief.pdf", "..\\b.pdf", Err(())),
        ("brief.pdf", "a\"b", Err(())),
        ("brief.pdf", "brief.exe", Err(())),
        ("setup.exe", "setup", Err(())),
        ("Budget.xlsx", "Budget v1.2", Ok("Budget v1.2.xlsx")),
        ("Budget v1.2", "Budget v1.3", Ok("Budget v1.3")),
    ];
    for (old, typed, expected) in cases {
        let made = file_rename(old, typed);
        assert_eq!(
            made.as_deref().map_err(|_| ()),
            expected,
            "{old} as {typed:?}"
        );
    }
    let long = "x".repeat(200);
    assert!(
        file_rename("a.pdf", &long).is_err(),
        "the ending is not cut off"
    );
}

#[test]
fn a_name_on_the_disk_is_only_ever_a_name() {
    let cases = [
        ("brief.pdf", "brief.pdf"),
        ("..\\..\\x.txt", "x.txt"),
        ("/etc/passwd", "passwd"),
        ("C:\\Windows\\win.ini", "win.ini"),
        ("a.txt:hidden.txt", "a.txt_hidden.txt"),
        ("what? <really>|*.txt", "what_ _really___.txt"),
        ("CON", "_CON"),
        ("nul.txt", "_nul.txt"),
        ("com1.log", "_com1.log"),
        ("LPT\u{b2}.log", "_LPT\u{b2}.log"),
        ("console.log", "console.log"),
        ("com10.log", "com10.log"),
        ("trailing. . ", "trailing"),
        ("...", "file"),
        ("", "file"),
        ("invoice\u{202e}fdp.txt", "invoicefdp.txt"),
        ("Übersicht 🎉.pdf", "Übersicht 🎉.pdf"),
    ];
    for (name, expected) in cases {
        assert_eq!(disk_name(name), expected, "{name:?}");
    }
}

#[test]
fn no_program_and_no_page_is_handed_to_another_program() {
    for name in [
        "a.pdf",
        "a.docx",
        "video.mp4",
        "photo.heic",
        "notes.txt",
        "none",
    ] {
        assert!(opens_outside(name, b"some words"), "{name}");
    }
    for name in [
        "a.exe",
        "a.EXE. ",
        "a.txt:b.exe",
        "a.lnk",
        "a.js",
        "a.html",
        "a.HTM",
        "a.svg",
        "a.mhtml",
        "report.py",
        "report.PYW",
        "a.terminal",
        "a.jnlp",
    ] {
        assert!(!opens_outside(name, b"some words"), "{name}");
    }
    assert!(
        !opens_outside("a.pdf", b"MZ\x90\0\x03"),
        "a program by its content"
    );
    assert!(!opens_outside("a.txt", b"#!/bin/sh\n"));
}

#[test]
fn only_kinds_known_to_be_harmless_are_handed_to_another_program() {
    for name in [
        "Plan.PDF", "a.xlsx", "a.odt", "a.key", "a.mov", "a.m4a", "a.png", "a.zip", "a.csv",
        "a.psd",
    ] {
        assert!(opens_outside(name, b"some words"), "{name}");
    }
    for name in [
        "a.wsb",
        "a.rdp",
        "a.library-ms",
        "a.search-ms",
        "a.settingcontent-ms",
        "a.appinstaller",
        "a.theme",
        "a.iqy",
        "a.slk",
        "a.xll",
        "a.diagcab",
        "a.iso",
        "a.img",
        "a.vhdx",
        "a.inetloc",
        "a.fileloc",
        "a.webloc",
        "a.mobileconfig",
        "a.workflow",
        "a.xml",
        "a.docm",
        ".webloc",
        "a.wsb\u{200e}",
        "a.a kind nobody has heard of",
    ] {
        assert!(!opens_outside(name, b"some words"), "{name}");
    }
}

#[test]
fn text_is_read_whatever_wrote_it() {
    assert_eq!(file_text(b"\xef\xbb\xbfhi"), "hi");
    assert_eq!(file_text(b"\xff\xfeh\0\xe9\0"), "h\u{e9}");
    assert_eq!(file_text(b"\xfe\xff\0h\0\xe9"), "h\u{e9}");
    assert_eq!(file_text(b"M\xfcller"), "M\u{fc}ller");
    assert_eq!(file_text("Müller".as_bytes()), "M\u{fc}ller");
    assert_eq!(file_text(b"caf\xc3"), "caf\u{fffd}");
}

#[test]
fn a_stored_type_says_the_kind() {
    let cases = [
        ("image/png", FileKind::Picture),
        ("image/heic", FileKind::Picture),
        ("image/svg+xml", FileKind::Text),
        ("application/pdf", FileKind::Pdf),
        ("text/html", FileKind::Text),
        ("application/json", FileKind::Text),
        ("application/msword", FileKind::Word),
        ("application/vnd.ms-excel", FileKind::Excel),
        ("video/mp4", FileKind::Video),
        ("audio/ogg", FileKind::Sound),
        ("application/zip", FileKind::Other),
        ("application/octet-stream", FileKind::Other),
        ("", FileKind::Other),
    ];
    for (mime, kind) in cases {
        assert_eq!(FileKind::of_type(mime), kind, "{mime}");
    }
    for ending in ["docx", "xlsx", "pptx"] {
        let found = file_type(&format!("a.{ending}"), b"PK\x03\x04", None);
        assert_eq!(FileKind::of_type(&found.mime), found.kind, "{ending}");
    }
}

#[test]
fn a_name_on_the_disk_is_short_enough_for_every_disk() {
    for name in [
        format!("{}.docx", "\u{1f600}".repeat(195)),
        format!("{}.docx", "क".repeat(195)),
        format!("{}.docx", "x".repeat(195)),
        "x".repeat(200),
        format!("a.{}", "x".repeat(198)),
    ] {
        let made = disk_name(&name);
        assert!(
            made.encode_utf16().count() <= 120 && made.len() <= 240,
            "{made}"
        );
        let ending = |name: &str| name.rsplit_once(".docx").is_some();
        assert_eq!(ending(&made), ending(&name));
        assert!(made.len() > 100, "{made}");
    }
}

#[test]
fn a_taken_file_name_gets_a_number_before_its_ending() {
    let taken = |name: &str| ["home.png", "home (2).png", ".env", "Notes"].contains(&name);
    assert_eq!(free_file_name("new.png", taken), "new.png");
    assert_eq!(free_file_name("home.png", taken), "home (3).png");
    assert_eq!(free_file_name("Notes", taken), "Notes (2)");
    assert_eq!(free_file_name(".env", taken), ".env (2)");
    let long = format!("{}.png", "x".repeat(196));
    let next = free_file_name(&long, |name| name == long);
    assert!(next.ends_with("x (2).png"));
    assert_eq!(attachment_name(&next), next);
}

#[test]
fn a_small_archive_does_not_fill_the_search() {
    const KB: i64 = 1024;
    assert_eq!(text_room(10, 0), 256 * 1024);
    assert_eq!(text_room(100 * KB, 0), 2_000 * 1024);
    assert_eq!(text_room(100 * KB, TEXTS_MAX_BYTES), 0);
    assert_eq!(text_room(100 * KB, TEXTS_MAX_BYTES - 5), 5);
}

#[test]
fn copies_leave_a_fifth_of_a_disk_or_50_gb_of_a_large_one() {
    const GB: u64 = 1 << 30;
    assert!(copies_have_room(20 * GB, 100 * GB));
    assert!(!copies_have_room(19 * GB, 100 * GB));
    assert!(copies_have_room(50 * GB, 415 * GB));
    assert!(!copies_have_room(49 * GB, 4_000 * GB));
}
