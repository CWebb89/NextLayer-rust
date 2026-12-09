//! The printer's page, rendered by a browser engine we own.
//!
//! Why this crate exists at all: D153 measured that an X11 child surface is presented by the
//! compositor as a window of its own, so a reparented WebKitGTK window pops out of the Device
//! tab no matter where it is placed. CEF renders Chromium into a texture the caller draws and
//! takes input through its own event API, so no second window can exist.
//!
//! Layout of the work, in the order it is being built:
//!
//! 1. the browser: a page the size of the panel, one CEF client, `accelerated_osr` so frames
//!    arrive as a GPU texture rather than as a bitmap copied through memory;
//! 2. the surface: [`PageSurface`] hands the caller a texture id and the page's size, and the
//!    Device screen draws it where D152 drew the frame image;
//! 3. the input: pointer, wheel and keys forwarded through the browser's own event API, so
//!    Mainsail sees trusted input rather than a script-dispatched click.
//!
//! [`PageSurface`]: PageSurface

#![cfg_attr(not(feature = "cef"), allow(unused))]

/// Where the page's frames come from and where its input goes.
///
/// The caller keeps one of these for the Device screen: created when the screen opens, dropped
/// when it closes, so a page that is not on screen is not rendering.
pub struct PageSurface {
    url: String,
    size: (u32, u32),
}

impl PageSurface {
    /// A page at `size`, showing `url`. `size` is the panel's own pixel size, because a page laid
    /// out at the wrong size is drawn magnified or squashed (measured: D152).
    pub fn new(url: impl Into<String>, size: (u32, u32)) -> Self {
        Self {
            url: url.into(),
            size,
        }
    }

    /// The address the page was opened at.
    pub fn url(&self) -> &str {
        &self.url
    }

    /// The size the page is laid out at, in physical pixels.
    pub fn size(&self) -> (u32, u32) {
        self.size
    }
}

#[cfg(test)]
mod tests {
    use super::PageSurface;

    #[test]
    fn a_page_keeps_the_size_it_was_given() {
        let page = PageSurface::new("http://printer/", (1856, 907));
        assert_eq!(page.size(), (1856, 907));
        assert_eq!(page.url(), "http://printer/");
    }
}
