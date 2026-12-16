// SPDX-License-Identifier: AGPL-3.0-or-later
//! The Device screen (D148): Qt's `DeviceView.qml` chrome over a native Moonraker panel.
//!
//! Qt's screen is an embedded web view of the printer's own front end. This application renders
//! that page itself (Chromium through CEF, or the WebKit frame bridge as fallback), with the same
//! four facts Qt's status line reads — state, progress, bed, nozzle — plus the printer's file list
//! when there is no page to draw. The chrome around it is Qt's, control for control:
//!
//! | Qt (`DeviceView.qml`) | here |
//! | --- | --- |
//! | address field, `10.0.0.22` accepted | same, and Enter connects |
//! | `Connect` / `Reload` / `Printer's page` | `Connect` stores and opens; `Reload` reloads the page; `Printer's page` lists Mainsail, Fluid and Layer |
//! | dot + status line + `loading` | same, urgent when the line is a failure |
//! | `cloud_off`, the reason, `Try again` | same, in this application's colours |
//! | `Mainsail` / `Fluid` on the empty page | same two buttons, disabled until a printer is configured |

use super::*;
use crate::printer::{self, Config, FileEntry, Reach, Status};

/// What the screen is showing, kept by the shell so a re-render does not lose it.
pub(super) struct DeviceState {
    /// The address field's contents: the stored host, or what a person is typing.
    pub field: crate::text_field::TextField,
    /// Qt's status sentence: the job, or the reason there is none.
    pub line: String,
    /// Non-empty when the last refresh failed; also the error card's reason.
    pub failure: Option<String>,
    /// A refresh is in flight — Qt's `loading`.
    pub loading: bool,
    /// The numbers behind the line.
    pub status: Option<Status>,
    /// The printer's gcodes.
    pub files: Vec<FileEntry>,
    /// Why the file list is empty when that is not simply "no files".
    pub files_error: Option<String>,
    /// Whether a job control press is in flight, so a second press cannot overtake it.
    pub controlling: bool,
    /// What the last press said: "paused", "resumed", "cancelled", or the printer's refusal.
    pub control_note: Option<String>,
}

impl Default for DeviceState {
    fn default() -> Self {
        Self {
            field: crate::text_field::TextField::default(),
            line: "no printer is configured".to_owned(),
            failure: None,
            loading: false,
            status: None,
            files: Vec::new(),
            files_error: None,
            controlling: false,
            control_note: None,
        }
    }
}

impl DeviceState {
    /// Seed the field from what is stored: the screen opens on the printer it knows about.
    pub fn seed(&mut self, config: &Config) {
        if self.field.is_empty() && config.configured() {
            self.field.set(config.host.clone());
        }
    }

    /// Take one refresh's answer. A failure keeps the numbers it had: a host that blinked does
    /// not lose the temperatures the screen was showing a second ago, and the line says so.
    pub fn apply(&mut self, reach: Reach) {
        self.line = reach.line;
        self.failure = reach.failure;
        if reach.status.is_some() {
            self.status = reach.status;
        }
        self.loading = false;
    }
}

/// Qt's `normalized()`: strip a scheme and a trailing slash, and read `host[:port]` apart. A bare
/// host is the API on Moonraker's port; the page on 80 is what the host serves, which this window
/// does not draw (D148).
/// The whole page address when the typed text carries more than a host: a path or a query.
///
/// Qt's `DeviceView.connect()` gives its web view exactly what was typed, which is how any page — a
/// second front end, a camera, a local server — can be shown without this application knowing it
/// exists (D171). The API still needs the bare host and port, so that pair is stored on its own and
/// this whole address is kept beside it in `device_url`, which `page_url()` prefers. A bare host
/// answers `None`: there, the host, the port and the chosen front end build the address.
pub(crate) fn page_address_for_typed(address: &str, host: &str, port: &str) -> Option<String> {
    let typed = address.trim();
    if typed.is_empty() || host.is_empty() {
        return None;
    }
    let after_scheme = typed.split_once("://").map_or(typed, |(_, after)| after);
    let (_, tail) = after_scheme.split_once(['/', '?', '#'])?;
    let prefix = if port.is_empty() {
        format!("http://{host}")
    } else {
        format!("http://{host}:{port}")
    };
    // The path is kept **as typed**: `/layer/` and `/layer` can be different routes, and the one
    // slash this adds is the one after the host.
    Some(format!("{prefix}/{tail}"))
}

pub(crate) fn split_address(text: &str) -> Option<(String, String)> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    let without_scheme = match trimmed.split_once("://") {
        Some((_, rest)) => rest,
        None => trimmed,
    };
    let without_path = without_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or(without_scheme)
        .trim_end_matches('/');
    if without_path.is_empty() {
        return None;
    }
    match without_path.rsplit_once(':') {
        Some((host, port)) if !host.is_empty() && port.chars().all(|c| c.is_ascii_digit()) => {
            Some((host.to_owned(), port.to_owned()))
        }
        _ => Some((without_path.to_owned(), String::new())),
    }
}

/// `12.3 KiB` — a size a person can read at a glance, the way the file list shows it.
fn size_text(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    let bytes = bytes as f64;
    if bytes >= KIB * KIB {
        format!("{:.1} MiB", bytes / (KIB * KIB))
    } else if bytes >= KIB {
        format!("{:.0} KiB", bytes / KIB)
    } else {
        format!("{} B", bytes as u64)
    }
}

