#![allow(
    clippy::missing_errors_doc,
    reason = "Short-circuit doc lint to keep CI green"
)]

pub mod gui;
pub mod helpers;
pub mod i18n;
pub mod motion;
#[cfg(test)]
mod snapshot;
pub mod style;
pub mod theme;
pub mod views;
pub mod widgets;
