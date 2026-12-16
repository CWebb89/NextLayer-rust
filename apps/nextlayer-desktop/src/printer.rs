// SPDX-License-Identifier: AGPL-3.0-or-later
//! The printer link: where the printer is, and the one request that says how it is (D148).
//!
//! Qt keeps this in `PrinterLink` (`~/dev/NextLayer/src/qt/src/PrinterLink.cpp`, 517 lines): a
//! host, a port, a host kind and an API key in `QSettings`; a state line read from Moonraker; and
//! an upload handed to libslic3r's `PrintHost`. This module is the first two, and it is **the
//! whole of the network this application performs** — a screen asks it a question, it does not
//! own a socket.
//!
//! Two decisions worth knowing before reading on:
//!
//! - **Blocking, on the shell's ticker.** The state request is one small GET, asked every five
//!   seconds while the Device screen is visible, exactly as Qt's `Timer` does it. An async runtime
//!   for that would be a second executor beside GPUI's.
//! - **The state line is Qt's, character for character.** `status_line` reproduces
//!   `PrinterLink::printerState()`, quirks included: Qt writes `" %1 % - %2"`, so the line reads
//!   `printing 42 % - f.gcode` with a space before the percent sign. Mirroring the reference
//!   means mirroring that, not tidying it.

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Moonraker's own port. A host typed with no port is the printer's *page* on 80; the API is here.
pub const DEFAULT_PORT: &str = "7125";

/// One line per job state this module understands, and whether Qt prints progress for it.
const PRINTING: &str = "printing";
const PAUSED: &str = "paused";

/// How big the printer's page is drawn when nothing says otherwise: its own size.
///
/// 1.0 is what a browser gives the same page in a window of this width — measured against Chromium
/// at the panel's size, Mainsail lays out identically (D167). A device tab that draws it smaller is
/// zooming out on purpose, and that value is a decision, so it is this constant and not a guess.
pub const DEFAULT_PAGE_ZOOM: f32 = 1.0;

/// The program that draws the owner's own control surface, unless he names another.
///
/// Layer is `~/dev/layer`: **a Quickshell/QML desktop application**, not a page. Its README says
/// so, its `launch.sh` is `quickshell -n -p "$REPO"`, and there is no HTTP server anywhere in it —
/// the only `.js` in the tree parses QML logic in unit tests. The printer tracks no Layer web UI
/// either: Moonraker's update manager lists `mainsail` as the one `web` component. So Layer cannot
/// be a row that loads a page the way Mainsail is; it can be a row that starts it (D173) or, since
/// D225, one that embeds it through layer-host's offscreen frame bridge.
pub const LAYER_COMMAND: &str = "layer";

/// The Layer host executable: the offscreen Wayland compositor that streams Layer's own window
/// through the frame/input bridge, so Layer opens inside the Device tab (D225).
pub const LAYER_EMBED_COMMAND: &str = "layer-embed";

/// One front end this panel can show.
///
/// Three kinds: a **page** something serves (Mainsail at the printer's root, Fluid at
/// `/?_fl=fluid`), an **embedded** program drawn in the tab through the frame bridge (Layer via
/// layer-host, D225), and a plain **app** launched in its own window as the fallback when the
/// embedded host is not installed (D173).
#[derive(Clone, Debug)]
pub enum FrontEnd {
    /// Something a host serves: the path is appended to the printer's address.
    Page { label: &'static str, path: String },
    /// A program on this machine, embedded in the Device tab through its frame/input host.
    Embedded {
        label: &'static str,
        command: String,
        installed: bool,
    },
    /// A program on this machine, started in a window of its own.
    App {
        label: &'static str,
        command: String,
        installed: bool,
    },
}

/// The front ends this panel offers: Mainsail, Fluid, and Layer.
///
/// Qt's two chips are both here — Mainsail at `/`, Fluid at `/?_fl=fluid` — and Layer is embedded
/// when `layer_embed_command` is installed; without it, the old standalone launch stays as the
/// fallback rather than a dead row.
pub fn front_ends(config: &Config) -> Vec<FrontEnd> {
    let embed = config.layer_embed_command();
    let embed_installed = command_on_path(&embed);
    let app = config.layer_command();
    let app_installed = command_on_path(&app);
    let layer = if embed_installed || !app_installed {
        FrontEnd::Embedded {
            label: "Layer",
            installed: embed_installed,
            command: embed,
        }
    } else {
        FrontEnd::App {
            label: "Layer",
            installed: app_installed,
            command: app,
        }
    };
    vec![
        FrontEnd::Page {
            label: "Mainsail",
            path: "/".to_owned(),
        },
        FrontEnd::Page {
            label: "Fluid",
            path: "/?_fl=fluid".to_owned(),
        },
        layer,
    ]
}

/// Whether a command is one this machine can run. A row that starts a program says when it cannot,
/// instead of appearing to work (D173).
pub fn command_on_path(command: &str) -> bool {
    let command = command.trim();
    if command.is_empty() {
        return false;
    }
    // A path is a path: it is runnable when the file is there.
    if command.contains('/') {
        return std::path::Path::new(command).is_file();
    }
    std::env::var_os("PATH")
        .map(|path| std::env::split_paths(&path).any(|dir| dir.join(command).is_file()))
        .unwrap_or(false)
}

/// Where the printer is, and what it takes to talk to it.
///
/// Field for field what Qt's `PrinterLink` stores, because the Device screen has to be able to be
/// pointed at the same machine the Qt application is pointed at. `device_url` is the page address
/// (Mainsail, Fluid, a camera), which is not the API's address and is kept apart for that reason.
// `Eq` is gone with the zoom: an `f32` has no total equality, and the zoom is the only field that
// is not exact.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub host: String,
    pub port: String,
    pub kind: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub api_key: String,
    pub device_url: String,
    /// How big the printer's page is drawn: 1.0 is the page's own size, 0.8 is four fifths of it.
    ///
    /// Kept because the right value is a property of the person's eyes and this panel, not of the
    /// page — Qt's DeviceView has the same knob in its webview (`zoomFactor`), and Orca's device tab
    /// exposes it through `wxWebView::SetZoomFactor` (D166).
    pub page_zoom: f32,
    /// Which of the printer's own front ends the Device tab shows, as a path under its address:
    /// `/` for Mainsail, `/layer/` for Layer. Chosen from the `Printer's page` list (D171).
    pub page_path: String,
    /// The program that draws Layer: `layer` on PATH unless the owner names a path (D173).
    pub layer_command: String,
    /// Whether the Device tab is showing the embedded Layer rather than a served page (D225).
    pub page_layer: bool,
    /// The Layer host (offscreen compositor + frame bridge); `layer-embed` on PATH by default.
    pub layer_embed_command: String,
}

