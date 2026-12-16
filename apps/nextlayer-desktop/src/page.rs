//! The Device screen's page, behind one surface.
//!
//! Two engines can fill the panel, and which one is a build choice:
//!
//! - **Chromium, through CEF** (`--features cef`). It renders into a buffer this application owns,
//!   so the page is pixels inside the Device tab and no second window can exist (D155). This is the
//!   engine the Device screen is meant to use.
//! - **The WebKit helper** (`crate::webview`), the frame bridge from D152. It is what a clone
//!   without the CEF distribution still gets: no CEF, no page — but the screen still works.
//!
//! The Device screen talks to this, not to either engine, so a verb the panel has (click, scroll,
//! type, key, navigate, resize) means the same thing whichever engine is underneath.

use std::sync::Arc;

use gpui::RenderImage;
#[cfg(feature = "cef")]
use image::Frame;

use crate::webview::WebView;

#[cfg(feature = "cef")]
use nextlayer_page::{PANEL, PageSurface};

pub enum Page {
    // Not constructed when `cef` is on: the frame bridge is compiled with the feature so the code
    // that a build without it runs is the same code this file is written against.
    #[cfg_attr(feature = "cef", allow(dead_code))]
    Bridge(WebView),
    #[cfg(feature = "cef")]
    Chromium(Chromium),
}

/// What the CEF engine adds on top of `PageSurface`: the failure to show, and the frame as GPUI
/// wants it. Both are the application's business, not the engine's.
///
/// `surface` is `None` when the engine refused to open a page at all; every verb then does nothing
/// and `failure()` is what the screen says.
#[cfg(feature = "cef")]
pub struct Chromium {
    surface: Option<PageSurface>,
    failure: Option<String>,
}

impl Page {
    /// The engine this build has. With `cef` on that is Chromium; without it the WebKit helper,
    /// which is also where the X11 embedding lives.
    ///
    /// `size` is the panel's own pixel size when there is one — a page laid out at the wrong size is
    /// drawn magnified or squashed (D152).
    pub fn open(
        url: &str,
        window_x11: Option<u32>,
        size: (u32, u32),
    ) -> (Self, Option<(i32, i32, u32, u32)>) {
        #[cfg(feature = "cef")]
        {
            let _ = window_x11;
            let size = if size.0 > 0 && size.1 > 0 {
                size
            } else {
                PANEL
            };
            match PageSurface::open(url, size) {
                Ok(surface) => (
                    Page::Chromium(Chromium {
                        surface: Some(surface),
                        failure: None,
                    }),
                    None,
                ),
                // The screen says why instead of showing a void: a missing distribution, an engine
                // that refused to start, a page that could not be created.
                Err(why) => (
                    Page::Chromium(Chromium {
                        surface: None,
                        failure: Some(why),
                    }),
                    None,
                ),
            }
        }
        #[cfg(not(feature = "cef"))]
        {
            let _ = size;
            match window_x11 {
                // X11: the page goes inside this window, painted by WebKit and driven by the X
                // server, so there is no frame to copy (D153).
                Some(xid) => {
                    let (left, top, width, height) = (0, 0, 1024, 640);
                    (
                        Page::Bridge(WebView::open_embedded(xid, left, top, width, height, url)),
                        Some((left, top, width, height)),
                    )
                }
                None => (Page::Bridge(WebView::open(url)), None),
            }
        }
    }

    /// Open Layer inside the frame bridge: its configured host binary renders the Layer
    /// checkout into a frame file and accepts input over a socket, the same protocol the
    /// WebKit fallback uses (D225). It needs no printer URL and is never X11-embedded.
    pub fn open_layer(command: &str, size: (u32, u32)) -> (Self, Option<(i32, i32, u32, u32)>) {
        (Page::Bridge(WebView::open_layer(command, size)), None)
    }

