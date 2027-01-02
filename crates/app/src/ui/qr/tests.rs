use super::*;

/// The code as a picture file, for a reader that is not ours.
fn file(code: &Squares, each: usize) -> Vec<u8> {
    let side = (SIDE + 2 * QUIET) * each;
    let mut file = format!("P5 {side} {side} 255\n").into_bytes();
    for row in 0..side {
        for column in 0..side {
            let at = |place: usize| (place / each).checked_sub(QUIET).filter(|at| *at < SIDE);
            let dark = at(row)
                .zip(at(column))
                .is_some_and(|(row, column)| code[row][column]);
            file.push(if dark { 0 } else { 255 });
        }
    }
    file
}

#[test]
fn a_text_too_long_has_no_code() {
    assert!(squares(&"x".repeat(TEXT_MAX)).is_some());
    assert!(squares(&"x".repeat(TEXT_MAX + 1)).is_none());
}

#[test]
fn the_checks_leave_nothing_over() {
    // A block with its check is a multiple of the generator: every root of it gives zero.
    let block: Vec<u8> = (0..68).map(|at| at * 3 + 1).collect();
    let whole: Vec<u8> = block.iter().copied().chain(check(&block)).collect();
    let mut root = 1;
    for _ in 0..CHECK {
        assert_eq!(whole.iter().fold(0, |sum, byte| times(sum, root) ^ byte), 0);
        root = times(root, 2);
    }
}

#[test]
#[ignore = "needs ffmpeg with the quirc filter, which reads no more than 105 bytes"]
fn another_program_reads_it() {
    let folder = std::env::temp_dir();
    for text in [
        "a".to_owned(),
        "otpauth://totp/Loomis:dana@example.com?secret=JBSWY3DPEHPK3PXPJBSWY3DPEHPK3PXP&issuer=Loomis".to_owned(),
        "x".repeat(100),
    ] {
        let path = folder.join(format!("loomis-qr-{}.pgm", text.len()));
        std::fs::write(&path, file(&squares(&text).unwrap(), 6)).unwrap();
        let read = std::process::Command::new("ffmpeg")
            .args(["-hide_banner", "-i"])
            .arg(&path)
            .args(["-vf", "quirc,metadata=print:file=-", "-f", "null", "-"])
            .output()
            .unwrap();
        std::fs::remove_file(&path).unwrap();
        let said = String::from_utf8_lossy(&read.stdout).into_owned();
        assert!(said.contains(&text), "{said}");
    }
}