impl Shell {
    /// The screen itself: the whole area under the header, over the plate, as Home is.
    pub(super) fn device_screen(&self, cx: &Context<Self>) -> impl IntoElement {
        // How long the screen takes to *build*: if this is short and the window still stutters, the
        // cost is in GPUI's paint/composite, not in our tree (D169).
        let built = std::time::Instant::now();
        let palette = Theme::current(cx).palette;
        if !self.device_open {
            return div().into_any_element();
        }
        let device = &self.device;
        let config = Config::load();
        let failure = device.failure.clone();
        let page_error = self.page_error.clone();
        // The address the panel names: what the page is showing, or what was asked for.
        let address_for_panel = self
            .page
            .as_ref()
            .map(|page| page.url())
            .filter(|url| !url.is_empty())
            .unwrap_or_else(|| config.host.clone());
        // A page that never opened (no engine, another window holding the profile) is not a host
        // that failed to answer: say so instead of blaming the printer.
        let page_open_failure = self.page.as_ref().and_then(|page| page.failure()).is_some();
        let page_headline = if config.page_layer && page_open_failure {
            "Layer could not open".to_owned()
        } else if page_open_failure {
            "the printer's page could not open".to_owned()
        } else {
            format!("{} did not answer", display_address(&address_for_panel))
        };
        let status = device.status.clone();
        let files = device.files.clone();
        let files_error = device.files_error.clone();
        // The frame the page last painted, if the helper has produced one.
        let page_frame = self.page_frame.clone();
        // The page has a picture when either path has produced one: the texture it is normally
        // drawn from, or the image kept for the frames before that texture existed (D169). The
        // printer's own panel is drawn only when there is neither — otherwise Mainsail and the
        // panel are both on screen, the panel takes half the height and swallows the presses.
        let has_page_picture = page_frame.is_some() || self.page_texture.borrow().is_some();
        // A list the page opened over itself — a `<select>`'s options, a date picker. CEF paints it
        // as a second surface at its own size, so it is drawn as a rectangle over the page (D161).
        let page_popup = self.page_popup.clone().filter(|_| self.page.is_some());
        let field_text = device.field.text().to_owned();
        let typing = !field_text.is_empty() && field_text != config.host;

        // One control, in Qt's own anatomy: the field is a bordered 38 px cell, the buttons are
        // `Button.qml` itself - plain outline, bold tracked caption.
        let button = |id: &'static str, label: &'static str, enabled: bool| {
            crate::controls::action_button(id, label, false, enabled, palette)
        };

        // The panel's own body: numbers when the host answered, the error card when it did not,
        // and the file list underneath either way.
        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(Metrics::SPACING * 2.0))
            .w_full();
        if let Some(status) = &status {
            let percent = (status.progress * 100.0).round().clamp(0.0, 100.0) as f32;
            body = body
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(Metrics::SPACING * 4.0))
                        .child(reading(
                            "State",
                            if status.state.is_empty() {
                                "—".to_owned()
                            } else {
                                status.state.clone()
                            },
                            palette,
                        ))
                        .child(reading("Bed", format!("{:.1} °C", status.bed), palette))
                        .child(reading(
                            "Nozzle",
                            format!("{:.1} °C", status.nozzle),
                            palette,
                        ))
                        .child(reading(
                            "File",
                            if status.filename.is_empty() {
                                "—".to_owned()
                            } else {
                                status.filename.clone()
                            },
                            palette,
                        )),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .justify_between()
                                .text_size(px(TypeScale::CAPTION))
                                .text_color(rgb(palette.text_dim))
                                .child("Progress".to_owned())
                                .child(format!("{percent:.0} %")),
                        )
                        .child(
                            // Qt draws progress as a bar under the file name in Mainsail; the
                            // fraction is the same number the status line prints.
                            div()
                                .h(px(6.0))
                                .w_full()
                                .rounded(px(3.0))
                                .bg(rgb(palette.surface_high))
                                .child(
                                    div()
                                        .h(px(6.0))
                                        .rounded(px(3.0))
                                        .bg(rgb(palette.primary))
                                        .w(relative(percent / 100.0)),
                                ),
                        ),
                )
                // The job controls (D180): the three verbs Moonraker exposes, so a print sent from
                // this window can be held, continued or abandoned from it. Pause and Resume are one
                // slot each, drawn when the printer says that verb is possible, and Cancel asks
                // twice because it throws the job away and nothing here can take that back.
                .child({
                    let state = status.state.to_ascii_lowercase();
                    let printing = state == "printing";
                    let paused = state == "paused";
                    let controlling = self.device.controlling;
                    let confirm = self.device_cancel_confirm;
                    let chip = |id: &'static str, label: &str, enabled: bool, danger: bool| {
                        // Qt's `Button.qml`, with the one danger variant the app needs: the
                        // second press of Cancel takes the error wash and error ink.
                        let (border, background, ink) = if !enabled {
                            (
                                crate::controls::alpha(palette.edge, 0.5),
                                crate::controls::alpha(0x0000_0000, 0.0),
                                rgb(palette.text_muted),
                            )
                        } else if danger && confirm {
                            (
                                crate::controls::alpha(palette.error, 0.6),
                                crate::controls::alpha(palette.error, 0.16),
                                rgb(palette.error),
                            )
                        } else if danger {
                            (
                                crate::controls::alpha(palette.error, 0.4),
                                crate::controls::alpha(0x0000_0000, 0.0),
                                rgb(palette.error),
                            )
                        } else {
                            (
                                rgb(palette.edge),
                                crate::controls::alpha(0x0000_0000, 0.0),
                                rgb(palette.text),
                            )
                        };
                        let hover_background = if danger {
                            crate::controls::alpha(palette.error, 0.16)
                        } else {
                            crate::controls::hover_fill(palette)
                        };
                        let hover_border = if danger {
                            crate::controls::alpha(palette.error, 0.8)
                        } else {
                            rgb(palette.edge_strong)
                        };
                        div()
                            .id(id)
                            .h(px(Metrics::CONTROL_HEIGHT))
                            .px(px(Metrics::CONTROL_PADDING_X))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(Metrics::RADIUS_SMALL))
                            .border_1()
                            .border_color(border)
                            .bg(background)
                            .text_size(px(TypeScale::CAPTION))
                            .font_weight(gpui::FontWeight::BOLD)
                            .letter_spacing(px(0.8))
                            .text_color(ink)
                            .when(enabled, |chip| {
                                chip.cursor_pointer()
                                    .hover(move |style| {
                                        style.bg(hover_background).border_color(hover_border)
                                    })
                                    .active(move |style| {
                                        style.bg(crate::controls::pressed_fill(palette))
                                    })
                            })
                            .when(!enabled, |chip| chip.opacity(0.45))
                            .child(label.to_owned())
                    };
                    let mut row = div()
                        .id("device-controls")
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(Metrics::SPACING))
                        .child(
                            chip(
                                "device-cancel",
                                if confirm { "Confirm cancel" } else { "Cancel" },
                                !controlling,
                                true,
                            )
                            .on_click(cx.listener(
                                |this, _: &ClickEvent, _window, cx| {
                                    if !this.device_cancel_confirm {
                                        this.device_cancel_confirm = true;
                                        cx.notify();
                                        return;
                                    }
                                    this.device_cancel_confirm = false;
                                    this.device_control(printer::Control::Cancel, cx);
                                },
                            )),
                        );
                    if paused {
                        row = row.child(
                            chip("device-resume", "Resume", !controlling, false).on_click(
                                cx.listener(|this, _: &ClickEvent, _window, cx| {
                                    this.device_control(printer::Control::Resume, cx);
                                }),
                            ),
                        );
                    }
                    if printing {
                        row =
                            row.child(chip("device-pause", "Pause", !controlling, false).on_click(
                                cx.listener(|this, _: &ClickEvent, _window, cx| {
                                    this.device_control(printer::Control::Pause, cx);
                                }),
                            ));
                    }
                    if let Some(note) = self.device.control_note.clone() {
                        row = row.child(
                            div()
                                .text_size(px(TypeScale::CAPTION))
                                .text_color(rgb(palette.text_dim))
                                .child(note),
                        );
                    }
                    row
                });
        }
        if std::env::var_os("NEXTLAYER_PAGE_TRACE").is_some() {
            let took = built.elapsed();
            if took > std::time::Duration::from_millis(15) {
                eprintln!("page trace: device_screen built in {took:?}");
            }
        }
        let configured = config.configured();
        if !configured {
            // Qt's third column (`DeviceView.qml:290-325`): a sentence, and the two front ends as
            // buttons. This window cannot show a page, so the sentence says what it will do
            // instead of offering to open one (D148).
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(Metrics::SPACING))
                    .py(px(Metrics::SPACING * 8.0))
                    .child(crate::icons::icon("cloud_off", 42.0, palette.text_muted))
                    .child(
                        div()
                            .max_w(px(520.0))
                            .text_align(gpui::TextAlign::Center)
                            .text_size(px(TypeScale::SMALL))
                            .text_color(rgb(palette.text_muted))
                            .child(
                                "No printer is connected yet. Type its address above and press Connect: \
                                 Mainsail, Fluid or any page the host serves loads here, with the \
                                 printer's state, temperatures and files."
                                    .to_owned(),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(Metrics::SPACING))
                            .child(crate::controls::action_button(
                                "device-empty-mainsail",
                                "Mainsail",
                                false,
                                false,
                                palette,
                            ))
                            .child(crate::controls::action_button(
                                "device-empty-fluid",
                                "Fluid",
                                false,
                                false,
                                palette,
                            )),
                    ),
            );
        } else if let Some(reason) = &failure {
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(Metrics::SPACING))
                    .py(px(Metrics::SPACING * 6.0))
                    .child(crate::icons::icon("cloud_off", 42.0, palette.text_muted))
                    .child(
                        div()
                            .text_size(px(TypeScale::BODY))
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(rgb(palette.text))
                            .child(format!(
                                "{} did not answer",
                                if config.host.trim().is_empty() {
                                    "the printer"
                                } else {
                                    config.host.trim()
                                }
                            )),
                    )
                    .child(
                        div()
                            .text_size(px(TypeScale::CAPTION))
                            .text_color(rgb(palette.text_tertiary))
                            .child(reason.clone()),
                    )
                    .child(
                        crate::controls::action_button(
                            "device-try-again",
                            "Try again",
                            true,
                            true,
                            palette,
                        )
                        .cursor_pointer()
                        .on_click(cx.listener(
                            |this, _: &ClickEvent, _window, cx| {
                                this.device_refresh(cx);
                            },
                        )),
                    ),
            );
        }

        // The files: Qt shows them inside the page it embeds; here they are the panel's second
        // half, which is what a person opens Mainsail for.
        let mut file_list = div().flex().flex_col().gap(px(2.0)).w_full();
        file_list = file_list.child(
            div()
                .flex()
                .flex_row()
                .justify_between()
                .pb(px(4.0))
                .border_b_1()
                .border_color(crate::controls::separator(palette))
                .text_size(px(TypeScale::CAPTION))
                .text_color(rgb(palette.text_muted))
                .child("Files".to_owned())
                .child(match files_error {
                    Some(_) => "unavailable".to_owned(),
                    None => format!("{} in gcodes", files.len()),
                }),
        );
        if let Some(reason) = &files_error {
            file_list = file_list.child(
                div()
                    .pt(px(6.0))
                    .text_size(px(TypeScale::CAPTION))
                    .text_color(rgb(palette.text_muted))
                    .child(reason.clone()),
            );
        } else if files.is_empty() {
            file_list = file_list.child(
                div()
                    .pt(px(6.0))
                    .text_size(px(TypeScale::CAPTION))
                    .text_color(rgb(palette.text_muted))
                    .child("the printer has no files yet".to_owned()),
            );
        } else {
            for file in &files {
                file_list = file_list.child(
                    div()
                        .h(px(Metrics::ROW_HEIGHT))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.0))
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .text_size(px(TypeScale::CAPTION))
                                .text_color(rgb(palette.text))
                                .child(file.path.clone()),
                        )
                        .child(
                            div()
                                .flex_none()
                                .text_size(px(TypeScale::CAPTION))
                                .text_color(rgb(palette.text_muted))
                                .child(size_text(file.size)),
                        ),
                );
            }
        }

        div()
            .absolute()
            .top(px(Metrics::HEADER_HEIGHT))
            .left(px(0.0))
            .right(px(0.0))
            .bottom(px(0.0))
            .flex()
            .flex_col()
            // Qt's margins: `Metrics.sm` above and below, `Metrics.md` at the sides.
            // Qt's margins: `Metrics.sm` above and below, `Metrics.md` at the sides.
            .px(px(Metrics::SPACING))
            .py(px(6.0))
            .gap(px(6.0))
            .bg(rgb(palette.background))
            // 1. The address row.
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(Metrics::SPACING))
                    .child(
                        div()
                            .id("device-address")
                            .flex_1()
                            .h(px(Metrics::CONTROL_HEIGHT))
                            .px(px(Metrics::SPACING))
                            .flex()
                            .items_center()
                            .rounded(px(Metrics::RADIUS_SMALL))
                            .bg(rgb(palette.surface_container))
                            .border_1()
                            .border_color(rgb(if self.device_focused {
                                palette.primary
                            } else {
                                palette.edge
                            }))
                            .text_size(px(TypeScale::SMALL))
                            .text_color(rgb(if device.field.is_empty() {
                                palette.text_muted
                            } else {
                                palette.text
                            }))
                            .cursor_text()
                            .track_focus(&self.device_focus)
                            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                                this.device_focused = true;
                                window.focus(&this.device_focus, cx);
                                cx.notify();
                            }))
                            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                                this.device_key(event, cx);
                            }))
                            .child(if field_text.is_empty() {
                                "10.0.0.22  ·  printer hostname, Mainsail, Fluid, or any page"
                                    .to_owned()
                            } else {
                                field_text.clone()
                            })
                            .when(self.device_focused, |field| field.child("▏")),
                    )
                    .child({
                        let address = field_text.clone();
                        button("device-connect", "Connect", true)
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                this.device_connect(address.clone(), cx);
                            }))
                    })
                    .child(
                        button(
                            "device-reload",
                            "Reload",
                            config.configured() || config.page_layer,
                        )
                        .when(
                            config.configured() || config.page_layer,
                            |button| {
                                // Qt's Reload presses the page, not the printer's status timer (D224).
                                button.cursor_pointer().on_click(cx.listener(
                                    |this, _: &ClickEvent, _window, cx| {
                                        this.retry_page(cx);
                                    },
                                ))
                            },
                        ),
                    )
                    // The third button of Qt's row, which there re-points the embedded browser. It
                    // opens the list of front ends and navigates the page that is already in this tab
                    // — no second window, ever (D171).
                    //
                    // **One control, one hit area.** The arrow is inside the button's own box, on the
                    // button's own height and border, because a label with an arrow beside it reads
                    // as two controls and was one: the wrapper that held them had no size of its own,
                    // so its press region landed on whatever was behind it (D172).
                    .child({
                        let report = self.page_anchor.clone();
                        let layer_ready = printer::command_on_path(&config.layer_embed_command());
                        let enabled = config.configured() || layer_ready;
                        crate::controls::action_button_with_lead(
                            "device-page",
                            "Printer's page",
                            Some(
                                icons::icon("expand_more", 16.0, palette.text_dim)
                                    .into_any_element(),
                            ),
                            self.page_menu,
                            enabled,
                            palette,
                        )
                        .relative()
                        .child(
                            gpui::canvas(
                                move |bounds, _window, _cx| report.set(Some(bounds)),
                                |_bounds, _prepared, _window, _cx| {},
                            )
                            .absolute()
                            .size_full(),
                        )
                        .when(enabled, |element| {
                            element.cursor_pointer().on_click(cx.listener(
                                |this, _: &ClickEvent, _window, cx| {
                                    if std::env::var_os("NEXTLAYER_TRACE").is_some() {
                                        eprintln!("shell trace: printer's page pressed");
                                    }
                                    let now = Config::load();
                                    let has_layer =
                                        printer::command_on_path(&now.layer_embed_command());
                                    if !now.configured() && !has_layer {
                                        this.say(
                                            "no printer is configured — type its address first"
                                                .to_owned(),
                                            cx,
                                        );
                                        cx.notify();
                                        return;
                                    }
                                    this.page_menu = !this.page_menu;
                                    if this.page_menu {
                                        this.file_menu = false;
                                        this.split_menu = None;
                                    }
                                    cx.notify();
                                },
                            ))
                        })
                    }),
            )
            // The status row of Qt's Device tab (`DeviceView.qml:143-179`): a 4 px dot, the
            // printer's sentence and the page's `loading` word. It stands down while the page's
            // own failure panel is up, as Qt's does.
            .when(page_error.is_none(), |screen| {
                let line = device.line.clone();
                let failed = line.contains("did not answer")
                    || line.contains("unreachable")
                    || line.contains("no printer")
                    || device.failure.is_some();
                screen.child(
                    div()
                        .id("device-status-row")
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(Metrics::SPACING))
                        .child(
                            div()
                                .flex_none()
                                .w(px(4.0))
                                .h(px(4.0))
                                .rounded(px(2.0))
                                .bg(rgb(if failed {
                                    palette.error
                                } else {
                                    palette.success
                                })),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.0))
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .text_size(px(TypeScale::CAPTION))
                                .text_color(rgb(palette.text_dim))
                                .child(line),
                        )
                        .when(self.page_loading, |row| {
                            row.child(
                                div()
                                    .flex_none()
                                    .text_size(px(TypeScale::CAPTION))
                                    .text_color(rgb(palette.text_tertiary))
                                    .child("loading"),
                            )
                        }),
                )
            })
            //
            // 2. The page, or the panel while there is no page to show (D152).
            // The page is drawn from this screen's own texture (D169); a `RenderImage` is only the
            // fallback for the first frames, before that texture exists.
            // Only when the page has a picture to draw: a page that has not painted yet is the
            // panel's place, and drawing an empty frame above the panel made the Device screen
            // two screens stacked.
            .when(self.page.is_some() && has_page_picture, |screen| {
                let report = self.page_bounds.clone();
                let scale_report = self.page_scale.clone();
                let gpu_report = self.page_gpu.clone();
                let texture = self.page_texture.clone();
                screen.child(
                    div()
                        .id("device-page-image")
                        .relative()
                        .flex_1()
                        .min_h(px(0.0))
                        .w_full()
                        .overflow_hidden()
                        .rounded(px(Metrics::RADIUS_MEDIUM))
                        .bg(rgb(palette.surface_low))
                        .border_1()
                        .border_color(rgb(palette.edge))
                        .cursor_pointer()
                        .track_focus(&self.page_focus)
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, event: &gpui::MouseDownEvent, window, cx| {
                                if std::env::var_os("NEXTLAYER_PAGE_TRACE").is_some() {
                                    eprintln!("page trace: press at {:?}", event.position);
                                }
                                this.page_focused = true;
                                window.focus(&this.page_focus, cx);
                                this.page_click(event.position, cx);
                            }),
                        )
                        .on_scroll_wheel(cx.listener(
                            |this, event: &gpui::ScrollWheelEvent, _window, cx| {
                                // Two units arrive here. GPUI's X11 backend sends **lines**, three
                                // per wheel notch and negative for a notch *down*; a touchpad on
                                // Wayland sends pixels. The page takes lines, and 40 px is a text
                                // line — so a notch is 120 px, which is what Chromium itself does
                                // (D167).
                                //
                                // The sign is passed straight through: GPUI says -3 for a notch down,
                                // Chromium scrolls down for a negative delta too. Negating it here (as
                                // this did until D167) made the wheel work backwards, and multiplying
                                // by a hundred made every notch jump 300 px.
                                let lines = match event.delta {
                                    gpui::ScrollDelta::Lines(delta) => delta.y,
                                    gpui::ScrollDelta::Pixels(delta) => f32::from(delta.y) / 40.0,
                                };
                                if let Some(page) = this.page.as_mut() {
                                    page.scroll(lines);
                                }
                                cx.notify();
                            },
                        ))
                        .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                            if !this.page_focused {
                                return;
                            }
                            if let Some(page) = this.page.as_mut() {
                                match crate::text_field::typed(event) {
                                    crate::text_field::Typed::Character(character) => {
                                        page.type_text(&character.to_string());
                                    }
                                    crate::text_field::Typed::Backspace => page.key("Backspace"),
                                    crate::text_field::Typed::Accept => page.key("Enter"),
                                    crate::text_field::Typed::Cancel => page.key("Escape"),
                                    crate::text_field::Typed::Other => {}
                                }
                            }
                            cx.notify();
                        }))
                        .child(
                            gpui::canvas(
                                // The window is in hand here, and it is the only place that is true:
                                // its scale decides how the page is laid out (D165), and its GPU
                                // device is what the page's texture is written to (D169).
                                {
                                    let shown = self.page_shown.clone();
                                    let watch = self.page_shown_watch.clone();
                                    move |bounds, window, _cx| {
                                        report.set(Some(bounds));
                                        scale_report.set(window.scale_factor());
                                        // Watched once, from here, because this is where a window is in
                                        // hand. A page frame nobody can see is not uploaded (D172).
                                        if watch.borrow().is_none() {
                                            let shown = shown.clone();
                                            shown.set(window.is_visible());
                                            *watch.borrow_mut() =
                                                Some(window.observe_window_visibility(
                                                    // `window.refresh()` is the window asking to be
                                                    // drawn again; the observer has no entity to
                                                    // notify, and does not need one.
                                                    move |visibility, window, _cx| {
                                                        shown.set(visibility.is_visible());
                                                        window.refresh();
                                                    },
                                                ));
                                        }
                                        if gpu_report.borrow().is_none()
                                            && let Some(context) =
                                                gpui_ce_wgpu::WgpuContextHandle::from_window(window)
                                        {
                                            *gpu_report.borrow_mut() = Some((
                                                context.device().clone(),
                                                context.queue().clone(),
                                            ));
                                        }
                                    }
                                },
                                move |bounds, _prepared, window, _cx| {
                                    // A switch for exactly one question: what does drawing the
                                    // page from a texture cost per frame? (D169)
                                    if std::env::var_os("NEXTLAYER_PAGE_TRACE").is_some() {
                                        static COUNT: std::sync::atomic::AtomicU64 =
                                            std::sync::atomic::AtomicU64::new(0);
                                        static LAST: std::sync::Mutex<Option<std::time::Instant>> =
                                            std::sync::Mutex::new(None);
                                        let frame = COUNT
                                            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                                        let now = std::time::Instant::now();
                                        let mut last =
                                            LAST.lock().unwrap_or_else(|p| p.into_inner());
                                        if last.is_none_or(|when| {
                                            now.duration_since(when)
                                                > std::time::Duration::from_secs(1)
                                        }) {
                                            *last = Some(now);
                                            eprintln!("page trace: {frame} page paints so far");
                                        }
                                    }
                                    if std::env::var_os("NEXTLAYER_PAGE_NO_TEXTURE").is_some() {
                                        return;
                                    }
                                    let Some(held) = texture.borrow().clone() else {
                                        return;
                                    };
                                    let size = gpui::size(
                                        gpui::DevicePixels(held.size.0 as i32),
                                        gpui::DevicePixels(held.size.1 as i32),
                                    );
                                    // GPUI-CE downcasts the erased texture to `wgpu::Texture` for
                                    // this element, so that is what goes in the box.
                                    let erased: std::sync::Arc<dyn std::any::Any + Send + Sync> =
                                        std::sync::Arc::new(held.texture.clone());
                                    window.paint_surface(
                                        bounds,
                                        gpui::SurfaceSource::Texture {
                                            texture: erased,
                                            size,
                                        },
                                    );
                                },
                            )
                            .absolute()
                            .size_full(),
                        )
                        // A page whose last load failed says so *instead of* its picture: Qt hides
                        // the web view and centres this over the same rectangle (D162).
                        .when_some(page_error.clone(), |screen, reason| {
                            screen.child(page_failure_panel(
                                page_headline.clone(),
                                reason,
                                &palette,
                                cx.listener(|this, _: &ClickEvent, _window, cx| {
                                    this.retry_page(cx);
                                }),
                            ))
                        })
                        // The fallback picture, for the frames before the texture exists.
                        .when_some(page_frame.clone(), |screen, frame| {
                            screen.child(
                                gpui::img(gpui::ImageSource::Render(frame))
                                    .object_fit(gpui::ObjectFit::Fill)
                                    .size_full(),
                            )
                        })
                        // The popup, last so it is over the page, at the page's own coordinates:
                        // the rectangle CEF reports is in view space, the same space clicks use.
                        .when_some(page_popup.clone(), |screen, (image, rect)| {
                            // The rectangle is in the page's CSS pixels, like every point this
                            // screen sends; drawing happens in device pixels, so it is scaled here
                            // and nowhere else (D167).
                            let zoom = self.page.as_ref().map(|page| page.zoom()).unwrap_or(1.0);
                            let rect = (
                                (
                                    (rect.0.0 as f32 * zoom).round() as i32,
                                    (rect.0.1 as f32 * zoom).round() as i32,
                                ),
                                (
                                    (rect.1.0 as f32 * zoom).round() as u32,
                                    (rect.1.1 as f32 * zoom).round() as u32,
                                ),
                            );
                            screen.child(
                                div()
                                    .id("device-page-popup")
                                    .absolute()
                                    .left(px(rect.0.0 as f32))
                                    .top(px(rect.0.1 as f32))
                                    .w(px(rect.1.0 as f32))
                                    .h(px(rect.1.1 as f32))
                                    .child(
                                        gpui::img(gpui::ImageSource::Render(image))
                                            .object_fit(gpui::ObjectFit::Fill)
                                            .size_full(),
                                    ),
                            )
                        }),
                )
            })
            .when(!has_page_picture, |screen| {
                let report = self.page_bounds.clone();
                // A page that never painted because its load failed: the same rectangle, the same
                // panel, rather than the printer's state in its place.
                if self.page.is_some() && page_error.is_some() {
                    let reason = page_error.clone().unwrap_or_default();
                    return screen.child(
                        div()
                            .id("device-page-image")
                            .relative()
                            .flex_1()
                            .min_h(px(0.0))
                            .w_full()
                            .overflow_hidden()
                            .rounded(px(Metrics::RADIUS_MEDIUM))
                            .bg(rgb(palette.surface_low))
                            .border_1()
                            .border_color(rgb(palette.edge))
                            .child(page_failure_panel(
                                page_headline.clone(),
                                reason,
                                &palette,
                                cx.listener(|this, _: &ClickEvent, _window, cx| {
                                    this.retry_page(cx);
                                }),
                            )),
                    );
                }
                screen.child(
                    div()
                        .relative()
                        .flex_1()
                        .min_h(px(0.0))
                        .w_full()
                        .child(
                            div()
                                .id("device-panel")
                                .size_full()
                                .child(
                                    // The panel's rectangle, measured: an embedded page is a child
                                    // window placed over it, and a frame is scaled into it (D152, D153).
                                    gpui::canvas(
                                        move |bounds, _window, _cx| report.set(Some(bounds)),
                                        |_bounds, _prepared, _window, _cx| {},
                                    )
                                    .absolute()
                                    .size_full(),
                                )
                                .flex()
                                .flex_col()
                                .gap(px(Metrics::SPACING * 2.0))
                                .p(px(Metrics::PANEL_PADDING * 2.0))
                                .overflow_y_scroll()
                                .track_scroll(&self.device_scroll)
                                .rounded(px(Metrics::RADIUS_MEDIUM))
                                .bg(rgb(palette.surface_low))
                                .border_1()
                                .border_color(rgb(palette.edge))
                                .child(body)
                                .when(configured, |panel| panel.child(file_list)),
                        )
                        .child(crate::controls::scrollbar(
                            "device-panel-scroll",
                            &self.device_scroll,
                            palette,
                        )),
                )
            })
            .when(typing, |screen| {
                // The stored host and the typed one differ: say which one Connect will store, so a
                // half-typed address is never mistaken for the printer.
                screen.child(
                    div()
                        .text_size(px(TypeScale::CAPTION))
                        .text_color(rgb(palette.text_muted))
                        .child(format!("Connect stores {field_text}")),
                )
            })
            .into_any_element()
    }
}