    /// A new frame as raw RGBA pixels, if the engine painted one since the last call.
    ///
    /// The Device screen uploads these into one GPU texture of its own rather than wrapping them in a
    /// `RenderImage` per frame: a new image means a new atlas entry, and packing 6.7 MB into the atlas
    /// twenty times a second cost the window a second per frame (D169).
    pub fn poll_pixels(&mut self) -> Option<(u32, u32, Vec<u8>)> {
        match self {
            Page::Bridge(_) => None,
            #[cfg(feature = "cef")]
            Page::Chromium(chromium) => {
                let frame = chromium.surface.as_mut()?.take_frame()?;
                let (width, height) = frame.size;
                Some((width, height, frame.into_rgba()))
            }
        }
    }

    /// A new frame, if the engine painted one since the last call.
    pub fn poll(&mut self) -> Option<Arc<RenderImage>> {
        match self {
            Page::Bridge(view) => view.poll().then(|| view.page.clone()).flatten(),
            #[cfg(feature = "cef")]
            Page::Chromium(chromium) => chromium.poll(),
        }
    }

    /// A new popup picture, if the page opened a list over itself since the last call.
    ///
    /// The popup is a second surface with its own size, not a part of the page: it is drawn where
    /// `popup_place()` says, which is the page's own coordinate space (D161).
    pub fn poll_popup(&mut self) -> Option<Arc<RenderImage>> {
        match self {
            Page::Bridge(_) => None,
            #[cfg(feature = "cef")]
            Page::Chromium(chromium) => chromium.poll_popup(),
        }
    }

    /// Run a JavaScript expression in the page. The answer appears in the page's own address,
    /// which [`Self::location`] reports (D164).
    pub fn eval(
        &mut self,
        #[cfg_attr(not(feature = "cef"), allow(unused_variables))] expression: &str,
    ) {
        match self {
            // The WebKit frame bridge has no channel back from the page (D164).
            Page::Bridge(_) => {}
            #[cfg(feature = "cef")]
            Page::Chromium(chromium) => {
                if let Some(surface) = chromium.surface.as_mut() {
                    surface.eval(expression);
                }
            }
        }
    }

    /// Zoom the page's content; 1.0 is its own size.
    /// Returns whether the engine took it: before the browser exists there is nothing to zoom, and a
    /// caller that recorded it as applied would never ask again (measured: D167).
    pub fn set_zoom(
        &mut self,
        #[cfg_attr(not(feature = "cef"), allow(unused_variables))] factor: f32,
    ) -> bool {
        match self {
            Page::Bridge(_) => false,
            #[cfg(feature = "cef")]
            Page::Chromium(chromium) => chromium
                .surface
                .as_mut()
                .is_some_and(|surface| surface.set_zoom(factor)),
        }
    }

    /// Tell the engine how many device pixels its page gets per CSS pixel.
    pub fn set_scale(
        &mut self,
        #[cfg_attr(not(feature = "cef"), allow(unused_variables))] scale: f32,
    ) {
        match self {
            Page::Bridge(_) => {}
            #[cfg(feature = "cef")]
            Page::Chromium(chromium) => {
                if let Some(surface) = chromium.surface.as_mut() {
                    surface.set_scale(scale);
                }
            }
        }
    }

    /// The zoom Chromium reports, as a factor.
    pub fn zoom(&self) -> f32 {
        match self {
            Page::Bridge(_) => 1.0,
            #[cfg(feature = "cef")]
            Page::Chromium(chromium) => chromium
                .surface
                .as_ref()
                .map(nextlayer_page::PageSurface::zoom)
                .unwrap_or(1.0),
        }
    }

    /// The scale the page is laid out with.
    pub fn scale(&self) -> f32 {
        match self {
            Page::Bridge(_) => 1.0,
            #[cfg(feature = "cef")]
            Page::Chromium(chromium) => chromium
                .surface
                .as_ref()
                .map(nextlayer_page::PageSurface::scale)
                .unwrap_or(1.0),
        }
    }

    pub fn reload(&mut self) {
        match self {
            Page::Bridge(view) => view.navigate(&view.url.clone()),
            #[cfg(feature = "cef")]
            Page::Chromium(chromium) => {
                if let Some(surface) = chromium.surface.as_mut() {
                    surface.reload();
                }
            }
        }
    }