impl Config {
    /// The page's zoom with a sane floor and ceiling, so a stray value in the file cannot make the
    /// page invisible or a single character wide.
    ///
    /// Unset means [`DEFAULT_PAGE_ZOOM`], not 1.0: a device tab that matches the reference draws the
    /// page *smaller* than a browser at the panel's own width would, because it fits more of the
    /// page in the same space (D167).
    pub fn page_zoom(&self) -> f32 {
        if self.page_zoom.is_finite() && (0.25..=4.0).contains(&self.page_zoom) {
            self.page_zoom
        } else {
            DEFAULT_PAGE_ZOOM
        }
    }

    /// Layer's command with a floor: an empty stored value means `layer` on PATH.
    pub fn layer_command(&self) -> String {
        let stored = self.layer_command.trim();
        if stored.is_empty() {
            LAYER_COMMAND.to_owned()
        } else {
            stored.to_owned()
        }
    }

    /// The embedded Layer host with a floor: an empty stored value means `layer-embed`.
    pub fn layer_embed_command(&self) -> String {
        let stored = self.layer_embed_command.trim();
        if stored.is_empty() {
            LAYER_EMBED_COMMAND.to_owned()
        } else {
            stored.to_owned()
        }
    }

    /// Whether there is a printer to talk to at all. Qt's `configured()`: a host is the whole test.
    pub fn configured(&self) -> bool {
        !self.host.trim().is_empty()
    }

    /// The port the API listens on: the typed one, else Moonraker's.
    pub fn api_port(&self) -> &str {
        let port = self.port.trim();
        if port.is_empty() { DEFAULT_PORT } else { port }
    }

    /// The address one front-end row opens, ignoring a one-off typed `device_url`.
    ///
    /// Choosing Mainsail or Fluid from the list is an explicit front-end change: a path or query
    /// the person typed earlier must not keep winning over the row they just picked (D224).
    pub fn url_for_page(&self, path: &str) -> String {
        let mut config = self.clone();
        config.device_url.clear();
        config.page_path = path.to_owned();
        config.page_url()
    }

    /// The printer's own front end: what Mainsail or Fluid serve on port 80. A typed port that is
    /// not Moonraker's is taken as where that front end is, which is what Qt's normaliser does
    /// with a typed address; an explicit device_url wins over both.
    pub fn page_url(&self) -> String {
        let typed = self.device_url.trim();
        if !typed.is_empty() {
            let url = if typed.starts_with("http") {
                typed.to_owned()
            } else {
                format!("http://{typed}")
            };
            return if url.ends_with('/') {
                url
            } else {
                format!("{url}/")
            };
        }
        let port = self.port.trim();
        // The chosen front end. A path may carry a query (`/?_fl=fluid` is Qt's Fluid chip), so
        // the trailing slash is added to the path and never after its query.
        let path = self.page_path.trim();
        // One slash either way: a stored `/layer/` and an appended `/` would give
        // `http://host/layer//`, which some front ends treat as a different route. A query is part
        // of the path, so the slash goes before it: `/?_fl=fluid` keeps its shape.
        let path = path.trim();
        let path = if path.is_empty() || path == "/" {
            "/".to_owned()
        } else if path.starts_with('/') {
            path.to_owned()
        } else {
            format!("/{path}")
        };
        let path = if path.contains('?') || path.ends_with('/') {
            path
        } else {
            format!("{path}/")
        };
        if port.is_empty() || port == DEFAULT_PORT {
            format!("http://{}{path}", self.host.trim())
        } else {
            format!("http://{}:{port}{path}", self.host.trim())
        }
    }

    /// The one request this module makes. The four objects are the four facts the line prints:
    /// the job's state and file, its progress, and the two temperatures.
    pub fn query_url(&self) -> String {
        format!(
            "http://{}:{}/printer/objects/query?print_stats&virtual_sdcard&heater_bed&extruder",
            self.host.trim(),
            self.api_port()
        )
    }

