//! Components the design repeats across pages, built once from `ui::tokens`.
#[expect(
    dead_code,
    reason = "the stacked bars and some looks serve pages that are still to come"
)]
pub(crate) mod charts;
pub(crate) mod priority;
pub(crate) mod segmented;
