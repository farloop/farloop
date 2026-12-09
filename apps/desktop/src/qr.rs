//! QR codes, as rows of dark and light squares for the window to draw.
//!
//! A pairing code holds a one-time secret. It is turned into squares here, and only the
//! squares go to the window: the text itself is never handed on, stored or logged.

use serde::Serialize;

#[derive(Clone, Serialize)]
pub struct Squares {
    /// One string per row, `1` for a dark square and `0` for a light one.
    pub rows: Vec<String>,
}

pub fn squares(text: &str) -> Option<Squares> {
    let code = qrcode::QrCode::with_error_correction_level(text.as_bytes(), qrcode::EcLevel::M).ok()?;
    let width = code.width();
    let rows = (0..width).map(|y| (0..width).map(|x| if code[(x, y)] == qrcode::Color::Dark { '1' } else { '0' }).collect()).collect();
    Some(Squares { rows })
}