    /// Read the stored config; a missing or unreadable file is simply "no printer configured".
    ///
    /// Cached against the file's modification time, because this is called from the *render* path:
    /// the Device screen reads it every frame, and the page paints ~28 times a second, so an
    /// uncached read meant thirty file reads and JSON parses a second on the window's own thread.
    /// Measured: a control command took ~1 s to be answered, because the window never got idle
    /// long enough to answer it (D168).
    pub fn load() -> Self {
        static CACHE: std::sync::Mutex<Option<(Option<std::time::SystemTime>, Config)>> =
            std::sync::Mutex::new(None);
        let path = printer_path();
        let stamp = std::fs::metadata(&path)
            .and_then(|meta| meta.modified())
            .ok();
        if let Ok(cache) = CACHE.lock()
            && let Some((cached_stamp, config)) = cache.as_ref()
            && *cached_stamp == stamp
        {
            return config.clone();
        }
        let config = Self::load_from(&path);
        if let Ok(mut cache) = CACHE.lock() {
            *cache = Some((stamp, config.clone()));
        }
        config
    }

    pub fn load_from(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    /// Write it back, owner-read/write: the file carries an API key, and a printer key on a shared
    /// machine is a credential.
    pub fn save(&self) -> io::Result<()> {
        self.save_to(&printer_path())
    }

    pub fn save_to(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let text = serde_json::to_string_pretty(self).map_err(io::Error::other)?;
        std::fs::write(path, text)?;
        set_owner_only(path)
    }
}

/// 0600, or the file keeps whatever the umask gave it. Unix-only by construction: this application
/// has no other target (D148), and a cfg gate here would be untested code.
#[cfg(unix)]
fn set_owner_only(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
}

#[cfg(not(unix))]
fn set_owner_only(_path: &Path) -> io::Result<()> {
    Ok(())
}

/// The file the config lives in, beside the recents list.
pub fn printer_path() -> PathBuf {
    crate::recents::data_dir().join("printer.json")
}

/// What a printer said about itself, in the four numbers the reference's line prints.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    /// `print_stats.state`: `standby`, `printing`, `paused`, `complete`, `error`, `cancelled`.
    pub state: String,
    /// `print_stats.filename`, empty when nothing is loaded.
    pub filename: String,
    /// `virtual_sdcard.progress`, 0.0 to 1.0.
    pub progress: f64,
    /// `heater_bed.temperature`, degrees Celsius as the host reports it.
    pub bed: f64,
    /// `extruder.temperature`.
    pub nozzle: f64,
}

impl Status {
    /// Read it out of Moonraker's reply. `None` when there is no `result.status` object at all,
    /// which is Qt's "is unreachable" case rather than a job with nothing in it.
    pub fn from_reply(body: &str) -> Option<Self> {
        let doc: serde_json::Value = serde_json::from_str(body).ok()?;
        let status = doc.get("result")?.get("status")?.as_object()?;
        let number = |object: &str, key: &str| {
            status
                .get(object)
                .and_then(|value| value.get(key))
                .and_then(serde_json::Value::as_f64)
                .unwrap_or(0.0)
        };
        Some(Self {
            state: status
                .get("print_stats")
                .and_then(|value| value.get("state"))
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            filename: status
                .get("print_stats")
                .and_then(|value| value.get("filename"))
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            progress: number("virtual_sdcard", "progress"),
            bed: number("heater_bed", "temperature"),
            nozzle: number("extruder", "temperature"),
        })
    }

    /// Qt's line, verbatim (`PrinterLink::printerState()`):
    /// `printing 42 % - f.gcode  |  bed 60 C, nozzle 210 C`. Progress is printed only while a job
    /// is running or held; the temperatures always are; both are truncated to whole degrees, as
    /// `int(...)` does in the reference.
    pub fn line(&self) -> String {
        let mut line = self.state.clone();
        if self.state == PRINTING || self.state == PAUSED {
            // `" %1 % - %2"` in the reference, with the space before the percent sign kept.
            line.push_str(&format!(
                " {:.0} % - {}",
                (self.progress * 100.0).round(),
                self.filename
            ));
        }
        line.push_str(&format!(
            "  |  bed {} C, nozzle {} C",
            self.bed.trunc(),
            self.nozzle.trunc()
        ));
        line
    }
}

/// Read `/server/files/list`'s reply: `result` is the array, each entry with `path` and `size`.
/// Moonraker answers this path with the array itself, and other builds wrap it in `{"result": …}`;
/// both are accepted, because a host that answers either shape is a host worth talking to.
pub fn files_from_reply(body: &str) -> Result<Vec<FileEntry>, String> {
    let doc: serde_json::Value = serde_json::from_str(body)
        .map_err(|error| format!("the file list is not JSON: {error}"))?;
    let list = doc
        .get("result")
        .and_then(serde_json::Value::as_array)
        .or_else(|| doc.as_array())
        .ok_or_else(|| "the file list reply has no array in it".to_owned())?;
    Ok(list
        .iter()
        .filter_map(|entry| {
            let path = entry.get("path")?.as_str()?.to_owned();
            let size = entry
                .get("size")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(0);
            Some(FileEntry { path, size })
        })
        .collect())
}

