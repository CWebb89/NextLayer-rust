// SPDX-License-Identifier: AGPL-3.0-or-later
//! Sending the plate's G-code to the printer (step (c) of the Device work, D150).
//!
//! Qt's path is `File ▸ Send to printer…` → `PrintHostDialog` → libslic3r's `PrintHost`. This
//! repository has the address stored and one endpoint to talk to, so the dialog's two buttons are
//! two menu rows — `Send to printer…` uploads, `Send and print` uploads and starts the job — and
//! the progress lands in the footer, where a slice already reports its own.
//!
//! What is sent is **the text HFW's verifier accepted** (`slice.result().gcode`, the same string
//! `--save-gcode` writes), not a re-render: the file on the printer is the file that was checked.

use super::*;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// One upload in flight.
pub(super) struct UploadJob {
    /// The name the printer will store it under.
    pub filename: String,
    /// Bytes of the multipart body, which is what goes down the wire (the file plus its part
    /// headers), so the bar ends where the request does.
    pub total: u64,
    /// Written by the background upload, read by the footer.
    pub sent: Arc<AtomicU64>,
    /// The result, once the transport has finished.
    pub finished: Arc<Mutex<Option<Result<String, String>>>>,
    /// Whether the job was asked to start printing when it lands.
    pub start_print: bool,
}

impl UploadJob {
    /// `3.8 MiB / 4.1 MiB`, the reading the footer shows while it goes.
    pub fn progress_text(&self) -> String {
        let sent = self.sent.load(Ordering::Relaxed).min(self.total);
        if self.total == 0 {
            return "sending".to_owned();
        }
        format!(
            "sending {} — {:.1} / {:.1} MiB",
            self.filename,
            sent as f64 / (1024.0 * 1024.0),
            self.total as f64 / (1024.0 * 1024.0)
        )
    }

    /// 0.0 to 1.0, for the footer's own bar.
    pub fn fraction(&self) -> f32 {
        if self.total == 0 {
            return 0.0;
        }
        (self.sent.load(Ordering::Relaxed) as f32 / self.total as f32).clamp(0.0, 1.0)
    }
}

impl Shell {
    /// Send the current slice to the printer, and optionally start it.
    ///
    /// Everything that can be refused is refused here, before a socket is opened, and said in the
    /// toast: no address stored, nothing sliced, or an upload already running.
    pub fn send_to_printer(&mut self, start_print: bool, cx: &mut Context<Self>) {
        let config = crate::printer::Config::load();
        if !config.configured() {
            self.notice =
                Some("no printer is configured — open Device and type its address".to_owned());
            cx.notify();
            return;
        }
        if self.upload.is_some() {
            self.say("a file is already on its way to the printer".to_owned(), cx);
            cx.notify();
            return;
        }
        let Some(result) = self.slice.read(cx).result() else {
            self.say("nothing to send: slice the plate first".to_owned(), cx);
            cx.notify();
            return;
        };
        let gcode = result.gcode.clone();
        let stem = self
            .slice
            .read(cx)
            .first_object_name(cx)
            .trim()
            .trim_end_matches(".stl")
            .trim_end_matches(".3mf")
            .trim_end_matches(".obj")
            .to_owned();
        let filename = format!("{stem}.gcode");
        let (_, body) = crate::printer::upload_body(&filename, gcode.as_bytes(), start_print);

        let sent = Arc::new(AtomicU64::new(0));
        let finished = Arc::new(Mutex::new(None));
        let job = UploadJob {
            filename: filename.clone(),
            total: body.len() as u64,
            sent: sent.clone(),
            finished: finished.clone(),
            start_print,
        };
        self.upload = Some(job);
        self.notice = None;

        let counter = sent.clone();
        let outcome = finished.clone();
        let upload = cx.background_spawn(async move {
            let link = crate::printer::Link::new(config, crate::printer::Http);
            let result = link.upload(&filename, gcode.as_bytes(), start_print, &mut |sent, _| {
                counter.store(sent, Ordering::Relaxed);
            });
            *outcome.lock().expect("the upload mutex") = Some(result);
        });
        cx.spawn(async move |shell: gpui::WeakEntity<Shell>, cx| {
            upload.await;
            let _ = shell.update(cx, |shell, cx| {
                let Some(job) = shell.upload.take() else {
                    return;
                };
                let outcome = job.finished.lock().ok().and_then(|slot| slot.clone());
                shell.say(
                    match outcome {
                        Some(Ok(stored)) if job.start_print => {
                            format!("sent {stored} — the printer is starting it")
                        }
                        Some(Ok(stored)) => format!("sent {stored} to the printer"),
                        Some(Err(reason)) => format!("the printer did not take the file: {reason}"),
                        None => "the upload ended without an answer".to_owned(),
                    },
                    cx,
                );
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// The footer's upload line, while one is going.
    pub(super) fn upload_line(&self) -> Option<String> {
        self.upload.as_ref().map(UploadJob::progress_text)
    }

    /// The footer's upload bar, 0.0 to 1.0.
    pub(super) fn upload_fraction(&self) -> f32 {
        self.upload.as_ref().map(UploadJob::fraction).unwrap_or(0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU64;

    fn job(total: u64, sent: u64) -> UploadJob {
        UploadJob {
            filename: "3DBenchy.gcode".to_owned(),
            total,
            sent: Arc::new(AtomicU64::new(sent)),
            finished: Arc::new(Mutex::new(None)),
            start_print: false,
        }
    }

    #[test]
    fn the_footer_says_how_far_it_has_got_and_where_it_ends() {
        let start = job(4 * 1024 * 1024, 0);
        assert_eq!(
            start.progress_text(),
            "sending 3DBenchy.gcode — 0.0 / 4.0 MiB"
        );
        assert_eq!(start.fraction(), 0.0);

        // Halfway is halfway, and the bar cannot pass the end even if the counter overshoots.
        let half = job(4 * 1024 * 1024, 2 * 1024 * 1024);
        assert_eq!(
            half.progress_text(),
            "sending 3DBenchy.gcode — 2.0 / 4.0 MiB"
        );
        assert!((half.fraction() - 0.5).abs() < 0.001);
        let over = job(1024, 4096);
        assert_eq!(over.fraction(), 1.0);
    }
}
