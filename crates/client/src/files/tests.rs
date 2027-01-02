#![allow(clippy::unwrap_used, reason = "tests")]
use super::*;

struct Dir(PathBuf);

impl Dir {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("loomis-seen-{}", Uuid::now_v7()));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn books(&self, name: &str) -> Shelf {
        let cache = self.0.join(format!("{name}.sqlite"));
        fs::write(&cache, "").unwrap();
        Shelf::beside(Some(&cache))
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).ok();
    }
}

fn id(n: u128) -> AttachmentId {
    AttachmentId::from_uuid(Uuid::from_u128(n))
}

fn seen(bytes: &[u8]) -> Seen {
    Seen {
        mime: "image/webp".to_owned(),
        bytes: bytes.to_vec(),
        tag: "\"abc\"".to_owned(),
    }
}

#[test]
fn what_was_seen_is_kept_and_comes_back_whole() {
    let dir = Dir::new();
    let books = dir.books("a");
    assert_eq!(books.take(id(1), "320"), None);
    let picture = seen(b"line\nline\n\0end");
    books.keep(id(1), "320", &picture).unwrap();
    assert_eq!(books.take(id(1), "320"), Some(picture.clone()));
    assert_eq!(books.take(id(1), "1280"), None);
    assert_eq!(
        dir.books("b").take(id(1), "320"),
        None,
        "each account its own"
    );

    books.keep(id(2), "320", &seen(b"other")).unwrap();
    books.erase(id(1));
    assert_eq!(books.take(id(1), "320"), None);
    assert!(books.take(id(2), "320").is_some());

    // In memory, nothing is written anywhere.
    let none = Shelf::beside(None);
    none.keep(id(1), "320", &picture).unwrap();
    assert_eq!(none.take(id(1), "320"), None);
}

#[test]
fn the_longest_unseen_goes_first_whichever_shelf_it_is_on() {
    let dir = Dir::new();
    let (a, b) = (dir.books("a"), dir.books("b"));
    let piece = seen(&[7; 1000]);
    let old = |books: &Shelf, n: u128, age: u64| {
        books.keep(id(n), "320", &piece).unwrap();
        let place = books.place(id(n), "320").unwrap();
        let file = fs::File::options().write(true).open(place).unwrap();
        let then = SystemTime::now() - Duration::from_secs(age);
        file.set_modified(then).unwrap();
    };
    old(&a, 1, 500);
    old(&b, 2, 400);
    old(&a, 3, 300);
    old(&b, 4, 200);
    // Looking at it makes it young.
    assert!(a.take(id(1), "320").is_some());
    tidy(&dir.0, 10_000);
    assert!(b.take(id(2), "320").is_some(), "all fits");
    old(&b, 2, 400);
    tidy(&dir.0, 3_500);
    let there = |books: &Shelf, n| books.place(id(n), "320").unwrap().exists();
    assert!(!there(&b, 2), "not seen for longest");
    assert!(there(&a, 1) && there(&a, 3) && there(&b, 4));
}

#[test]
fn sign_out_leaves_nothing_seen() {
    let dir = Dir::new();
    for name in ["a", "b"] {
        dir.books(name).keep(id(1), "320", &seen(b"x")).unwrap();
    }
    fs::write(dir.0.join("prefs.json"), "{}").unwrap();
    forget_seen(&dir.0.join("a.sqlite")).unwrap();
    let left: Vec<_> = fs::read_dir(&dir.0).unwrap().flatten().collect();
    assert!(left.iter().all(|entry| entry.path().is_file()), "{left:?}");
    assert_eq!(left.len(), 3, "only what is not a file seen");
}

#[test]
fn what_programs_were_given_goes_at_the_next_start() {
    let dir = Dir::new();
    let books = dir.books("a");
    books.keep(id(1), "320", &seen(b"x")).unwrap();
    let opened = books.dir.as_ref().unwrap().join(OPENED).join("1");
    fs::create_dir_all(&opened).unwrap();
    let books = dir.books("a");
    assert!(!opened.exists());
    assert!(books.take(id(1), "320").is_some());
}

#[test]
fn copies_that_can_only_be_read_are_cleared_too() {
    let dir = Dir::new();
    let folder = dir.0.join("a").join("b");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("x.txt"), "x").unwrap();
    let mut rights = fs::metadata(folder.join("x.txt")).unwrap().permissions();
    rights.set_readonly(true);
    fs::set_permissions(folder.join("x.txt"), rights).unwrap();
    clear(&dir.0.join("a")).unwrap();
    assert!(!dir.0.join("a").exists());
}

/// What Windows does not erase while another program holds it.
#[cfg(windows)]
#[test]
fn what_another_program_holds_keeps_nothing_else_and_goes_later() {
    use std::os::windows::fs::OpenOptionsExt;

    let dir = Dir::new();
    let opened = dir.books("a").dir.unwrap().join(OPENED);
    fs::create_dir_all(&opened).unwrap();
    for name in ["1.txt", "2.txt", "3.txt"] {
        fs::write(opened.join(name), "x").unwrap();
    }
    let held = fs::File::options()
        .read(true)
        .share_mode(1)
        .open(opened.join("1.txt"))
        .unwrap();
    fs::remove_file(dir.0.join("a.sqlite")).unwrap();
    assert!(forget_seen(&dir.0.join("a.sqlite")).is_err());
    assert_eq!(
        fs::read_dir(&opened).unwrap().count(),
        1,
        "only the held one"
    );
    drop(held);
    // Someone else signs in here.
    dir.books("b");
    assert!(!opened.exists());
}

#[test]
fn a_file_is_never_kept_under_the_name_of_a_program() {
    for (name, kept) in [
        ("plan.docx", "plan.docx"),
        ("page.html", "page.html"),
        ("invoice.bat\u{200e}", "invoice.bat.txt"),
        ("invoice.b\u{202e}at", "invoice.bat.txt"),
        ("old.exe", "old.exe.txt"),
        ("run.cmd. .", "run.cmd.txt"),
    ] {
        assert_eq!(saved_name(name), kept, "{name:?}");
    }
    // Cut where a program's ending stands.
    let long = format!("{}.js.{}", "a".repeat(117), "b".repeat(40));
    let kept = saved_name(&long);
    assert!(!domain::is_program(&kept, &[]), "{kept}");
}