    /// Whether the engine is loading an address right now. Qt's "loading" word is this, not a
    /// refresh of the printer's state (D162).
    pub fn loading(&self) -> bool {
        match self {
            Page::Bridge(_) => false,
            #[cfg(feature = "cef")]
            Page::Chromium(chromium) => chromium
                .surface
                .as_ref()
                .is_some_and(|surface| surface.status().loading),
        }
    }

    /// Why the page's last load failed, in the engine's words — or why it never opened at all.
    pub fn load_error(&self) -> Option<String> {
        match self {
            Page::Bridge(view) => view.failure.clone().or_else(|| view.load_error()),
            #[cfg(feature = "cef")]
            Page::Chromium(chromium) => chromium.failure.clone().or_else(|| {
                chromium
                    .surface
                    .as_ref()
                    .and_then(|surface| surface.status().error)
            }),
        }
    }

    /// The sentence for a page whose render process died, in Qt's own words:
    /// "the device page stopped (status N, code M)" (`DeviceView.qml:240`).
    pub fn stopped(&self) -> Option<String> {
        match self {
            Page::Bridge(_) => None,
            #[cfg(feature = "cef")]
            Page::Chromium(chromium) => {
                let end = chromium.surface.as_ref()?.status().terminated?;
                Some(format!(
                    "the device page stopped (status {}, code {})",
                    end.status, end.code
                ))
            }
        }
    }

    /// Where the popup is, in page pixels, and whether the page says it is showing.
    pub fn popup_place(&self) -> Option<((i32, i32), (u32, u32))> {
        // The engine's rectangle is in the page's CSS pixels; the screen draws device pixels, so it
        // is scaled here — one conversion, at the boundary the device pixels belong to (D167).
        match self {
            Page::Bridge(_) => None,
            #[cfg(feature = "cef")]
            Page::Chromium(chromium) => {
                let surface = chromium.surface.as_ref()?;
                let (rect, visible, _frames) = surface.popup();
                let rect = rect?;
                visible.then_some(((rect.x, rect.y), (rect.width, rect.height)))
            }
        }
    }

    /// The address the page is showing.
    pub fn url(&self) -> String {
        match self {
            Page::Bridge(view) => view.url.clone(),
            #[cfg(feature = "cef")]
            Page::Chromium(chromium) => chromium
                .surface
                .as_ref()
                .map(|surface| surface.url().to_owned())
                .unwrap_or_default(),
        }
    }

    /// The address the page is showing now, when the engine can say.
    pub fn location(&self) -> Option<String> {
        match self {
            Page::Bridge(_) => None,
            #[cfg(feature = "cef")]
            Page::Chromium(chromium) => chromium.surface.as_ref().and_then(PageSurface::location),
        }
    }

    /// Frames the engine painted, and the seconds they span: its rate, not this window's.
    pub fn paint_stats(&self) -> (u64, f64) {
        match self {
            Page::Bridge(view) => view.paint_stats(),
            #[cfg(feature = "cef")]
            Page::Chromium(chromium) => chromium
                .surface
                .as_ref()
                .map(PageSurface::paint_stats)
                .unwrap_or((0, 0.0)),
        }
    }

    /// The size the page is laid out at, as the engine laid it out.
    pub fn size(&self) -> (u32, u32) {
        match self {
            Page::Bridge(view) => view.size,
            #[cfg(feature = "cef")]
            Page::Chromium(chromium) => chromium
                .surface
                .as_ref()
                .map(PageSurface::size)
                .unwrap_or((1, 1)),
        }
    }

    /// True when the engine paints onto this window itself, so the screen leaves the rectangle
    /// empty rather than drawing a frame (the WebKit helper on X11).
    pub fn embedded(&self) -> bool {
        match self {
            Page::Bridge(view) => view.embedded,
            #[cfg(feature = "cef")]
            Page::Chromium(_) => false,
        }
    }