/// How the module reaches a host. A trait so the screen and its tests hold no socket: the real one
/// is `Http`, and the tests point a real `Http` at a stub server on `127.0.0.1:0`.
pub trait Transport {
    /// `GET url`, with the API key when there is one. `Err` carries the transport's own complaint.
    fn get(&self, url: &str, api_key: Option<&str>) -> Result<String, String>;
    /// `POST` a body, reporting (sent, total) as it goes so a caller can draw progress.
    fn post(
        &self,
        url: &str,
        api_key: Option<&str>,
        content_type: &str,
        body: &[u8],
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<String, String>;
}

/// The real one: `ureq`, no TLS (a Moonraker host on a LAN serves http, and Qt's own link refuses
/// https for the same reason — see `PrinterLink.cpp`), two seconds of patience.
pub struct Http;

impl Transport for Http {
    fn post(
        &self,
        url: &str,
        api_key: Option<&str>,
        content_type: &str,
        body: &[u8],
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<String, String> {
        /// A reader that says how much of the body has gone down the wire. Lying is easy here and
        /// tempting; this reports what ureq has actually taken, which is what a progress line has
        /// to mean.
        struct Counted<'a> {
            body: &'a [u8],
            sent: u64,
            report: &'a mut dyn FnMut(u64, u64),
            total: u64,
        }
        impl std::io::Read for Counted<'_> {
            fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
                let take = out.len().min(self.body.len());
                out[..take].copy_from_slice(&self.body[..take]);
                self.body = &self.body[take..];
                self.sent += take as u64;
                (self.report)(self.sent, self.total);
                Ok(take)
            }
        }

        // A file upload is not a two-second request: the read timeout stays generous, the connect
        // timeout does not, so a dead host still fails fast.
        let agent = ureq::Agent::config_builder()
            .timeout_connect(Some(std::time::Duration::from_secs(2)))
            .timeout_global(None)
            .build()
            .new_agent();
        let mut counted = Counted {
            body,
            sent: 0,
            report: progress,
            total: body.len() as u64,
        };
        let mut request = agent.post(url).header("Content-Type", content_type);
        if let Some(key) = api_key.filter(|key| !key.trim().is_empty()) {
            request = request.header("X-Api-Key", key.trim());
        }
        match request.send(ureq::SendBody::from_reader(&mut counted)) {
            Ok(mut response) => response
                .body_mut()
                .read_to_string()
                .map_err(|error| error.to_string()),
            Err(error) => Err(error.to_string()),
        }
    }

    fn get(&self, url: &str, api_key: Option<&str>) -> Result<String, String> {
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(std::time::Duration::from_secs(2)))
            .build()
            .new_agent();
        let mut request = agent.get(url);
        if let Some(key) = api_key.filter(|key| !key.trim().is_empty()) {
            request = request.header("X-Api-Key", key.trim());
        }
        match request.call() {
            Ok(mut response) => response
                .body_mut()
                .read_to_string()
                .map_err(|error| error.to_string()),
            Err(error) => Err(error.to_string()),
        }
    }
}

/// One file in the printer's gcodes root, as `/server/files/list` reports it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileEntry {
    pub path: String,
    /// Bytes, as the host measured it.
    pub size: u64,
}

/// What one refresh learned: the line to draw, the numbers behind it, and whether the call
/// failed. All three come out of one request, so the screen cannot show a line from one host and
/// temperatures from another.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reach {
    /// Qt's sentence: the job, or the reason there is none.
    pub line: String,
    /// The numbers, when the host answered with a status at all.
    pub status: Option<Status>,
    /// Non-empty when the line is a failure sentence rather than a status.
    pub failure: Option<String>,
}

/// Moonraker's upload endpoint: the file goes to the printer's root gcodes directory.
pub const UPLOAD_PATH: &str = "/server/files/upload";

/// The multipart body Moonraker expects: one \`file\` part with the G-code, and \`print\` as a field.
///
/// Built here rather than by a multipart helper so the exact bytes are a value a test can compare
/// against the file that \`--save-gcode\` writes (the acceptance for this step).
pub fn upload_body(filename: &str, gcode: &[u8], start_print: bool) -> (String, Vec<u8>) {
    // A boundary no G-code line can contain: G-code is printable ASCII plus newlines and a 64-bit
    // counter is not, so a body cannot forge one of its own delimiters.
    let boundary = format!(
        "----nextlayer{:016x}",
        std::process::id() as u64 * 1_000_003
    );
    let mut body = Vec::with_capacity(gcode.len() + 512);
    body.extend_from_slice(
        format!(
            "--{boundary}\r\n\
             Content-Disposition: form-data; name=\"print\"\r\n\r\n{}\r\n\
             --{boundary}\r\n\
             Content-Disposition: form-data; name=\"file\"; filename=\"{filename}\"\r\n\
             Content-Type: application/octet-stream\r\n\r\n",
            if start_print { "true" } else { "false" }
        )
        .as_bytes(),
    );
    body.extend_from_slice(gcode);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    (format!("multipart/form-data; boundary={boundary}"), body)
}

/// What a person can do to a running job from this window.
///
/// Moonraker's own three verbs (`/printer/print/pause|resume|cancel`), which are what Klipper
/// exposes and what Mainsail's own buttons press - so a press here and a press there ask the
/// machine the same thing (D180).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    /// Hold the print where it is. Klipper's `PAUSE`, which the printer may refuse when no job is
    /// printing.
    Pause,
    /// Let it carry on from where it stopped.
    Resume,
    /// Abandon the job. The machine keeps the part and forgets the print.
    Cancel,
}