/// One labelled number in the panel: Qt's Mainsail draws the same four as tiles.
fn reading(label: &'static str, value: String, palette: crate::theme::Palette) -> impl IntoElement {
    div()
        .flex_none()
        .min_w(px(110.0))
        .flex()
        .flex_col()
        .gap(px(2.0))
        .child(
            div()
                .text_size(px(TypeScale::CAPTION))
                .text_color(rgb(palette.text_muted))
                .child(label),
        )
        .child(
            div()
                .text_size(px(TypeScale::SMALL))
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(rgb(palette.text))
                .child(value),
        )
}

/// Qt's page-load failure, inside the page's own rectangle (`DeviceView.qml:245-293`): the
/// `cloud_off` mark, "<address> did not answer", the engine's reason, and Try again — which asks
/// the page, not the printer, to load again.
fn page_failure_panel(
    headline: String,
    reason: String,
    palette: &crate::theme::Palette,
    retry: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> gpui::AnyElement {
    div()
        .id("device-page-failure")
        .absolute()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(Metrics::SPACING))
        .child(crate::icons::icon("cloud_off", 38.0, palette.text_muted))
        .child(
            div()
                .max_w(px(520.0))
                .text_align(gpui::TextAlign::Center)
                .text_size(px(TypeScale::BODY))
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(rgb(palette.text))
                .child(headline),
        )
        .child(
            div()
                .max_w(px(520.0))
                .text_align(gpui::TextAlign::Center)
                .text_size(px(TypeScale::CAPTION))
                .text_color(rgb(palette.text_tertiary))
                .child(reason),
        )
        .child(
            crate::controls::action_button(
                "device-page-try-again",
                "Try again",
                true,
                true,
                *palette,
            )
            .cursor_pointer()
            .on_click(retry),
        )
        .into_any_element()
}

