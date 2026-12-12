//! The reference's icons (Lucide-style strokes on a 24 grid), served by path from the asset
//! source so GPUI rasterizes each once. Every icon is drawn in black and tinted by the element.

/// `stroke`: a stroked 24-grid path of the given width. `fill`: a filled 24-grid path. `raw`: a
/// whole SVG body on its own `viewBox`.
macro_rules! icons {
    ($($name:ident => $kind:ident $a:literal $(, $b:literal)?;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub(crate) enum Icon {
            $($name),*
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
    Mark => stroke "3", "M7 7v10M12 7v6M17 7v8";
    UpDown => stroke "2", "M8 9l4-4l4 4M8 15l4 4l4-4";
    Back => stroke "1.8", "M15 6l-6 6l6 6";
    Forward => stroke "1.8", "M9 6l6 6l-6 6";
    Search => stroke "1.9", "M4 11a7 7 0 1 0 14 0a7 7 0 1 0 -14 0M20 20l-4.2-4.2";
    Sun => stroke "1.8", "M12 17a5 5 0 1 0 0-10a5 5 0 1 0 0 10zM12 1v2M12 21v2M4.2 4.2l1.4 1.4M18.4 18.4l1.4 1.4M1 12h2M21 12h2M4.2 19.8l1.4-1.4M18.4 5.6l1.4-1.4";
    Moon => stroke "1.8", "M21 12.8A9 9 0 1 1 11.2 3a7 7 0 0 0 9.8 9.8z";
    Bell => stroke "1.8", "M6 16V11a6 6 0 0 1 12 0v5l2 2H4zM10 20a2 2 0 0 0 4 0";
    Minimize => raw "0 0 10 10", r##"<path d="M0 5.5h10" stroke="#000" stroke-width="1" fill="none"/>"##;
    Maximize => raw "0 0 10 10", r##"<path d="M.5 .5h9v9h-9z" stroke="#000" stroke-width="1" fill="none"/>"##;
    Restore => raw "0 0 10 10", r##"<path d="M2.5 2.5V.5h7v7h-2M.5 2.5h7v7h-7z" stroke="#000" stroke-width="1" fill="none"/>"##;
    Close => raw "0 0 10 10", r##"<path d="M.5 .5l9 9M9.5 .5l-9 9" stroke="#000" stroke-width="1" stroke-linecap="round" fill="none"/>"##;
    StatusBacklog => raw "0 0 24 24", r##"<circle cx="12" cy="12" r="8.5" fill="none" stroke="#000" stroke-width="2" stroke-dasharray="1.5 3.2"/>"##;
    StatusTodo => raw "0 0 24 24", r##"<circle cx="12" cy="12" r="8.5" fill="none" stroke="#000" stroke-width="2" stroke-dasharray="3 3.2"/>"##;
    StatusDoing => raw "0 0 24 24", r##"<circle cx="12" cy="12" r="8.5" fill="none" stroke="#000" stroke-width="2"/><path d="M12 7a5 5 0 0 1 0 10z" fill="#000"/>"##;
    StatusDone => raw "0 0 24 24", r##"<circle cx="12" cy="12" r="8.5" fill="none" stroke="#000" stroke-width="2"/><path d="M8.5 12.2l2.4 2.4l4.6-5" fill="none" stroke="#000" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"##;
    StatusCanceled => raw "0 0 24 24", r##"<circle cx="12" cy="12" r="8.5" fill="none" stroke="#000" stroke-width="2"/><path d="M9.5 9.5l5 5M14.5 9.5l-5 5" fill="none" stroke="#000" stroke-width="2" stroke-linecap="round"/>"##;
}

#[cfg(test)]
mod tests;
