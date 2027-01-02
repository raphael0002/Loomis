//! The reference's icons (Lucide-style strokes on a 24 grid), served by path from the asset
//! source so GPUI rasterizes each once. Every icon is drawn in black and tinted by the element.

/// `stroke`: a stroked 24-grid path of the given width. `fill`: a filled 24-grid path. `raw`: a
/// whole SVG body on its own `viewBox`.
macro_rules! icons {
    ($($(#[$meta:meta])* $name:ident => $kind:ident $a:literal $(, $b:literal)?;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub(crate) enum Icon {
            $($(#[$meta])* $name),*
        }

        impl Icon {
            /// The asset path this icon is served at.
            pub(crate) fn path(self) -> &'static str {
                match self {
                    $(Self::$name => concat!("ui/", stringify!($name), ".svg")),*
                }
            }

            /// The SVG served at `path`, if it is one of these icons.
            pub(crate) fn svg(path: &str) -> Option<&'static [u8]> {
                match path {
                    $(concat!("ui/", stringify!($name), ".svg") =>
                        Some(icons!(@svg $kind $a $(, $b)?).as_bytes()),)*
                    _ => None,
                }
            }
        }
    };
    (@svg stroke $width:literal, $d:literal) => {
        concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width=""##,
            $width,
            r##"" stroke-linecap="round" stroke-linejoin="round"><path d=""##,
            $d,
            r##""/></svg>"##
        )
    };
    (@svg fill $d:literal) => {
        concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#000"><path d=""##,
            $d,
            r##""/></svg>"##
        )
    };
    (@svg raw $view:literal, $body:literal) => {
        concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox=""##,
            $view,
            r#"">"#,
            $body,
            "</svg>"
        )
    };
}