/// An address as Qt prints it in that panel: no scheme, no trailing slash.
fn display_address(address: &str) -> String {
    let trimmed = address.trim();
    let without_scheme = trimmed
        .strip_prefix("http://")
        .or_else(|| trimmed.strip_prefix("https://"))
        .unwrap_or(trimmed);
    without_scheme.trim_end_matches('/').to_owned()
}
/// Write one page frame into the screen's own texture.
///
/// Returns false when there is no GPU handle yet (the first frames, before the page area has been
/// painted once) — the caller then falls back to drawing the frame as an image, which is right for
/// a frame or two and wrong for a stream (D169).
fn upload_page_frame(
    texture: &std::rc::Rc<std::cell::RefCell<Option<PageTexture>>>,
    gpu: &std::rc::Rc<std::cell::RefCell<Option<PageGpu>>>,
    (width, height): (u32, u32),
    pixels: &[u8],
) -> bool {
    use gpui_ce_wgpu::wgpu;
    let Some((device, queue)) = gpu.borrow().clone() else {
        return false;
    };
    let needs_texture = texture
        .borrow()
        .as_ref()
        .is_none_or(|held| held.size != (width, height));
    if needs_texture {
        let created = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("printer page"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            // The same space GPUI's own image atlas samples: plain rgba, no second sRGB
            // conversion on the way to the screen.
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        *texture.borrow_mut() = Some(PageTexture {
            texture: created,
            size: (width, height),
        });
    }
    if std::env::var_os("NEXTLAYER_PAGE_TRACE").is_some() {
        // Once a second at most: what is being uploaded, and to which texture.
        static LAST: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
        let now = std::time::Instant::now();
        let mut last = LAST.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if last.is_none_or(|when| now.duration_since(when) > std::time::Duration::from_secs(1)) {
            *last = Some(now);
            let first = &pixels[..4.min(pixels.len())];
            eprintln!(
                "page trace: upload {width}x{height}, first pixel {first:?}, texture {}",
                needs_texture
            );
        }
    }
    if let Some(held) = texture.borrow().as_ref() {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &held.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 4),
                rows_per_image: Some(height),
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
    }
    true
}
impl Shell {
    /// Zoom the page by a step and remember it: the gesture a browser has, and the number the owner
    /// dials in until the page matches Orca's device tab (D166).
    pub fn zoom_page(&mut self, step: f32, cx: &mut Context<Self>) {
        let current = if self.page_zoom.is_finite() && self.page_zoom > 0.0 {
            self.page_zoom
        } else {
            1.0
        };
        let zoom = (current * step).clamp(0.25, 4.0);
        self.page_zoom = zoom;
        if let Some(page) = self.page.as_mut() {
            page.set_zoom(zoom);
        }
        self.applied_zoom = zoom;
        // Stored where the address is stored: one place for "how this printer is shown".
        let mut config = Config::load();
        config.page_zoom = zoom;
        let _ = config.save();
        self.say(format!("page zoom {:.0} %", zoom * 100.0), cx);
        cx.notify();
    }
    /// Throw away the current page picture and texture without touching the Device screen's
    /// state: used when switching between a served page and the embedded Layer (D225).
    pub(super) fn drop_page(&mut self) {
        self.page = None;
        self.page_frame = None;
        self.page_popup = None;
        self.page_error = None;
        self.page_stopped = None;
        self.page_loading = false;
        self.page_placed = None;
        self.page_resize = None;
        *self.page_texture.borrow_mut() = None;
    }

