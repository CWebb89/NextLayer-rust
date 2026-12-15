// SPDX-License-Identifier: AGPL-3.0-or-later
//! The footer strip Qt draws under the workspace.

use super::*;

impl Shell {
    /// What the toast is saying: a transient notice, or nothing.
    pub(super) fn toast_text(&self) -> Option<String> {
        self.notice.clone()
    }
}

impl Shell {
    /// The Qt application's footer: 64 px in every mode, above a hairline, empty until there
    /// is something to say (D57).
    ///
    /// Left is the status or the last slice's cost, right is the layer the preview is showing.
    /// The slice button is not here: it lives in the strip over the viewport, where this
    /// application put it when it believed Qt had no footer (D55, corrected by D57).
    pub(super) fn footer(&self, cx: &Context<Self>) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        let (slice_text, error) = self.slice.read(cx).footer_line(cx);
        // A transient notice outranks the last slice's cost, as Qt's `FooterBar.statusText`
        // does; a file on its way to the printer comes next: it is happening now, and it is the
        // only thing in the window that can fail on another machine (D150). The notice used to
        // float in the viewport's corner over the selection card (D211).
        let notice = self.toast_text();
        let upload = self.upload_line();
        let fraction = self.upload_fraction();
        let (text, error) = match (notice, upload) {
            (Some(notice), _) => (notice, false),
            (None, Some(upload)) => (upload, false),
            (None, None) => (slice_text, error),
        };
        let layer_z = self.preview.read(cx).top_layer_z();
        div()
            .flex_none()
            .w_full()
            .h(px(Metrics::FOOTER_HEIGHT))
            .flex()
            .items_center()
            .gap(px(12.0))
            .px(px(Metrics::PANEL_PADDING))
            .bg(rgb(palette.surface))
            .border_t_1()
            .border_color(rgb(palette.edge))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_size(px(TypeScale::CAPTION))
                    // Qt draws this line bold: it is the one sentence a person reads after a
                    // slice, at 14 px in a 64 px row.
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(rgb(if error {
                        palette.error
                    } else {
                        palette.text_dim
                    }))
                    .child(text),
            )
            // The bar sits beside the sentence, at the same height as the text: a footer that
            // grows a second row pushes the plate up by 8 px mid-slice.
            .when(self.upload.is_some(), |row| {
                row.child(
                    div()
                        .flex_none()
                        .w(px(160.0))
                        .h(px(6.0))
                        .rounded(px(3.0))
                        .bg(rgb(palette.surface_high))
                        .child(
                            div()
                                .h(px(6.0))
                                .rounded(px(3.0))
                                .bg(rgb(palette.primary))
                                .w(relative(fraction)),
                        ),
                )
            })
            .child(
                div()
                    .w(px(92.0))
                    .whitespace_nowrap()
                    .text_align(gpui::TextAlign::Right)
                    .text_size(px(TypeScale::CAPTION))
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(rgb(palette.text))
                    // Only when there are layers: an empty cell says "no preview" better than
                    // `0.00 mm Z` does.
                    .when_some(layer_z, |cell, z| cell.child(format!("{z:.2} mm Z"))),
            )
    }
}
