//! Which interface generation draws the pages. Nova is the Echo look; Classic keeps the card
//! layouts that shipped before it. Pages ask [`classic_frontend`] before taking their Nova path.

use gpui::{App, Global};

/// Set while the user runs the classic interface.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ClassicFrontend(pub bool);

impl Global for ClassicFrontend {}

/// Whether pages should keep their pre-Nova presentation.
pub fn classic_frontend(cx: &App) -> bool {
    cx.try_global::<ClassicFrontend>().is_some_and(|c| c.0)
}