    /// Drop whatever page is open and open the one the config now selects.
    pub(super) fn restart_page(&mut self, cx: &mut Context<Self>) {
        self.drop_page();
        self.start_page(cx);
    }

    /// Ask the page to load its address again — Qt's "Try again" in the page-failure panel, which
    /// presses the *page*, not the printer (D162). The error clears when the engine starts loading.
    pub fn retry_page(&mut self, cx: &mut Context<Self>) {
        if Config::load().page_layer {
            // Layer has no address to reload; Reload / Try again restart its host.
            self.restart_page(cx);
            cx.notify();
            return;
        }
        match self.page.as_mut() {
            // A page that never opened has no surface to reload: open one again, so closing the
            // other window and pressing Try again recovers without leaving Device (D223).
            Some(page) if page.failure().is_none() => page.reload(),
            _ => self.restart_page(cx),
        }
        cx.notify();
    }
    /// Open the screen, which is a mode of the window as Home is.
    pub fn open_device(&mut self, cx: &mut Context<Self>) {
        self.home_open = false;
        self.device_open = true;
        // A menu left open would sit over this screen and take its presses: pressing Reload once
        // landed on an open Export row and opened the portal's save dialog (D151).
        self.close_popups(cx);
        self.device.seed(&Config::load());
        self.device_refresh(cx);
        self.start_device_ticker(cx);
        self.start_page(cx);
        // The field takes the keyboard only when it is pressed: opening the screen must leave the
        // shortcut table in charge, or the first key typed goes into an empty address.
        self.device_focused = false;
        cx.notify();
    }