    /// Why the page could not be opened, when it could not be.
    pub fn failure(&self) -> Option<String> {
        match self {
            Page::Bridge(view) => view.failure.clone(),
            #[cfg(feature = "cef")]
            Page::Chromium(chromium) => chromium.failure.clone(),
        }
    }

    /// Move an embedded page over the panel's rectangle (the WebKit helper only; a browser that
    /// renders into our own buffer has nothing to place).
    pub fn place(&mut self, left: i32, top: i32, width: u32, height: u32) {
        match self {
            Page::Bridge(view) => view.place(left, top, width, height),
            #[cfg(feature = "cef")]
            Page::Chromium(_) => {
                let _ = (left, top, width, height);
            }
        }
    }

    /// Lay the page out at the panel's size. The Device screen repeats this until the engine agrees,
    /// because the WebKit helper drops a request it cannot apply yet.
    pub fn resize(&mut self, width: u32, height: u32) {
        match self {
            Page::Bridge(view) => view.send(&format!("resize {width} {height}")),
            #[cfg(feature = "cef")]
            Page::Chromium(chromium) => {
                if let Some(surface) = chromium.surface.as_mut() {
                    surface.resize((width, height));
                }
            }
        }
    }

    /// Load a new address in this page.
    pub fn navigate(&mut self, url: &str) {
        match self {
            Page::Bridge(view) => view.navigate(url),
            #[cfg(feature = "cef")]
            Page::Chromium(chromium) => {
                if let Some(surface) = chromium.surface.as_mut() {
                    surface.navigate(url);
                }
            }
        }
    }

    /// A press at (x, y) in the page's own pixels.
    pub fn click(&mut self, x: f32, y: f32) {
        match self {
            Page::Bridge(view) => view.click(x, y),
            #[cfg(feature = "cef")]
            Page::Chromium(chromium) => {
                if let Some(surface) = chromium.surface.as_mut() {
                    surface.click(x, y);
                }
            }
        }
    }

    /// A wheel turn, positive for up — the direction `delta.y` comes in.
    pub fn scroll(&mut self, lines: f32) {
        match self {
            Page::Bridge(view) => view.scroll(lines),
            #[cfg(feature = "cef")]
            Page::Chromium(chromium) => {
                if let Some(surface) = chromium.surface.as_mut() {
                    surface.scroll_lines(lines);
                }
            }
        }
    }

    /// A printed character, as a keyboard would deliver it.
    pub fn type_text(&mut self, text: &str) {
        match self {
            Page::Bridge(view) => view.type_text(text),
            #[cfg(feature = "cef")]
            Page::Chromium(chromium) => {
                if let Some(surface) = chromium.surface.as_mut() {
                    surface.type_text(text);
                }
            }
        }
    }

    /// One named key: what the screen sends for Backspace, Enter and Escape.
    pub fn key(&mut self, key: &str) {
        match self {
            Page::Bridge(view) => view.key(key),
            #[cfg(feature = "cef")]
            Page::Chromium(chromium) => {
                if let Some(surface) = chromium.surface.as_mut() {
                    surface.key(key);
                }
            }
        }
    }
}

#[cfg(feature = "cef")]
impl Chromium {
    fn poll(&mut self) -> Option<Arc<RenderImage>> {
        let frame = self.surface.as_mut()?.take_frame()?;
        Some(picture(frame))
    }

    fn poll_popup(&mut self) -> Option<Arc<RenderImage>> {
        let frame = self.surface.as_mut()?.take_popup()?;
        Some(picture(frame))
    }
}

/// One frame of the page as an image view can draw it.
///
/// `into_rgba` takes the frame, so the channel swap happens in the buffer Chromium painted into
/// instead of in a second copy made here (D159).
#[cfg(feature = "cef")]
fn picture(frame: nextlayer_page::PageFrame) -> Arc<RenderImage> {
    let (width, height) = frame.size;
    let buffer =
        image::ImageBuffer::<image::Rgba<u8>, Vec<u8>>::from_raw(width, height, frame.into_rgba())
            .expect("a frame is exactly width * height * 4 bytes");
    Arc::new(RenderImage::new(vec![Frame::new(buffer)]))
}
