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

/// Where the printer is, and what it takes to talk to it.
///
/// Field for field what Qt's `PrinterLink` stores, because the Device screen has to be able to be
/// pointed at the same machine the Qt application is pointed at. `device_url` is the page address
/// (Mainsail, Fluid, a camera), which is not the API's address and is kept apart for that reason.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub host: String,
    pub port: String,
    pub kind: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub api_key: String,
    pub device_url: String,
}

impl Config {
    /// Whether there is a printer to talk to at all. Qt's `configured()`: a host is the whole test.
    pub fn configured(&self) -> bool {
        !self.host.trim().is_empty()
    }

    /// The port the API listens on: the typed one, else Moonraker's.
    pub fn api_port(&self) -> &str {
        let port = self.port.trim();
        if port.is_empty() { DEFAULT_PORT } else { port }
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
    pub fn load() -> Self {
        Self::load_from(&printer_path())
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
}

/// The real one: `ureq`, no TLS (a Moonraker host on a LAN serves http, and Qt's own link refuses
/// https for the same reason — see `PrinterLink.cpp`), two seconds of patience.
pub struct Http;

impl Transport for Http {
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
            use std::io::{BufRead, BufReader, Write};
            let (stream, _) = listener.accept().expect("one connection");
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut request = String::new();
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
                    break;
                }
                request.push_str(&line);
            }
            let mut writer = stream;
            let _ = write!(
                writer,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\
                 Content-Length: {}\r\nConnection: close\r\n\r\n{}",
                reply.len(),
                reply
            );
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
    fn no_printer_configured_is_said_without_touching_the_network() {
        /// A transport that fails the test if it is ever asked anything.
        struct Never;
        impl Transport for Never {
            fn get(&self, _url: &str, _api_key: Option<&str>) -> Result<String, String> {
                panic!("the network was touched with no printer configured");
            }
        }
        assert_eq!(
            Link::new(Config::default(), Never).status_line(),
            "no printer is configured"
        );
    }
}