    /// The control channel's `device close`, and the Home button's effect on it.
    pub fn close_device(&mut self, cx: &mut Context<Self>) {
        self.device_open = false;
        // The panel is the wheel's while it is up: the camera behind it must not zoom (D151).
        self.legend_hover.set(false);
        self.drop_page();
        self.page_focused = false;
        self.device_focused = false;
        self.device.loading = false;
        cx.notify();
    }

    /// The printer's own page, in *this* window: the button that used to open a Chromium window
    /// now opens the list of front ends and navigates the page in the tab (D171).
    ///
    /// Kept as the control channel's `page` verb, which is how the tests reach it.
    ///
    /// The honest shape of "full Mainsail": this application draws with GPUI over wgpu and has no
    /// web-view element, so the page cannot sit inside the Device screen (D148). Chromium's
    /// --app window has no address bar, no tabs and no menu, which is the closest thing to
    /// embedded there is, and it is titled with the address so it is obviously that printer's
    /// page. Without Chromium the URL goes to the desktop's own handler.
    pub fn open_printer_page(&mut self, cx: &mut Context<Self>) {
        // The list, not a window: `show_front_end` is what a row does (D171).
        self.page_menu = true;
        self.file_menu = false;
        self.split_menu = None;
        cx.notify();
    }

    /// Qt's `connect()`: normalise, store, and read the state at once.
    pub fn device_connect(&mut self, address: String, cx: &mut Context<Self>) {
        let Some((host, port)) = split_address(&address) else {
            self.device.line = "Type the printer's address first".to_owned();
            self.device.failure = Some("the address field is empty".to_owned());
            cx.notify();
            return;
        };
        let mut config = Config::load();
        let was_layer = config.page_layer;
        let host_changed = config.host.trim() != host.trim();
        config.page_layer = false;
        config.host = host.clone();
        config.port = port.clone();
        if config.kind.trim().is_empty() {
            config.kind = "Moonraker".to_owned();
        }
        // A typed address may carry a path or a query — `10.0.0.22/layer/`, `10.0.0.22/?_fl=fluid` —
        // and Qt's `DeviceView.connect()` gives the page exactly what was typed. The API still needs
        // the bare host, so the whole address is kept apart from it in `device_url`, which
        // `page_url()` prefers. A bare host clears it: the host, the port and the chosen front end
        // then build the address (D171).
        let typed_page = page_address_for_typed(&address, &host, &port);
        // A front-end choice belongs to the printer it was made on: connecting somewhere else
        // starts from that host's root unless the typed address says otherwise.
        if host_changed && typed_page.is_none() {
            config.page_path = "/".to_owned();
        }
        config.device_url = typed_page.unwrap_or_default();
        if let Err(error) = config.save() {
            self.device.line = format!("the address could not be stored: {error}");
            self.device.failure = Some(error.to_string());
            cx.notify();
            return;
        }
        self.device.field.set(config.host.clone());
        // The page follows the address: a new host means a new page, not the old printer's. A
        // page that never opened has no surface to navigate, so reopen it instead (D224), and
        // leaving the embedded Layer for a typed address needs a new engine too (D225).
        if was_layer
            || self
                .page
                .as_ref()
                .is_none_or(|page| page.failure().is_some())
        {
            self.restart_page(cx);
        } else if let Some(page) = self.page.as_mut() {
            page.navigate(&config.page_url());
        }
        self.device.files.clear();
        self.device.files_error = None;
        self.device_refresh(cx);
        cx.notify();
    }

    /// One refresh, on the background executor: the request may take two seconds, and a window
    /// that stops drawing for two seconds is worse than one that says `loading`.
    /// Presses one of the job controls: pause, resume or cancel, off the window's thread.
    ///
    /// The same shape as `device_refresh`: the socket call runs on the background executor and the
    /// window only takes the answer, because a printer that has stopped mid-answer must not stop
    /// the window (D148). The sentence it leaves behind is the printer's own when the printer
    /// refused - "Not printing" is a more useful thing to read than "failed" (D180).
    pub fn device_control(&mut self, action: printer::Control, cx: &mut Context<Self>) {
        let config = Config::load();
        if !config.configured() {
            self.device.failure = Some("no printer is configured".to_owned());
            cx.notify();
            return;
        }
        // One press at a time: a second Pause while the first is in flight would be two PAUSE
        // calls and two sentences about one job.
        if self.device.controlling {
            return;
        }
        self.device.controlling = true;
        self.device.control_note = None;
        cx.notify();
        let sent = cx.background_spawn(async move {
            printer::Link::new(config, printer::Http).control(action)
        });
        cx.spawn(async move |shell: gpui::WeakEntity<Shell>, cx| {
            let answer = sent.await;
            let _ = shell.update(cx, |shell, cx| {
                shell.device.controlling = false;
                shell.device.control_note = Some(match answer {
                    Ok(()) => action.done().to_owned(),
                    Err(reason) => reason,
                });
                cx.notify();
            });
            // The press changed the job, so the numbers on screen are stale by definition.
            let _ = shell.update(cx, |shell, cx| shell.device_refresh(cx));
        })
        .detach();
    }
    pub fn device_refresh(&mut self, cx: &mut Context<Self>) {
        if self.device.loading {
            return;
        }
        let config = Config::load();
        self.device.loading = true;
        let reach =
            cx.background_spawn(async move { printer::Link::new(config, printer::Http).reach() });
        cx.spawn(async move |shell: gpui::WeakEntity<Shell>, cx| {
            let reach = reach.await;
            let _ = shell.update(cx, |shell, cx| {
                shell.device.apply(reach);
                cx.notify();
            });
        })
        .detach();

        let config = Config::load();
        let listing =
            cx.background_spawn(async move { printer::Link::new(config, printer::Http).files() });
        cx.spawn(async move |shell: gpui::WeakEntity<Shell>, cx| {
            let listing = listing.await;
            let _ = shell.update(cx, |shell, _cx| match listing {
                Ok(files) => {
                    shell.device.files = files;
                    shell.device.files_error = None;
                }
                Err(reason) => {
                    shell.device.files.clear();
                    shell.device.files_error = Some(reason);
                }
            });
        })
        .detach();
    }

    /// The printer's own page, embedded (D152): spawn the helper, then pull a frame whenever the
    /// page has painted something new.
    pub(super) fn start_page(&mut self, cx: &mut Context<Self>) {
        let config = Config::load();
        if !config.page_layer && !config.configured() {
            self.page = None;
            self.page_frame = None;
            self.page_error = None;
            self.page_stopped = None;
            self.page_loading = false;
            return;
        }
        // The page is laid out at the panel's own size, which is only known once the canvas has
        // drawn once; until then the measured panel (D152) stands in.
        let panel = match self.page_bounds.get() {
            Some(bounds) => (
                f32::from(bounds.size.width).round().max(1.0) as u32,
                f32::from(bounds.size.height).round().max(1.0) as u32,
            ),
            None => nextlayer_page::PANEL,
        };
        let (mut page, placed) = if config.page_layer {
            // Layer has no URL of its own: its host runs the checkout in an offscreen compositor
            // and streams frames through the same bridge as the WebKit fallback (D225).
            self.page_zoom = 1.0;
            crate::page::Page::open_layer(&config.layer_embed_command(), panel)
        } else {
            let url = config.page_url();
            // The stored zoom, read once here rather than every tick (D168).
            self.page_zoom = config.page_zoom();
            crate::page::Page::open(&url, self.window_x11, panel)
        };
        // An embedded page (the WebKit helper on X11) is placed over the panel rather than drawn.
        self.page_placed = placed;
        // The first frame arrives a moment later; the screen shows the native panel until then,
        // which is honest (a blank rectangle would look broken). A page that never opened at all
        // puts its reason in `page_error`, which is what draws the failure panel instead of a
        // silent void (D223; the profile-in-use message is one of these).
        let failure = page.failure();
        self.page_error = failure.clone();
        self.page_stopped = None;
        self.page_loading = false;
        if let Some(failure) = failure {
            self.say(failure, cx);
        }
        // Nothing to draw yet: the first frame lands on the ticker's next turn.
        let _ = page.poll();
        self.page = Some(page);
        self.page_frame = None;
        self.start_page_ticker(cx);
        cx.notify();
    }

