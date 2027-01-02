use super::*;

#[test]
fn every_look_has_both_forms_as_a_file() {
    for look in 0..WORKSPACE_LOOKS {
        for form in [BACK, FRONT] {
            let file = look_svg(&format!("{LOOKS}{look}{form}")).unwrap();
            assert!(String::from_utf8(file).unwrap().contains("<path d=\"M"));
        }
    }
    assert_eq!(look_svg(&format!("{LOOKS}{WORKSPACE_LOOKS}{FRONT}")), None);
    assert_eq!(look_svg("icons/a.svg"), None);
}

#[test]
fn a_picture_is_asked_for_once_until_it_did_not_come() {
    let id = PictureId::from_uuid(uuid::Uuid::now_v7());
    assert!(wanted(id));
    assert!(!wanted(id), "on its way");
    assert!(picture(Some(id), 32., 16.).is_none());
    want_again();
    assert!(wanted(id));
    let mut file = std::io::Cursor::new(Vec::new());
    RgbaImage::new(256, 256)
        .write_to(&mut file, ImageFormat::WebP)
        .unwrap();
    put(id, unpack(file.get_ref()).unwrap());
    assert!(picture(Some(id), 32., 16.).is_some());
    want_again();
    assert!(!wanted(id), "it is here");
}