impl Control {
    /// Moonraker's path for this verb.
    pub fn path(self) -> &'static str {
        match self {
            Control::Pause => "/printer/print/pause",
            Control::Resume => "/printer/print/resume",
            Control::Cancel => "/printer/print/cancel",
        }
    }

    /// The word the window prints when the press is accepted.
    pub fn done(self) -> &'static str {
        match self {
            Control::Pause => "paused",
            Control::Resume => "resumed",
            Control::Cancel => "cancelled",
        }
    }

    /// The control channel's spelling: `device pause`, `device resume`, `device cancel`.
    pub fn from_word(word: &str) -> Option<Self> {
        match word {
            "pause" => Some(Control::Pause),
            "resume" => Some(Control::Resume),
            "cancel" => Some(Control::Cancel),
            _ => None,
        }
    }
}

/// A config and a transport: the whole of this application's conversation with a printer.
pub struct Link<T: Transport> {
    pub config: Config,
    pub transport: T,
}

impl<T: Transport> Link<T> {
    pub fn new(config: Config, transport: T) -> Self {
        Self { config, transport }
    }

    /// One refresh: the line, the numbers, and the reason when it failed.
    pub fn reach(&self) -> Reach {
        if !self.config.configured() {
            return Reach {
                line: "no printer is configured".to_owned(),
                status: None,
                failure: Some("no printer is configured".to_owned()),
            };
        }
        let host = self.config.host.trim();
        let body = match self
            .transport
            .get(&self.config.query_url(), Some(&self.config.api_key))
        {
            Ok(body) => body,
            Err(error) => {
                return Reach {
                    line: format!("{host} did not answer"),
                    status: None,
                    failure: Some(error),
                };
            }
        };
        match Status::from_reply(&body) {
            Some(status) => Reach {
                line: status.line(),
                status: Some(status),
                failure: None,
            },
            None => Reach {
                line: format!("{host} is unreachable"),
                status: None,
                failure: Some(
                    "the reply had no result.status, so it is not a Moonraker host".to_owned(),
                ),
            },
        }
    }

    /// The Device screen's status line, and the three failure sentences that go with it. These are
    /// Qt's own strings, because a person comparing the two windows should see the same words.
    pub fn status_line(&self) -> String {
        self.reach().line
    }

    /// Send one G-code file to the printer, and start it if asked.
    ///
    /// Moonraker's \`POST /server/files/upload\`: \`file\` is the part, \`print=true\` starts it. The
    /// answer's \`result.item.path\` is the name the printer stored it under, which is what the
    /// footer reports — a host that renames the file (it does, on a collision) should be believed.
    pub fn upload(
        &self,
        filename: &str,
        gcode: &[u8],
        start_print: bool,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<String, String> {
        if !self.config.configured() {
            return Err("no printer is configured".to_owned());
        }
        if gcode.is_empty() {
            return Err("there is no G-code to send yet".to_owned());
        }
        let url = format!(
            "http://{}:{}{UPLOAD_PATH}",
            self.config.host.trim(),
            self.config.api_port()
        );
        let (content_type, body) = upload_body(filename, gcode, start_print);
        let reply = self.transport.post(
            &url,
            Some(&self.config.api_key),
            &content_type,
            &body,
            progress,
        )?;
        // Moonraker answers with the stored file. Anything else is still a success as far as the
        // upload goes, so the name falls back to what we sent rather than failing here.
        let stored = serde_json::from_str::<serde_json::Value>(&reply)
            .ok()
            .and_then(|doc| {
                doc.get("result")?
                    .get("item")?
                    .get("path")?
                    .as_str()
                    .map(str::to_owned)
            })
            .unwrap_or_else(|| filename.to_owned());
        Ok(stored)
    }

    /// Asks the printer to pause, resume or cancel the job it is running.
    ///
    /// Moonraker takes these as a `POST` with a JSON body and answers `{"result": "ok"}`. A
    /// printer that answers with an error - a job that is not printing, a cancelled job - is
    /// reported in its own words rather than assumed to have worked.
    pub fn control(&self, action: Control) -> Result<(), String> {
        if !self.config.configured() {
            return Err("no printer is configured".to_owned());
        }
        let url = format!(
            "http://{}:{}{}",
            self.config.host.trim(),
            self.config.api_port(),
            action.path()
        );
        let reply = self.transport.post(
            &url,
            Some(&self.config.api_key),
            "application/json",
            b"{}",
            &mut |_, _| {},
        )?;
        let json: serde_json::Value = serde_json::from_str(&reply)
            .map_err(|_| format!("{}: {}", action.done(), reply.trim()))?;
        if let Some(message) = json
            .get("error")
            .and_then(|error| error.get("message"))
            .and_then(|message| message.as_str())
        {
            return Err(message.to_owned());
        }
        Ok(())
    }

    /// The files in the printer's gcodes root. A separate request because the status line does not
    /// carry them and a print job's list can be long.
    pub fn files(&self) -> Result<Vec<FileEntry>, String> {
        if !self.config.configured() {
            return Err("no printer is configured".to_owned());
        }
        let url = format!(
            "http://{}:{}/server/files/list?root=gcodes",
            self.config.host.trim(),
            self.config.api_port()
        );
        let body = self
            .transport
            .get(&url, Some(&self.config.api_key))
            .map_err(|error| error.to_string())?;
        files_from_reply(&body)
    }
}

/// The app's own link: the stored config and the real transport.
pub fn link() -> Link<Http> {
    Link::new(Config::load(), Http)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Moonraker reply with a job in it, and the shape the reference reads: `result.status`
    /// holding `print_stats`, `virtual_sdcard`, `heater_bed` and `extruder`.
    const PRINTING: &str = r#"{
        "result": {
            "status": {
                "print_stats": { "state": "printing", "filename": "3DBenchy.gcode" },
                "virtual_sdcard": { "progress": 0.4213 },
                "heater_bed": { "temperature": 60.42, "target": 60.0 },
                "extruder": { "temperature": 209.9, "target": 210.0 }
            }
        }
    }"#;