icons! {
    // The Timeline's own marks (`Timeline.dc.html:131-172, 453-456`).
    ZoomOut => stroke "1.9", "M4 11a7 7 0 1 0 14 0a7 7 0 1 0 -14 0M20 20l-4.2-4.2M8 11h6";
    ZoomIn => stroke "1.9", "M4 11a7 7 0 1 0 14 0a7 7 0 1 0 -14 0M20 20l-4.2-4.2M11 8v6M8 11h6";
    Conflict => stroke "1.8", "M12 8v5M12 17h.01M10.3 3.9L2.4 18a2 2 0 0 0 1.7 3h15.8a2 2 0 0 0 1.7-3L13.7 3.9a2 2 0 0 0-3.4 0z";
    DatesLocked => stroke "1.8", "M6 11h12v9H6zM8.5 11V8a3.5 3.5 0 0 1 7 0v3";
    OpenTask => stroke "1.8", "M5 5h14v14H5zM9 9h6M9 13h6";
    Milestone => fill "M14.83 2.1L21.9 9.17A4 4 0 0 1 21.9 14.83L14.83 21.9A4 4 0 0 1 9.17 21.9L2.1 14.83A4 4 0 0 1 2.1 9.17L9.17 2.1A4 4 0 0 1 14.83 2.1z";
    // The Loomis mark, for its tile. This cut sits on whole pixels at 16 px.
    Mark => raw "0 0 256 256", r#"<path d="M48 56A24 24 0 0 1 96 56L96 112A48 48 0 0 0 144 160L144 208A96 96 0 0 1 48 112ZM208 200A24 24 0 0 1 160 200L160 144A48 48 0 0 0 112 96L112 48A96 96 0 0 1 208 144Z"/>"#;
    MarkLarge => raw "-45 -45 346 346", r#"<path d="M45 51A27 27 0 0 1 99 51L99 109A48 48 0 0 0 147 157L147 211A102 102 0 0 1 45 109ZM211 205A27 27 0 0 1 157 205L157 147A48 48 0 0 0 109 99L109 45A102 102 0 0 1 211 147Z"/>"#;
    // Its two halves, which the start screen puts together.
    MarkLeft => raw "-45 -45 346 346", r#"<path d="M45 51A27 27 0 0 1 99 51L99 109A48 48 0 0 0 147 157L147 211A102 102 0 0 1 45 109Z"/>"#;
    MarkRight => raw "-45 -45 346 346", r#"<path d="M211 205A27 27 0 0 1 157 205L157 147A48 48 0 0 0 109 99L109 45A102 102 0 0 1 211 147Z"/>"#;
    // The sign-in screen's spinner and lock (SignIn.dc.html:107, 268).
    Spinner => stroke "2.4", "M12 3a9 9 0 1 0 9 9";
    Vault => stroke "1.8", "M6 11V8a6 6 0 0 1 12 0v3M5 11h14v10H5z";
    ReadAll => stroke "1.9", "M2 12l5 5L18 6M12 16l1 1L22 8";
    KindMention => stroke "3", "M12 16a4 4 0 1 0 0-8a4 4 0 1 0 0 8zM16 8v5a3 3 0 0 0 6 0v-1a10 10 0 1 0-4 8";
    KindAssigned => stroke "3", "M12 12a4 4 0 1 0 0-8a4 4 0 1 0 0 8zM4 21c1.5-4 4.5-6 8-6s6.5 2 8 6";
    EventStatus => stroke "2.2", "M5 12l5 5l9-10";
    EventAssign => stroke "2.2", "M12 12a4 4 0 1 0 0-8a4 4 0 1 0 0 8zM4 21c1.5-4 4.5-6 8-6s6.5 2 8 6";
    TaskDetails => stroke "1.8", "M4 5h16v14H4zM15 5v14";
    AtSign => stroke "1.8", "M12 16a4 4 0 1 0 0-8a4 4 0 1 0 0 8zM16 8v5a3 3 0 0 0 6 0v-1a10 10 0 1 0-4 8";
    Attach => stroke "1.8", "M20 11.5l-8.2 8.2a5 5 0 0 1-7.1-7.1l8.5-8.5a3.3 3.3 0 0 1 4.7 4.7l-8.5 8.5a1.7 1.7 0 0 1-2.4-2.4L15 7";
    Code => stroke "1.8", "M9 8l-4 4l4 4M15 8l4 4l-4 4";
    Send => stroke "2.2", "M5 12h14M13 6l6 6l-6 6";
    Star => stroke "1.8", "M12 3l2.6 5.6L20 9.3l-4 4l1 5.7L12 16.3L7 19l1-5.7l-4-4l5.4-.7z";
    TypeFeature => stroke "2.2", "M12 3l2.6 5.6L20 9.3l-4 4l1 5.7L12 16.3L7 19l1-5.7l-4-4l5.4-.7z";
    TypeBug => stroke "2.2", "M8 6a4 4 0 0 1 8 0M6 10h12v4a6 6 0 0 1-12 0zM3 13h3M18 13h3M4 7l2.5 2M20 7l-2.5 2";
    TypeChore => stroke "2.2", "M14.7 6.3a4 4 0 0 0 5 5L13 18a2.1 2.1 0 0 1-3-3zM5 19l4-4";
    ToSprint => stroke "2", "M12 19V5M6 11l6-6l6 6";
    ArrowLeft => stroke "2.2", "M19 12H5M11 6l-6 6l6 6";
    ArrowUp => stroke "1.8", "M12 19V5M6 11l6-6l6 6";
    Scissors => stroke "1.8", "M20 4L8.6 15.4M20 20L8.6 8.6M6 9a3 3 0 1 0 0-6a3 3 0 1 0 0 6zM6 21a3 3 0 1 0 0-6a3 3 0 1 0 0 6z";
    Paste => stroke "1.8", "M9 4H6v17h12V4h-3M9 3h6v4H9zM9 12h6M9 16h4";
    Copy => stroke "1.8", "M9 9h11v11H9zM5 15H4V4h11v1";
    Reset => stroke "1.8", "M20 11a8 8 0 0 0-14.5-4M4 4v4h4M4 13a8 8 0 0 0 14.5 4M20 20v-4h-4";
    List => stroke "1.8", "M8 6h12M8 12h12M8 18h12M4 6h.01M4 12h.01M4 18h.01";
    Sort => stroke "1.8", "M7 4v16M3.5 16.5L7 20l3.5-3.5M17 20V4M13.5 7.5L17 4l3.5 3.5";
    ToBacklog => stroke "2", "M12 5v14M6 13l6 6l6-6";
    PullOpen => stroke "2", "M6 3a3 3 0 1 0 0 6a3 3 0 1 0 0-6zM6 9v12M18 21a3 3 0 1 0 0-6a3 3 0 1 0 0 6zM18 15V9a3 3 0 0 0-3-3h-4";
    Commit => stroke "2.2", "M12 15a3 3 0 1 0 0-6a3 3 0 1 0 0 6zM3 12h6M15 12h6";
    Lines => stroke "1.8", "M4 6h16M7 12h10M10 18h4";
    Calendar => stroke "1.8", "M5 5h14v15H5zM5 10h14M9 3v4M15 3v4";
    Export => stroke "1.8", "M12 4v11M7.5 11l4.5 4.5l4.5-4.5M5 20h14";
    X => stroke "2", "M18 6L6 18M6 6l12 12";
    RemoveLabel => stroke "2.6", "M6 6l12 12M18 6L6 18";
    #[cfg_attr(not(windows), expect(dead_code, reason = "only the installer's window has disks"))]
    Disk => stroke "1.8", "M5.2 5h13.6L21 13v4.5a1.5 1.5 0 0 1-1.5 1.5h-15A1.5 1.5 0 0 1 3 17.5V13zM3 13h18M16.5 16h1.2";
    Check => stroke "2", "M5 12.5l4.5 4.5L19 7.5";
    Doc => stroke "1.8", "M7 3h7l5 5v13H7zM14 3v5h5";
    Csv => stroke "1.8", "M4 5h16v14H4zM4 10h16M10 5v14";
    ExportMain => stroke "2.2", "M12 4v11M7.5 11l4.5 4.5l4.5-4.5M5 20h14";
    Upload => stroke "1.8", "M12 15V4M7 9l5-5l5 5M20 15v4a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2v-4";
    Download => stroke "1.8", "M12 4v11M7 10l5 5l5-5M20 15v4a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2v-4";
    About => stroke "1.8", "M12 3a9 9 0 1 0 0 18a9 9 0 1 0 0-18M12 11v5M12 8v.01";
    // Timesheet: the week's arrow back, Copy last week, a row's cross, billable, and an entry's
    // menu (Timesheet.dc.html:108-136, 275).
    Previous => stroke "2", "M15 6l-6 6l6 6";
    Remove => stroke "1.8", "M6 6l12 12M18 6L6 18";
    Dollar => stroke "2", "M12 3v18M16 7.5C16 5.6 14.2 4.5 12 4.5S8 5.6 8 7.5S9.8 10.5 12 10.5S16 11.9 16 14S14.2 17.5 12 17.5S8 16.4 8 14.5";
    Minus => stroke "1.8", "M5 12h14";
    Bin => stroke "1.8", "M5 7h14M10 7V4h4v3M7 7l1 13h8l1-13";
    Trash => stroke "1.8", "M3 6h18M8 6V4.5A1.5 1.5 0 0 1 9.5 3h5A1.5 1.5 0 0 1 16 4.5V6M18.5 6l-.9 13.1A2 2 0 0 1 15.6 21H8.4a2 2 0 0 1-2-1.9L5.5 6";
    Sprint => stroke "1.8", "M13 2L4 14h7l-1 8l9-12h-7z";
    Timeline => stroke "1.8", "M4 6h9M8 12h12M4 18h7";
    Backlog => stroke "1.8", "M4 6h16M4 12h16M4 18h10";
    Flag => stroke "1.8", "M5 21V4h11l-2 4l2 4H5";
    // A version's tag, and an arrow back to before.
    Release => stroke "1.8", "M12.6 3H5a2 2 0 0 0-2 2v7.6a2 2 0 0 0 .6 1.4l7.4 7.4a2 2 0 0 0 2.8 0l7.6-7.6a2 2 0 0 0 0-2.8L14 3.6A2 2 0 0 0 12.6 3zM8 8h.01";
    Folder => stroke "1.8", "M3 18V6.5A1.5 1.5 0 0 1 4.5 5h4.3l2.4 2.8h8.3A1.5 1.5 0 0 1 21 9.3V18a1.5 1.5 0 0 1-1.5 1.5h-15A1.5 1.5 0 0 1 3 18z";
    Undo => stroke "1.8", "M9 14L4 9l5-5M4 9h10a6 6 0 0 1 0 12h-3";
    UpDown => stroke "2", "M8 9l4-4l4 4M8 15l4 4l4-4";
    Back => stroke "1.8", "M15 6l-6 6l6 6";
    Forward => stroke "1.8", "M9 6l6 6l-6 6";
    Search => stroke "1.9", "M4 11a7 7 0 1 0 14 0a7 7 0 1 0 -14 0M20 20l-4.2-4.2";
    Sun => stroke "1.8", "M12 16.5a4.5 4.5 0 1 0 0-9a4.5 4.5 0 1 0 0 9zM12 2.5v1.5M12 20v1.5M5.28 5.28l1.06 1.06M17.66 17.66l1.06 1.06M2.5 12H4M20 12h1.5M5.28 18.72l1.06-1.06M17.66 6.34l1.06-1.06";
    Moon => stroke "1.8", "M21 12.8A9 9 0 1 1 11.2 3a7 7 0 0 0 9.8 9.8z";
    Bell => stroke "1.8", "M6 16V11a6 6 0 0 1 12 0v5l2 2H4zM10 20a2 2 0 0 0 4 0";
    Globe => stroke "1.8", "M21 12a9 9 0 1 1-18 0a9 9 0 0 1 18 0zM3 12h18M12 3c5 5 5 13 0 18M12 3c-5 5-5 13 0 18";
    Cloud => stroke "1.8", "M7 18a5 5 0 0 1-.6-10A6 6 0 0 1 18 9a4.5 4.5 0 0 1-.5 9z";
    Invite => stroke "1.8", "M10 11a4 4 0 1 0 0-8a4 4 0 1 0 0 8zM3 21c1-4 4-6 7-6s4.5 1 5.5 2M19 14v6M16 17h6";
    LogOut => stroke "1.8", "M15 4h4v16h-4M10 8l-4 4l4 4M6 12h10";
    Minimize => raw "0 0 10 10", r##"<path d="M0 5.5h10" stroke="#000" stroke-width="1" fill="none"/>"##;
    Maximize => raw "0 0 10 10", r##"<path d="M.5 .5h9v9h-9z" stroke="#000" stroke-width="1" fill="none"/>"##;
    Restore => raw "0 0 10 10", r##"<path d="M2.5 2.5V.5h7v7h-2M.5 2.5h7v7h-7z" stroke="#000" stroke-width="1" fill="none"/>"##;
    Close => raw "0 0 10 10", r##"<path d="M.5 .5l9 9M9.5 .5l-9 9" stroke="#000" stroke-width="1" stroke-linecap="round" fill="none"/>"##;
    Chevron => stroke "2", "M9 6l6 6l-6 6";
    ChevronDown => stroke "2", "M6 9l6 6l6-6";
    // The details sheet (`Main.dc.html:201-300`).
    ChevronUp => stroke "2", "M6 15l6-6l6 6";
    Link => stroke "1.9", "M10 13a5 5 0 0 0 7.5.5l3-3a5 5 0 0 0-7-7l-1.7 1.7M14 11a5 5 0 0 0-7.5-.5l-3 3a5 5 0 0 0 7 7l1.7-1.7";
    MarkDone => stroke "2.4", "M5 12l5 5l9-10";
    PutAway => stroke "1.8", "M5 12l5 5l9-10";
    // The settings sections (`Settings.dc.html:127, 153, 226-233`).
    NavPreferences => stroke "1.8", "M12 21a9 9 0 1 1 9-9c0 3-2.5 3.5-4 3.5h-2c-1.5 0-2 1.5-1.2 2.5s.2 3-1.8 3zM8 11h.01M11 7.5h.01M15.5 8.5h.01";
    Suspend => stroke "1.8", "M8 5v14M16 5v14";
    Ban => stroke "1.8", "M12 21a9 9 0 1 0 0-18a9 9 0 1 0 0 18zM5.6 5.6l12.8 12.8";
    NavMembers => stroke "1.8", "M9 11a4 4 0 1 0 0-8a4 4 0 1 0 0 8zM2 21c1-4 4-6 7-6s6 2 7 6M16 3.5a4 4 0 0 1 0 7.5M22 21c-.6-2.6-2-4.4-4-5.3";
    NavRoles => stroke "1.8", "M12 3l8 3v6c0 4.5-3.4 8.3-8 9c-4.6-.7-8-4.5-8-9V6z";
    NavRates => stroke "1.8", "M12 3v18M16 7.5C16 5.6 14.2 4.5 12 4.5S8 5.6 8 7.5S9.8 10.5 12 10.5S16 11.9 16 14S14.2 17.5 12 17.5S8 16.4 8 14.5";
    NavIntegrations => stroke "1.8", "M9 3v5M15 3v5M6 8h12v3a6 6 0 0 1-12 0zM12 17v4";
    GithubCard => stroke "1.8", "M6 3a3 3 0 1 0 0 6a3 3 0 1 0 0-6zM6 9v12M18 21a3 3 0 1 0 0-6a3 3 0 1 0 0 6zM18 15V9a3 3 0 0 0-3-3h-4M13 3l-3 3l3 3";
    // The Inbox's conversations (`Inbox.dc.html`).
    Tag => stroke "1.8", "M4 4h7.500l8.500 8.500l-7.500 7.500L4 11.500zM8.200 8.200h.01";
    Hash => stroke "1.8", "M5 9h15M4 15h15M10 4L8 20M16 4l-2 16";
    Edit => stroke "1.8", "M4 20h4L19 9l-4-4L4 16zM13.5 6.5l4 4";
    Emoji => stroke "1.8", "M12 21a9 9 0 1 0 0-18a9 9 0 1 0 0 18zM8.5 14.5c1.8 2.2 5.2 2.2 7 0M9 9.5h.01M15 9.5h.01";
    Reply => stroke "1.8", "M10 8L5 13l5 5M5 13h9a5 5 0 0 0 5-5V6";
    Bookmark => stroke "1.8", "M6 4h12v17l-6-4l-6 4z";
    Pin => stroke "1.8", "M9 4h6l-1 6l4 4H6l4-4zM12 14v7";
    Share => stroke "1.8", "M14 8l5 5l-5 5M19 13h-9a5 5 0 0 0-5 5v1";
    SendUp => stroke "2.2", "M12 19V5M6 11l6-6l6 6";
    // My tasks (`MyTasks.dc.html:95-155, 187`).
    Chat => stroke "1.8", "M21 12a8 8 0 0 1-11.6 7.1L4 20l1-4.6A8 8 0 1 1 21 12z";
    GroupLines => stroke "1.8", "M4 5h16M4 10h10M4 15h16M4 20h10";
    PlusThin => stroke "1.8", "M12 5v14M5 12h14";
    Cancel => stroke "1.8", "M6 6l12 12M18 6L6 18";
    // The list's pieces (`Main.dc.html:157-176`).
    Fold => stroke "2.2", "M6 9l6 6l6-6";
    Tick => stroke "3.4", "M5 12l5 5l9-10";
    Dash => stroke "3.4", "M6 12h12";
    Grip => fill "M9 6.5a1.5 1.5 0 1 0 0-3a1.5 1.5 0 1 0 0 3zM15 6.5a1.5 1.5 0 1 0 0-3a1.5 1.5 0 1 0 0 3zM9 13.5a1.5 1.5 0 1 0 0-3a1.5 1.5 0 1 0 0 3zM15 13.5a1.5 1.5 0 1 0 0-3a1.5 1.5 0 1 0 0 3zM9 20.5a1.5 1.5 0 1 0 0-3a1.5 1.5 0 1 0 0 3zM15 20.5a1.5 1.5 0 1 0 0-3a1.5 1.5 0 1 0 0 3z";
    Plus => stroke "2.2", "M12 5v14M5 12h14";
    Outward => stroke "2", "M7 17L17 7M9 7h8v8";
    PlusSmall => stroke "2", "M12 5v14M5 12h14";
    Trend => stroke "1.8", "M3 17l6-6l4 4l8-8M15 7h6v6";
    Warning => stroke "1.9", "M12 8v5M12 17h.01M10.3 3.9L2.4 18a2 2 0 0 0 1.7 3h15.8a2 2 0 0 0 1.7-3L13.7 3.9a2 2 0 0 0-3.4 0z";
    TrendUp => stroke "1.9", "M3 17l6-6l4 4l8-8M15 7h6v6";
    TrendDown => stroke "1.9", "M3 7l6 6l4-4l8 8M15 17h6v-6";
    ArrowRight => stroke "2", "M5 12h14M13 6l6 6l-6 6";
    SidebarCollapse => stroke "1.8", "M4 5h16v14H4zM9 5v14M15 10l-2 2l2 2";
    SidebarExpand => stroke "1.8", "M4 5h16v14H4zM9 5v14M13 10l2 2l-2 2";
    Eye => stroke "1.8", "M2.5 12c2-4.2 5.5-6.5 9.5-6.5s7.5 2.3 9.5 6.5c-2 4.2-5.5 6.5-9.5 6.5S4.5 16.2 2.5 12zM12 15a3 3 0 1 0 0-6a3 3 0 1 0 0 6z";
    Home => stroke "1.8", "M4 11l8-7l8 7v9h-5v-6H9v6H4z";
    Inbox => stroke "1.8", "M3 13h5l2 3h4l2-3h5M5 5h14l2 8v6H3v-6z";
    Tasks => stroke "1.8", "M9 11l2 2l4-4M5 4h14v16H5z";
    Clock => stroke "1.8", "M12 21a9 9 0 1 0 0-18a9 9 0 1 0 0 18zM12 7v5l3 2";
    Reports => stroke "1.8", "M5 20V11M12 20V5M19 20v-6";
    Insights => stroke "1.8", "M9 18h6M10 21h4M12 3a6 6 0 0 0-3.5 10.9c.6.5 1 1.2 1 2.1h5c0-.9.4-1.6 1-2.1A6 6 0 0 0 12 3z";
    Settings => stroke "1.8", "M4 7h10M18 7h2M4 17h4M12 17h8M16 5v4M10 15v4";
    Keyboard => stroke "1.8", "M3 7h18v10H3zM7 10.5h.01M11 10.5h.01M15 10.5h.01M7 14h10";
    Board => stroke "1.8", "M4 4h5v16H4zM10.5 4h4v10h-4zM16 4h4v7h-4z";
    Project => stroke "1.8", "M4 4h7v7H4zM13 4h7v7h-7zM4 13h7v7H4zM13 13h7v7h-7z";
    Github => stroke "1.8", "M6 3v12M18 9a3 3 0 1 0 0-6a3 3 0 1 0 0 6zM6 21a3 3 0 1 0 0-6a3 3 0 1 0 0 6zM18 9a9 9 0 0 1-9 9";
    More => fill "M6 13.5a1.5 1.5 0 1 0 0-3a1.5 1.5 0 1 0 0 3zM12 13.5a1.5 1.5 0 1 0 0-3a1.5 1.5 0 1 0 0 3zM18 13.5a1.5 1.5 0 1 0 0-3a1.5 1.5 0 1 0 0 3z";
    UserPlus => stroke "1.8", "M15 19v-1a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v1M8.5 11a3.5 3.5 0 1 0 0-7a3.5 3.5 0 1 0 0 7M19 8v6M16 11h6";
    User => stroke "1.8", "M12 12a4 4 0 1 0 0-8a4 4 0 1 0 0 8zM4 21c1-4 4-6 8-6s7 2 8 6";
    Bolt => stroke "1.8", "M13 3L5 14h6l-1 7l8-11h-6z";
    Bars => stroke "1.8", "M5 20v-4M12 20V10M19 20V4";
    Ring => stroke "1.8", "M12 21a9 9 0 1 0 0-18a9 9 0 1 0 0 18z";
    Voice => stroke "1.8", "M4 9.5v5h3.5L12 18.5v-13L7.5 9.5zM15.5 9.5a3.5 3.5 0 0 1 0 5M18 7a7 7 0 0 1 0 10";
    Microphone => stroke "1.8", "M12 14.5a3 3 0 0 0 3-3v-5a3 3 0 0 0-6 0v5a3 3 0 0 0 3 3zM6 11.5a6 6 0 0 0 12 0M12 17.5V21M9 21h6";
    MicrophoneOff => stroke "1.8", "M15 10V6.5a3 3 0 0 0-5.8-1M9 9v2.5a3 3 0 0 0 4.5 2.6M6 11.5a6 6 0 0 0 9.3 5M18 11.5a6 6 0 0 1-.6 2.6M12 17.5V21M9 21h6M4 4l16 16";
    Headphones => stroke "1.8", "M4 18v-5a8 8 0 0 1 16 0v5M4 14h3v6H5.5A1.5 1.5 0 0 1 4 18.5zM20 14h-3v6h1.5a1.5 1.5 0 0 0 1.5-1.5z";
    HeadphonesOff => stroke "1.8", "M4 18v-5a8 8 0 0 1 1.9-5.2M8.8 5.7A8 8 0 0 1 20 13v3.5M4 14h3v6H5.5A1.5 1.5 0 0 1 4 18.5zM17 17v3h1.5M4 4l16 16";
    SpeakerOff => stroke "1.8", "M4 9.5v5h3.5L12 18.5v-13L7.5 9.5zM16 9.5l5 5M21 9.5l-5 5";
    Enlarge => stroke "1.8", "M4 9V4h5M20 9V4h-5M4 15v5h5M20 15v5h-5";
    Shrink => stroke "1.8", "M9 4v5H4M15 4v5h5M9 20v-5H4M15 20v-5h5";
    Phone => stroke "1.8", "M5 4h4l2 5l-2.500 1.500a11 11 0 0 0 5 5L15 13l5 2v4a2 2 0 0 1-2 2A16 16 0 0 1 3 6a2 2 0 0 1 2-2z";
    HangUp => stroke "1.8", "M3 14.5c0-1.5.8-2.7 2.200-3.5a14 14 0 0 1 13.6 0c1.400.8 2.200 2 2.200 3.5v1.200a1 1 0 0 1-1.200 1l-3.300-.7a1 1 0 0 1-.8-1v-2a11 11 0 0 0-7.400 0v2a1 1 0 0 1-.8 1l-3.300.7a1 1 0 0 1-1.200-1z";
    ScreenShare => stroke "1.8", "M5 4h14a1.5 1.5 0 0 1 1.5 1.5v9A1.5 1.5 0 0 1 19 16H5a1.5 1.5 0 0 1-1.500-1.500v-9A1.5 1.5 0 0 1 5 4zM8 20h8M12 16v4M12 13V7.500M9.500 10L12 7.500l2.500 2.500";
    Camera => stroke "1.8", "M4.500 6h9A1.5 1.5 0 0 1 15 7.500v9a1.5 1.5 0 0 1-1.500 1.500h-9A1.5 1.5 0 0 1 3 16.500v-9A1.5 1.5 0 0 1 4.500 6zM15 10.500l6-3.500v10l-6-3.500";
    CameraOff => stroke "1.8", "M9.500 6h4A1.5 1.5 0 0 1 15 7.500v4M4.200 6A1.5 1.5 0 0 0 3 7.500v9A1.5 1.5 0 0 0 4.500 18h9a1.5 1.5 0 0 0 1.500-1.300M15 10.500l6-3.500v10l-3-1.750M4 4l16 16";
    Stop => fill "M6 6h12v12H6z";
    Pause => fill "M7 4.5h3.2v15H7zM13.8 4.5H17v15h-3.2z";
    Play => fill "M7 4.5v15a1 1 0 0 0 1.5.9l12-7.5a1 1 0 0 0 0-1.8l-12-7.5A1 1 0 0 0 7 4.5z";
    StatusBacklog => raw "0 0 24 24", r##"<circle cx="12" cy="12" r="8.5" fill="none" stroke="#000" stroke-width="2" stroke-dasharray="1.5 3.2"/>"##;
    StatusTodo => raw "0 0 24 24", r##"<circle cx="12" cy="12" r="8.5" fill="none" stroke="#000" stroke-width="2" stroke-dasharray="3 3.2"/>"##;
    StatusDoing => raw "0 0 24 24", r##"<circle cx="12" cy="12" r="8.5" fill="none" stroke="#000" stroke-width="2"/><path d="M12 7a5 5 0 0 1 0 10z" fill="#000" stroke="#000" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"##;
    StatusReview => raw "0 0 24 24", r##"<circle cx="12" cy="12" r="8.5" fill="none" stroke="#000" stroke-width="2"/><path d="M12 7a5 5 0 1 1-5 5h5z" fill="#000" stroke="#000" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"##;
    // The board card's pieces (`Main.dc.html:117-128`).
    ColumnAdd => stroke "1.8", "M12 21a9 9 0 1 0 0-18a9 9 0 1 0 0 18zM12 8v8M8 12h8";
    Due => stroke "1.8", "M5 5h14v15H5zM5 10h14M9 3v4M15 3v4";
    PullRequest => stroke "2", "M6 3v12M18 9a3 3 0 1 0 0-6a3 3 0 1 0 0 6zM6 21a3 3 0 1 0 0-6a3 3 0 1 0 0 6zM18 9a9 9 0 0 1-9 9";
    StatusDone => raw "0 0 24 24", r##"<circle cx="12" cy="12" r="8.5" fill="none" stroke="#000" stroke-width="2"/><path d="M8.5 12.2l2.4 2.4l4.6-5" fill="#000" stroke="#000" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"##;
    Google => stroke "2", "M20 12.2c0-.7-.1-1.3-.2-1.9H12v3.6h4.5a3.9 3.9 0 0 1-1.7 2.5M20 12.2A8 8 0 1 1 17.5 6.3";
    Microsoft => stroke "1.8", "M4 4h7v7H4zM13 4h7v7h-7zM4 13h7v7H4zM13 13h7v7h-7z";
    Lock => stroke "1.8", "M5 11h14v10H5zM8 11V7a4 4 0 0 1 8 0v4";
    StatusCanceled => raw "0 0 24 24", r##"<circle cx="12" cy="12" r="8.5" fill="none" stroke="#000" stroke-width="2"/><path d="M9.5 9.5l5 5M14.5 9.5l-5 5" fill="none" stroke="#000" stroke-width="2" stroke-linecap="round"/>"##;
    PriorityFlag => raw "0 0 24 24", r##"<path d="M5 21V4" fill="none" stroke="#000" stroke-width="2" stroke-linecap="round"/><path d="M5 4h12l-2.5 4.5L17 13H5z" fill="#000"/>"##;
    Dot => raw "0 0 24 24", r##"<circle cx="12" cy="12" r="12" fill="#000"/>"##;
    // The signs of a status; online is `Dot`. The phone and the bar are cut out of the disc.
    PresenceAway => fill "M10.8 0.1A12 12 0 1 0 23.9 13.2A9.3 9.3 0 0 1 10.8 0.1z";
    PresenceInCall => raw "0 0 24 24", r##"<path fill="#000" fill-rule="evenodd" d="M12 0a12 12 0 1 0 0 24a12 12 0 1 0 0-24zM19 15.4v2.1a1.4 1.4 0 0 1-1.5 1.4a13.9 13.9 0 0 1-6-2.2a13.7 13.7 0 0 1-4.2-4.2a13.9 13.9 0 0 1-2.2-6.1A1.4 1.4 0 0 1 6.5 5h2.1a1.4 1.4 0 0 1 1.4 1.2a9 9 0 0 0 .5 2a1.4 1.4 0 0 1-.3 1.4l-.9 1a11.2 11.2 0 0 0 4.2 4.2l.9-.9a1.4 1.4 0 0 1 1.5-.3a9 9 0 0 0 2 .5A1.4 1.4 0 0 1 19 15.4z"/>"##;
    PresenceBusy => raw "0 0 24 24", r##"<path fill="#000" fill-rule="evenodd" d="M12 0a12 12 0 1 0 0 24a12 12 0 1 0 0-24zM7 9.5h10a2.5 2.5 0 0 1 0 5H7a2.5 2.5 0 0 1 0-5z"/>"##;
    PresenceOffline => raw "0 0 24 24", r##"<circle cx="12" cy="12" r="9.5" fill="none" stroke="#000" stroke-width="5"/>"##;
}

#[cfg(test)]
mod tests;