    /// Frames come at the helper's own pace (about 25 a second); this reads the frame file and
    /// only asks for a repaint when the pixels actually changed.
    fn start_page_ticker(&mut self, cx: &mut Context<Self>) {
        if self.page_ticking {
            return;
        }
        self.page_ticking = true;
        cx.spawn(async move |shell: gpui::WeakEntity<Shell>, cx| {
            let mut last_tick = std::time::Instant::now();
            // Ticks to skip after an expensive frame; see the writer below (D172).
            let mut backoff: u32 = 0;
            loop {
                // The screen should get a turn every 40 ms. A longer gap means something held the
                // window's thread; logging it turns "it froze" into a number with a timestamp
                // (D168).
                let stalled = last_tick.elapsed();
                // A diagnostic, off unless asked for: printed by default it filled the terminal
                // of every launch with one line a second, which reads as a fault where it is a
                // measurement (`NEXTLAYER_TRACE=1 next-layer-rust`) (D172).
                if stalled > std::time::Duration::from_millis(250)
                    && std::env::var_os("NEXTLAYER_TRACE").is_some()
                {
                    eprintln!("shell trace: the window's thread was held for {stalled:?}");
                }
                last_tick = std::time::Instant::now();
                // **Backing off from a stall we cannot see.** GPUI's own `is_visible()` answers
                // true for a window hidden behind another one on this seat — the compositor does
                // not tell an X11 client it is occluded — so a hidden window presented anyway and
                // stalled for about a second, once a second, for as long as it stayed hidden
                // (measured: 13 stalls in 14 s). What *can* be measured is the cost: a gap far
                // longer than the 40 ms tick means the last frame was expensive, so the next few
                // are not asked for. A visible window never stalls, so it never backs off.
                if stalled > std::time::Duration::from_millis(250) {
                    backoff = 8;
                } else if stalled < std::time::Duration::from_millis(120) && backoff > 0 {
                    backoff -= 1;
                }
                if backoff > 0 {
                    // Take the frame and drop it: the engine must not be left holding one.
                    let _ = shell.update(cx, |shell, _cx| {
                        if let Some(page) = shell.page.as_mut() {
                            let _ = page.poll_pixels();
                        }
                    });
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(40))
                        .await;
                    continue;
                }
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(40))
                    .await;
                let alive = shell
                    .update(cx, |shell, cx| {
                        let Some(page) = shell.page.as_mut() else {
                            return false;
                        };
                        // The page is laid out at the size it is drawn at, or its text is
                        // stretched: the bounds come from the canvas the frame is painted in.
                        if page.embedded() {
                            // The page is a child window: keep it exactly over the panel.
                            if let Some(bounds) = shell.page_bounds.get() {
                                let rect = (
                                    f32::from(bounds.origin.x).round() as i32,
                                    f32::from(bounds.origin.y).round() as i32,
                                    f32::from(bounds.size.width).round().max(1.0) as u32,
                                    f32::from(bounds.size.height).round().max(1.0) as u32,
                                );
                                if shell.page_placed != Some(rect) {
                                    page.place(rect.0, rect.1, rect.2, rect.3);
                                    shell.page_placed = Some(rect);
                                }
                            }
                        } else if let Some(bounds) = shell.page_bounds.get() {
                            let width = f32::from(bounds.size.width).round().max(1.0) as u32;
                            let height = f32::from(bounds.size.height).round().max(1.0) as u32;
                            let laid_out = page.size();
                            let wants =
                                laid_out.0.abs_diff(width) > 8 || laid_out.1.abs_diff(height) > 8;
                            // The size the page is laid out at, with **hysteresis**: the panel
                            // measures 430 one tick and 475 the next while a page animates, and
                            // resizing the engine for every wobble set off a relayout that
                            // produced the next measurement — a loop that cost the window its paint
                            // (measured: one frame a second, D169). So a size must hold still for
                            // 200 ms, and differ from the page by more than 8 px, to be applied.
                            const SETTLE: std::time::Duration =
                                std::time::Duration::from_millis(200);
                            const WOBBLE: u32 = 8;
                            let wanted = (width, height);
                            if wants && width > 100 && height > 100 {
                                if shell.page_resize.map(|(w, h, _)| (w, h)) != Some(wanted) {
                                    shell.page_resize = Some((width, height, 0));
                                    shell.page_resize_since = std::time::Instant::now();
                                }
                                let current = page.size();
                                let differs = current.0.abs_diff(width) > WOBBLE
                                    || current.1.abs_diff(height) > WOBBLE;
                                if differs && shell.page_resize_since.elapsed() >= SETTLE {
                                    page.resize(width, height);
                                    shell.page_resize_since = std::time::Instant::now();
                                }
                            } else {
                                shell.page_resize = None;
                            }
                        }
                        // The window's scale, applied whenever it changes: a page moved to a 2x
                        // monitor must lay its CSS out again, or it shows half a page at twice the
                        // size it should (D165).
                        // `NEXTLAYER_PAGE_SCALE` is the test hook: this seat is 1x, and a scale path
                        // nobody can exercise is a scale path nobody knows works (D165).
                        // The zoom the page should be drawn at. It is *cached* on the shell, set when
                        // the page opens and when someone changes it: reading and parsing the config
                        // file here meant a disk read 25 times a second on the window's own thread —
                        // a stutter for no reason (D168).
                        let zoom = shell.page_zoom;
                        if (page.zoom() - zoom).abs() > 0.01 {
                            page.set_zoom(zoom);
                        }
                        let scale = std::env::var("NEXTLAYER_PAGE_SCALE")
                            .ok()
                            .and_then(|value| value.parse::<f32>().ok())
                            .filter(|scale| *scale > 0.0)
                            .unwrap_or_else(|| shell.page_scale.get());
                        if (page.scale() - scale).abs() > f32::EPSILON {
                            page.set_scale(scale);
                        }
                        // One upload into the screen's own texture per frame. If there is no GPU
                        // handle yet (the very first frames, before the page area has been painted
                        // once) the picture stays as it was rather than flickering (D169).
                        //
                        // **Only when the window is shown.** A page frame nobody can see costs a
                        // present that stalls for about a second on this machine, once a second,
                        // for as long as the window stays behind another one (D172). The frame is
                        // taken and dropped either way, so the engine is never left holding one.
                        if let Some((width, height, pixels)) = page.poll_pixels()
                            && shell.page_shown.get()
                        {
                            upload_page_frame(
                                &shell.page_texture,
                                &shell.page_gpu,
                                (width, height),
                                &pixels,
                            );
                            cx.notify();
                        } else if let Some(frame) = page.poll() {
                            // The frame bridge (WebKit fallback and the embedded Layer host):
                            // its frames arrive as pictures, not as the texture CEF writes (D225).
                            shell.page_frame = Some(frame);
                            cx.notify();
                        }
                        // The page's own state, every tick: the loading word, the sentence for a
                        // failed load, and the one for a render process that died.
                        let loading = page.loading();
                        let error = page.load_error();
                        let stopped = page.stopped();
                        if shell.page_loading != loading
                            || shell.page_error != error
                            || shell.page_stopped != stopped
                        {
                            shell.page_loading = loading;
                            shell.page_error = error;
                            shell.page_stopped = stopped;
                            cx.notify();
                        }
                        // The popup: a picture and a place. Its place is only meaningful while the
                        // page says it is showing, and a closed list must not leave its pixels on
                        // the screen over the page.
                        let place = page.popup_place();
                        let fresh = page.poll_popup();
                        match (place, fresh, shell.page_popup.clone()) {
                            (Some(place), Some(image), _) => {
                                shell.page_popup = Some((image, place));
                                cx.notify();
                            }
                            (Some(place), None, Some((image, _))) => {
                                shell.page_popup = Some((image, place));
                            }
                            (None, _, Some(_)) => {
                                shell.page_popup = None;
                                cx.notify();
                            }
                            _ => {}
                        }
                        true
                    })
                    .unwrap_or(false);
                if !alive {
                    break;
                }
            }
            let _ = shell.update(cx, |shell, _| shell.page_ticking = false);
        })
        .detach();
    }

    /// A click on the page: window pixels to page pixels, using the bounds the image was drawn in.
    pub(super) fn page_click(
        &mut self,
        position: gpui::Point<gpui::Pixels>,
        cx: &mut Context<Self>,
    ) {
        let Some(bounds) = self.page_bounds.get() else {
            return;
        };
        let Some(page) = self.page.as_mut() else {
            return;
        };
        let width = f32::from(bounds.size.width).max(1.0);
        let height = f32::from(bounds.size.height).max(1.0);
        let laid_out = page.size();
        // Device pixels (the frame) → the page's CSS pixels, which is the space `page click` and
        // the engine both use. The zoom is the missing factor between them (D167).
        let zoom = page.zoom();
        let x = (f32::from(position.x) - f32::from(bounds.origin.x)) * (laid_out.0 as f32 / width)
            / zoom;
        let y = (f32::from(position.y) - f32::from(bounds.origin.y)) * (laid_out.1 as f32 / height)
            / zoom;
        if std::env::var_os("NEXTLAYER_PAGE_TRACE").is_some() {
            eprintln!(
                "page trace: click at ({}, {}) -> page ({x}, {y}) of {laid_out:?}, bounds {:?}",
                f32::from(position.x),
                f32::from(position.y),
                bounds
            );
        }
        if x < 0.0 || y < 0.0 || x > laid_out.0 as f32 || y > laid_out.1 as f32 {
            return;
        }
        page.click(x, y);
        cx.notify();
    }

    /// Qt's five-second timer, only while the screen is visible. A refresh with nothing typed and
    /// nothing stored answers without touching the network (see `printer::Link::reach`).
    fn start_device_ticker(&mut self, cx: &mut Context<Self>) {
        if self.device_ticking {
            return;
        }
        self.device_ticking = true;
        // One loop for the window's life. It used to exit when the screen closed, and the flag that
        // said "running" could still be set when the screen was reopened a moment later, so the
        // reopened screen never refreshed again. A timer that does nothing while the screen is shut
        // is cheaper than that bug.
        cx.spawn(async move |shell: gpui::WeakEntity<Shell>, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(5))
                    .await;
                if shell
                    .update(cx, |shell, cx| {
                        if shell.device_open {
                            shell.device_refresh(cx);
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }

    /// Typing in the address field. Enter connects, Escape leaves it, printable characters are the
    /// address — the same reduced key handling `TextField` gives every other field.
    pub(super) fn device_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        if !self.device_open || !self.device_focused {
            return;
        }
        match crate::text_field::typed(event) {
            crate::text_field::Typed::Character(character) => {
                // An address is host characters only: no spaces, nothing a URL would escape.
                if character.is_ascii_graphic() {
                    self.device.field.push(character, |_| true);
                }
            }
            crate::text_field::Typed::Backspace => {
                self.device.field.backspace();
            }
            crate::text_field::Typed::Accept => {
                let address = self.device.field.text().to_owned();
                self.device_connect(address, cx);
            }
            crate::text_field::Typed::Cancel => {
                self.device_focused = false;
                self.device.field.set(Config::load().host);
            }
            crate::text_field::Typed::Other => {}
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_typed_address_with_a_path_reaches_the_page_whole() {
        // This is how a page this application knows nothing about gets shown — a second front end,
        // a camera, a local server. Qt gives its web view exactly what was typed (D171).
        let layer = page_address_for_typed("10.0.0.22/layer/", "10.0.0.22", "");
        assert_eq!(layer.as_deref(), Some("http://10.0.0.22/layer/"));
        let fluid = page_address_for_typed("http://10.0.0.22/?_fl=fluid", "10.0.0.22", "");
        assert_eq!(fluid.as_deref(), Some("http://10.0.0.22/?_fl=fluid"));
        // A port the person typed is where the page is, not where the API is.
        let local = page_address_for_typed("127.0.0.1:18093/layer", "127.0.0.1", "18093");
        assert_eq!(local.as_deref(), Some("http://127.0.0.1:18093/layer"));
        // A bare host carries no page address: the host, the port and the chosen front end make it.
        assert_eq!(page_address_for_typed("10.0.0.22", "10.0.0.22", ""), None);
        assert_eq!(
            page_address_for_typed("10.0.0.22:7125", "10.0.0.22", "7125"),
            None
        );
        assert_eq!(page_address_for_typed("   ", "10.0.0.22", ""), None);
    }
    #[test]
    fn an_address_is_read_the_way_qt_reads_it() {
        // `DeviceView.normalized()`: a scheme and a trailing slash are noise, a typed port is kept,
        // and a bare host is the printer with Moonraker's port filled in later.
        assert_eq!(
            split_address("10.0.0.22"),
            Some(("10.0.0.22".to_owned(), String::new()))
        );
        assert_eq!(
            split_address(" http://voron.local:7126/ "),
            Some(("voron.local".to_owned(), "7126".to_owned()))
        );
        assert_eq!(
            split_address("voron.local/?_fl=fluid"),
            Some(("voron.local".to_owned(), String::new()))
        );
        assert_eq!(split_address("   "), None);
        // A colon that is not a port is part of the address, not a port.
        assert_eq!(
            split_address("voron:printer"),
            Some(("voron:printer".to_owned(), String::new()))
        );
    }

    #[test]
    fn the_field_opens_on_the_printer_that_is_stored() {
        let mut device = DeviceState::default();
        let config = Config {
            host: "voron.local".to_owned(),
            ..Config::default()
        };
        device.seed(&config);
        assert_eq!(device.field.text(), "voron.local");
        // Typing is not overwritten by the next re-render.
        device.field.set("10.0.0.22");
        device.seed(&config);
        assert_eq!(device.field.text(), "10.0.0.22");
    }

    #[test]
    fn a_failed_refresh_keeps_the_numbers_it_had_and_says_why() {
        // A host that blinks must not blank the panel: the line says what happened, the
        // temperatures stay until there are new ones (Qt's page keeps its last render too).
        let mut device = DeviceState::default();
        let status = Status {
            state: "printing".to_owned(),
            filename: "3DBenchy.gcode".to_owned(),
            progress: 0.5,
            bed: 60.0,
            nozzle: 210.0,
        };
        device.apply(Reach {
            line: status.line(),
            status: Some(status.clone()),
            failure: None,
        });
        assert_eq!(device.status, Some(status));

        device.apply(Reach {
            line: "voron.local did not answer".to_owned(),
            status: None,
            failure: Some("connection refused".to_owned()),
        });
        assert_eq!(device.status.clone().unwrap().nozzle, 210.0);
        assert_eq!(device.failure.as_deref(), Some("connection refused"));
        assert!(!device.loading);
    }

    #[test]
    fn a_size_reads_as_a_person_writes_it() {
        assert_eq!(size_text(512), "512 B");
        assert_eq!(size_text(3 * 1024), "3 KiB");
        assert_eq!(size_text(5 * 1024 * 1024), "5.0 MiB");
    }

    #[test]
    fn the_file_list_is_read_from_moonraker_s_array() {
        let body = r#"{"result":[
            {"path":"3DBenchy.gcode","size":4269646,"modified":1.0},
            {"path":"cube.gcode","size":2048,"modified":2.0}
        ],"count":2}"#;
        let files = crate::printer::files_from_reply(body).expect("two files");
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].path, "3DBenchy.gcode");
        assert_eq!(files[1].size, 2048);
        assert!(crate::printer::files_from_reply("not json").is_err());
    }
}