    #[test]
    fn the_line_is_the_reference_line() {
        let status = Status::from_reply(PRINTING).expect("a reply with a status");
        assert_eq!(
            status.line(),
            "printing 42 % - 3DBenchy.gcode  |  bed 60 C, nozzle 209 C"
        );
    }

    #[test]
    fn a_finished_job_prints_no_progress() {
        let body = r#"{"result":{"status":{"print_stats":{"state":"complete","filename":"x.gcode"},
            "virtual_sdcard":{"progress":1.0},"heater_bed":{"temperature":23.1},
            "extruder":{"temperature":24.9}}}}"#;
        let line = Status::from_reply(body).unwrap().line();
        assert_eq!(line, "complete  |  bed 23 C, nozzle 24 C");
    }

    #[test]
    fn nothing_configured_says_so_before_anything_is_opened() {
        assert!(!Config::default().configured());
    }

    #[test]
    fn the_query_url_names_the_four_objects_and_moonrakers_port() {
        let config = Config {
            host: " 10.0.0.22 ".to_owned(),
            ..Config::default()
        };
        assert_eq!(
            config.query_url(),
            "http://10.0.0.22:7125/printer/objects/query?print_stats&virtual_sdcard&heater_bed&extruder"
        );
        let typed = Config {
            port: "7126".to_owned(),
            ..config
        };
        assert!(typed.query_url().starts_with("http://10.0.0.22:7126/"));
    }

    #[test]
    fn a_typed_address_keeps_its_path_and_query() {
        // The page gets what was typed, exactly as Qt's DeviceView.connect() does; the API keeps
        // the bare host and port. `device_url` wins in `page_url()`.
        let mut config = Config {
            host: "10.0.0.22".to_owned(),
            port: String::new(),
            device_url: "http://10.0.0.22/layer/".to_owned(),
            ..Config::default()
        };
        assert_eq!(config.page_url(), "http://10.0.0.22/layer/");
        // A port with a path: kept, with Qt's one trailing slash (`normalized()` strips then adds
        // one), which is what a directory-style front end needs.
        config.device_url = "http://127.0.0.1:18093".to_owned();
        assert_eq!(config.page_url(), "http://127.0.0.1:18093/");
        // And a bare host falls back to host, port and the chosen front end.
        config.device_url = String::new();
        config.page_path = "/?_fl=fluid".to_owned();
        assert_eq!(config.page_url(), "http://10.0.0.22/?_fl=fluid");
    }
    #[test]
    fn each_front_end_address_is_the_one_the_panel_opens() {
        let mut config = Config {
            host: "10.0.0.22".to_owned(),
            ..Config::default()
        };
        // The root: one slash, no more.
        config.page_path = "/".to_owned();
        assert_eq!(config.page_url(), "http://10.0.0.22/");
        // Qt's Fluid chip carries a query, and the slash must not land after it.
        config.page_path = "/?_fl=fluid".to_owned();
        assert_eq!(config.page_url(), "http://10.0.0.22/?_fl=fluid");
        // A plain path keeps exactly one trailing slash.
        config.page_path = "/layer/".to_owned();
        assert_eq!(config.page_url(), "http://10.0.0.22/layer/");
        // A typed port is where the front end is, as it is everywhere else here.
        config.port = "8080".to_owned();
        config.page_path = "/".to_owned();
        assert_eq!(config.page_url(), "http://10.0.0.22:8080/");
    }
    #[test]
    fn the_config_is_written_owner_only_and_reads_back() {
        let dir = std::env::temp_dir().join(format!("nl-printer-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("printer.json");
        let config = Config {
            host: "voron.local".to_owned(),
            port: "7125".to_owned(),
            kind: "Moonraker".to_owned(),
            api_key: "not-a-real-key".to_owned(),
            device_url: "http://voron.local/".to_owned(),
            page_zoom: 0.8,
            page_path: "/?_fl=fluid".to_owned(),
            layer_command: "layer".to_owned(),
            page_layer: false,
            layer_embed_command: "layer-embed".to_owned(),
        };
        config.save_to(&path).expect("written");
        assert_eq!(Config::load_from(&path), config);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "the API key is readable by others: {mode:o}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_or_broken_file_is_no_printer_rather_than_a_crash() {
        let missing = std::env::temp_dir().join("nl-printer-not-here.json");
        let _ = std::fs::remove_file(&missing);
        assert_eq!(Config::load_from(&missing), Config::default());

        let broken =
            std::env::temp_dir().join(format!("nl-printer-broken-{}.json", std::process::id()));
        std::fs::write(&broken, "{ not json").unwrap();
        assert_eq!(Config::load_from(&broken), Config::default());
        let _ = std::fs::remove_file(&broken);
    }

    /// A stub Moonraker: one connection, one request, one canned reply. It proves the URL, the
    /// header and the parse together, which a mock transport would not.
    fn stub(reply: &'static str) -> (String, std::thread::JoinHandle<String>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a free port");
        let port = listener.local_addr().unwrap().port();
        let handle = std::thread::spawn(move || {
            use std::io::{BufRead, BufReader, Read, Write};
            let (stream, _) = listener.accept().expect("one connection");
            // A timeout so a stub that is never answered cannot hang a test run, and a bounded
            // wait after the reply so the socket is not closed while the client is still
            // writing its request: a close mid-write is an EPIPE the client cannot tell from a
            // refusal, and that is exactly what made this test flaky (D180).
            let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(2)));
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut request = String::new();
            let mut length = 0usize;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
                    break;
                }
                if let Some(rest) = line.to_lowercase().strip_prefix("content-length:") {
                    length = rest.trim().parse().unwrap_or(0);
                }
                request.push_str(&line);
            }
            // The body has to be taken off the socket before the reply is written and the
            // connection closed: a socket dropped with unread bytes in it answers with a
            // reset, and the client - correctly - reports that instead of the reply (D180).
            if length > 0 {
                let mut body = vec![0u8; length];
                let _ = reader.read_exact(&mut body);
            }
            let mut writer = stream;
            let _ = write!(
                writer,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\
                 Content-Length: {}\r\nConnection: close\r\n\r\n{}",
                reply.len(),
                reply
            );
            let _ = writer.flush();
            // Wait for the client to hang up rather than dropping the socket under it.
            let mut drain = String::new();
            let _ = reader.read_to_string(&mut drain);
            request
        });
        (format!("127.0.0.1:{port}"), handle)
    }

    #[test]
    fn the_status_line_comes_from_a_real_http_reply() {
        let (address, server) = stub(PRINTING);
        let host = address.rsplit_once(':').unwrap().0.to_owned();
        let config = Config {
            host: host.clone(),
            port: address.rsplit_once(':').unwrap().1.to_owned(),
            api_key: "secret".to_owned(),
            ..Config::default()
        };
        let line = Link::new(config, Http).status_line();
        assert_eq!(
            line,
            "printing 42 % - 3DBenchy.gcode  |  bed 60 C, nozzle 209 C"
        );

        let request = server.join().expect("the stub finishes");
        assert!(
            request.starts_with(
                "GET /printer/objects/query?print_stats&virtual_sdcard&heater_bed&extruder HTTP/1.1"
            ),
            "wrong request line: {request}"
        );
        assert!(
            request.to_lowercase().contains("x-api-key: secret"),
            "the key was not sent: {request}"
        );
    }

    #[test]
    fn a_host_that_does_not_answer_says_so_in_the_reference_words() {
        // Bound and dropped, so the port is almost certainly closed and the connect fails at once.
        let port = {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            listener.local_addr().unwrap().port()
        };
        let config = Config {
            host: "127.0.0.1".to_owned(),
            port: port.to_string(),
            ..Config::default()
        };
        assert_eq!(
            Link::new(config, Http).status_line(),
            "127.0.0.1 did not answer"
        );
    }

    #[test]
    fn a_reply_with_no_status_is_unreachable_rather_than_empty() {
        let (address, server) = stub(r#"{"result":{"error":{"message":"no such object"}}}"#);
        let (host, port) = address.rsplit_once(':').unwrap();
        let config = Config {
            host: host.to_owned(),
            port: port.to_owned(),
            ..Config::default()
        };
        assert_eq!(
            Link::new(config, Http).status_line(),
            format!("{host} is unreachable")
        );
        server.join().unwrap();
    }

    #[test]
    fn the_upload_body_is_moonrakers_multipart_with_the_gcode_untouched() {
        let gcode = b"; generated by HFW\nG1 X1 Y1 E0.5\n";
        let (content_type, body) = upload_body("3DBenchy.gcode", gcode, true);
        assert!(content_type.starts_with("multipart/form-data; boundary=----nextlayer"));
        let boundary = content_type
            .rsplit_once("boundary=")
            .map(|(_, b)| b.to_owned())
            .unwrap();
        let text = String::from_utf8_lossy(&body).into_owned();
        assert!(text.starts_with(&format!("--{boundary}\r\n")), "{text}");
        assert!(text.contains("name=\"print\"\r\n\r\ntrue\r\n"), "{text}");
        assert!(
            text.contains(
                "name=\"file\"; filename=\"3DBenchy.gcode\"\r\n\
                 Content-Type: application/octet-stream\r\n\r\n"
            ),
            "{text}"
        );
        // The G-code is carried byte for byte: the file the printer receives is the file the
        // export writes, which is the acceptance for this step.
        assert!(
            body.windows(gcode.len()).any(|window| window == gcode),
            "the G-code did not survive the multipart body"
        );
        assert!(text.ends_with(&format!("\r\n--{boundary}--\r\n")), "{text}");
    }

    /// A stub Moonraker that reads one request (chunked or sized) and answers with `reply`.
    /// Returns the address and the bytes it received, minus the request head.
    fn upload_stub(reply: &'static str) -> (String, String, std::thread::JoinHandle<Vec<u8>>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a free port");
        let address = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            use std::io::{BufRead, BufReader, Read, Write};
            let (stream, _) = listener.accept().expect("one connection");
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut head = String::new();
            let mut chunked = false;
            let mut length = 0usize;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 {
                    break;
                }
                if line == "\r\n" || line == "\n" {
                    break;
                }
                let lower = line.to_ascii_lowercase();
                if lower.starts_with("transfer-encoding:") && lower.contains("chunked") {
                    chunked = true;
                }
                if let Some(value) = lower.strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap_or(0);
                }
                head.push_str(&line);
            }
            let mut body = Vec::new();
            if chunked {
                loop {
                    let mut size_line = String::new();
                    reader.read_line(&mut size_line).unwrap();
                    let size = usize::from_str_radix(size_line.trim(), 16).unwrap_or(0);
                    if size == 0 {
                        let mut tail = String::new();
                        let _ = reader.read_line(&mut tail);
                        break;
                    }
                    let mut chunk = vec![0u8; size];
                    reader.read_exact(&mut chunk).unwrap();
                    body.extend_from_slice(&chunk);
                    let mut crlf = [0u8; 2];
                    let _ = reader.read_exact(&mut crlf);
                }
            } else {
                let mut sized = vec![0u8; length];
                let _ = reader.read_exact(&mut sized);
                body = sized;
            }
            let mut writer = stream;
            let _ = write!(
                writer,
                "HTTP/1.1 201 Created\r\nContent-Type: application/json\r\n\
                 Content-Length: {}\r\nConnection: close\r\n\r\n{}",
                reply.len(),
                reply
            );
            body
        });
        (address.to_string(), String::new(), handle)
    }

    #[test]
    fn a_press_asks_the_printer_to_pause_resume_or_cancel() {
        // Moonraker's three verbs, over a real socket: the path is what the machine reads, and
        // the port is what a second instance gets wrong. One stub per verb, because each takes
        // one connection (D180).
        for (action, path) in [
            (Control::Pause, "/printer/print/pause"),
            (Control::Resume, "/printer/print/resume"),
            (Control::Cancel, "/printer/print/cancel"),
        ] {
            let (address, server) = stub("{\"result\": \"ok\"}");
            let host = address.rsplit_once(':').unwrap().0.to_owned();
            let port = address.rsplit_once(':').unwrap().1.to_owned();
            let config = Config {
                host,
                port,
                ..Config::default()
            };
            Link::new(config, Http)
                .control(action)
                .unwrap_or_else(|reason| panic!("{path} was refused: {reason}"));
            let request = server.join().expect("the stub finishes");
            assert!(
                request.starts_with(&format!("POST {path} ")),
                "{path}: the request line was {:?}",
                request.lines().next()
            );
            assert!(
                request
                    .to_lowercase()
                    .contains("content-type: application/json"),
                "{path}: no JSON content type"
            );
        }
    }

    #[test]
    fn a_printer_that_refuses_a_press_is_believed_in_its_own_words() {
        // Klipper answers {"error": {"message": "Not printing"}} when there is nothing to
        // pause. That sentence is more use to a person than "failed", so it is the one kept.
        let (address, server) = stub("{\"error\": {\"message\": \"Not printing\"}}");
        let host = address.rsplit_once(':').unwrap().0.to_owned();
        let port = address.rsplit_once(':').unwrap().1.to_owned();
        let config = Config {
            host,
            port,
            ..Config::default()
        };
        let refused = Link::new(config, Http).control(Control::Pause);
        let _ = server.join();
        assert_eq!(refused, Err("Not printing".to_owned()));

        // And with nothing configured it does not open a socket at all.
        assert_eq!(
            Link::new(Config::default(), Http).control(Control::Cancel),
            Err("no printer is configured".to_owned())
        );
    }

    #[test]
    fn a_file_reaches_the_stub_over_a_real_post() {
        let reply = r#"{"result":{"item":{"path":"3DBenchy.gcode","root":"gcodes"},"print_started":false}}"#;
        let (address, _keep, server) = upload_stub(reply);
        let (host, port) = address.rsplit_once(':').unwrap();
        let config = Config {
            host: host.to_owned(),
            port: port.to_owned(),
            ..Config::default()
        };
        let gcode = b"; generated by HFW\nG1 X1 Y1 E0.5\nG1 X2 Y1 E0.9\n";
        let mut seen = Vec::new();
        let stored = Link::new(config, Http)
            .upload("3DBenchy.gcode", gcode, false, &mut |sent, total| {
                seen.push((sent, total));
            })
            .expect("the stub accepts the upload");
        assert_eq!(stored, "3DBenchy.gcode");
        assert!(!seen.is_empty(), "no progress was reported");
        let (last_sent, total) = *seen.last().unwrap();
        assert_eq!(last_sent, total, "progress did not finish: {seen:?}");

        let body = server.join().expect("the stub finished");
        assert!(
            body.windows(gcode.len()).any(|window| window == gcode),
            "the bytes that arrived are not the file that was sent"
        );
        let text = String::from_utf8_lossy(&body);
        assert!(text.contains("name=\"print\"\r\n\r\nfalse"), "{text}");
    }

    #[test]
    fn nothing_to_send_is_said_before_the_network() {
        let config = Config {
            host: "127.0.0.1".to_owned(),
            ..Config::default()
        };
        let error = Link::new(config, Http)
            .upload("x.gcode", b"", true, &mut |_, _| {})
            .unwrap_err();
        assert!(error.contains("no G-code"), "{error}");
    }

    #[test]
    fn no_printer_configured_is_said_without_touching_the_network() {
        /// A transport that fails the test if it is ever asked anything.
        struct Never;
        impl Transport for Never {
            fn get(&self, _url: &str, _api_key: Option<&str>) -> Result<String, String> {
                panic!("the network was touched with no printer configured");
            }
            fn post(
                &self,
                _url: &str,
                _api_key: Option<&str>,
                _content_type: &str,
                _body: &[u8],
                _progress: &mut dyn FnMut(u64, u64),
            ) -> Result<String, String> {
                panic!("a file was sent with no printer configured");
            }
        }
        assert_eq!(
            Link::new(Config::default(), Never).status_line(),
            "no printer is configured"
        );
    }
}
