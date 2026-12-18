// SPDX-License-Identifier: AGPL-3.0-or-later
//! The application's look: palette, metrics and type.
//!
//! Three sources, in the order that serves both the owner and a stranger:
//!
//! 1. **matugen** — the owner themes the whole desktop with it, and it writes MD3 role
//!    palettes as JSON (`~/.cache/matugen/<name>-colors.json`). If we can find one, this
//!    application follows the wallpaper like everything else on the machine.
//! 2. **Five built-in schemes** — Catppuccin, Nord, Gruvbox, Dracula and Tokyo Night —
//!    for anyone whose desktop is not matugen-themed. Published palettes, hand-mapped
//!    onto the same tokens.
//! 3. The Qt NextLayer's MD3 defaults (a warm brown-black with a peach accent), which is
//!    what "matugen" *was* the last time it ran, and what we use when there is no file.
//!
//! Metrics and the type scale come from the Qt application's own
//! `theme/{Metrics,Type}.qml`, so a panel here lines up with a panel there: 56 px
//! header, 64 px footer, 514 px side panel, radii 8/13/17, JetBrains Mono Nerd Font
//! Mono at 14/16/18/19/22.
//!
//! The chosen scheme is remembered in `~/.config/nextlayer-rust/ui.conf`, and
//! `NEXTLAYER_THEME` overrides everything for one run.

use std::path::{Path, PathBuf};

use gpui::{App, Global};

/// The typeface the Qt application uses, and that this machine has installed.
pub const FONT_FAMILY: &str = "JetBrainsMono Nerd Font Mono";

/// Structural tokens, from the Qt NextLayer's `Metrics.qml`.
pub struct Metrics;

impl Metrics {
    /// Padding inside a panel.
    pub const PANEL_PADDING: f32 = 22.0;
    /// Gap between a panel and the window edge.
    pub const SPACING: f32 = 8.0;
    pub const RADIUS_SMALL: f32 = 8.0;
    pub const RADIUS_MEDIUM: f32 = 13.0;
    pub const CONTROL_HEIGHT: f32 = 38.0;
    pub const ROW_HEIGHT: f32 = 40.0;
    pub const CONTROL_PADDING_X: f32 = 16.0;
    pub const HEADER_HEIGHT: f32 = 56.0;
    /// The Qt application's footer: 64 px in every mode, empty until there is something to
    /// say (D57). It carries the status and the last slice's cost, not the slice button — the
    /// button lives in the strip over the viewport.
    pub const FOOTER_HEIGHT: f32 = 64.0;
    /// The settings sidebar's width, from the Qt application's `Metrics.settingsWidth`.
    ///
    /// A narrower one cuts labels (`Default extrusion width`) that the Qt application shows
    /// in full, and the width is what makes the sidebar a real second column rather than a
    /// squeezed one. A person may drag it narrower or wider and the width is remembered; this is
    /// the width it starts at (D185).
    #[allow(dead_code)]
    pub const SETTINGS_WIDTH: f32 = DEFAULT_PANEL_WIDTH;
    /// Never let the panels squeeze the viewport below this.
    pub const VIEWPORT_MIN_WIDTH: f32 = 240.0;
}

/// Type sizes, from the Qt NextLayer's `Type.qml` (pixels).
pub struct TypeScale;

impl TypeScale {
    pub const CAPTION: f32 = 14.0;
    pub const SMALL: f32 = 16.0;
    pub const BODY: f32 = 18.0;
    pub const TITLE: f32 = 19.0;
    pub const HEADING: f32 = 22.0;
}

/// A colour scheme. `Matugen` is whatever matugen last generated; `NextLayer` is the Qt
/// application's own palette, which is what this application wears unless somebody asks for
/// something else.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scheme {
    NextLayer,
    Matugen,
    Catppuccin,
    Nord,
    Gruvbox,
    Dracula,
    TokyoNight,
}

impl Scheme {
    /// Every scheme, in the order the selector cycles them.
    pub const ALL: [Scheme; 7] = [
        Scheme::NextLayer,
        Scheme::Matugen,
        Scheme::Catppuccin,
        Scheme::Nord,
        Scheme::Gruvbox,
        Scheme::Dracula,
        Scheme::TokyoNight,
    ];

    /// What the header button says.
    pub fn label(self) -> &'static str {
        match self {
            Scheme::NextLayer => "NextLayer",
            Scheme::Matugen => "System (matugen)",
            Scheme::Catppuccin => "Catppuccin",
            Scheme::Nord => "Nord",
            Scheme::Gruvbox => "Gruvbox",
            Scheme::Dracula => "Dracula",
            Scheme::TokyoNight => "Tokyo Night",
        }
    }

    /// The stable name written to the config file.
    pub fn slug(self) -> &'static str {
        match self {
            Scheme::NextLayer => "nextlayer",
            Scheme::Matugen => "matugen",
            Scheme::Catppuccin => "catppuccin",
            Scheme::Nord => "nord",
            Scheme::Gruvbox => "gruvbox",
            Scheme::Dracula => "dracula",
            Scheme::TokyoNight => "tokyo-night",
        }
    }

    /// Reads a slug back, so a config file cannot name a scheme that does not exist.
    pub fn from_slug(slug: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|scheme| scheme.slug() == slug.trim())
    }

    /// The next scheme, for a one-button selector.
    pub fn next(self) -> Self {
        let index = Self::ALL
            .iter()
            .position(|scheme| *scheme == self)
            .unwrap_or(0);
        Self::ALL[(index + 1) % Self::ALL.len()]
    }

    /// The colours for this scheme. `Matugen` reads the generated palette and falls back
    /// to the Qt application's defaults when none is there.
    pub fn palette(self) -> Palette {
        match self {
            // The Qt application's compiled-in MD3 palette. Having it as a scheme of its own
            // is what lets this application look like that one with no matugen template
            // installed, which is the state this machine is in.
            Scheme::NextLayer => Palette::nextlayer_default(),
            Scheme::Matugen => matugen_palette().unwrap_or_else(Palette::nextlayer_default),
            Scheme::Catppuccin => Palette::catppuccin(),
            Scheme::Nord => Palette::nord(),
            Scheme::Gruvbox => Palette::gruvbox(),
            Scheme::Dracula => Palette::dracula(),
            Scheme::TokyoNight => Palette::tokyo_night(),
        }
    }
}

/// The viewport's three tones, measured off a live OrcaSlicer window.
///
/// The owner has asked repeatedly for the viewport to look like OrcaSlicer's, and says exactly
/// what is wrong when it does not ("black", "grey", "very dark"). Sampling the reference and
/// using its numbers ends that loop: hex, so a later capture can be compared against them.
///
/// Measured with `pi-shot app orca` on this machine, 2026-12-10, on a fresh OrcaSlicer window:
/// the canvas is `(84,84,90)`, the bed's face `(53,53,59)`, the grid `(64,64,72)`. Note the
/// relationship - Orca's bed is *darker* than its canvas, which is the opposite of a plate
/// lifted above a near-black stage, and is why the first attempt at this read as a grey slab on
/// a black hole. An earlier capture of the same application measured `(36,36,40)` behind it;
/// that was a different state of Orca (its preview canvas), not a second reference.
///
/// The plate constant sits one step below the measured `0x35353b` (D209): the grain and the
/// grid lines lift the rendered mean by several levels, and at the measured value the plate read
/// lighter than Orca's beside it.
pub const ORCA_CANVAS: u32 = 0x54545a;
pub const ORCA_PLATE: u32 = 0x2f2f35;
pub const ORCA_GRID: u32 = 0x404048;
/// The colours one frame uses. Hex, `0xRRGGBB`, so the values can be compared in tests
/// and printed in a bug report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    pub background: u32,
    pub surface: u32,
    pub surface_low: u32,
    pub surface_container: u32,
    pub surface_high: u32,
    pub text: u32,
    pub text_dim: u32,
    /// `Colors.textTertiary`: the variant text at 70 %, for inactive labels and placeholders.
    pub text_tertiary: u32,
    pub text_muted: u32,
    pub edge: u32,
    pub edge_strong: u32,
    pub primary: u32,
    pub on_primary: u32,
    pub success: u32,
    pub error: u32,
}

impl Palette {
    /// `Colors.hoverFill` — the surface text at `alpha`, for a card that tints what is under it.
    pub fn hover_tint(palette: &Palette, alpha: f32) -> u32 {
        let channel = |colour: u32, shift: u32| (colour >> shift) & 0xff;
        let mix = |shift: u32| {
            let text = channel(palette.text, shift) as f32;
            let surface = channel(palette.surface, shift) as f32;
            (surface + (text - surface) * alpha).round() as u32
        };
        (mix(16) << 16) | (mix(8) << 8) | mix(0)
    }

    /// Builds a palette from three anchors — background, surface text and accent — and
    /// derives the rest, so five schemes cannot drift apart in how they are structured.
    fn new(background: u32, text: u32, primary: u32, success: u32, error: u32) -> Self {
        Self {
            background,
            surface: background,
            surface_low: mix(background, 0x000000, 0.18),
            surface_container: mix(background, text, 0.06),
            surface_high: mix(background, text, 0.11),
            text,
            text_dim: mix(text, background, 0.32),
            text_tertiary: mix(mix(text, background, 0.32), background, 0.30),
            text_muted: mix(text, background, 0.58),
            edge: mix(background, text, 0.22),
            edge_strong: mix(background, text, 0.42),
            primary,
            on_primary: background,
            success,
            error,
        }
    }

    /// The Qt NextLayer's compiled-in MD3 defaults (warm brown-black, peach accent).
    fn nextlayer_default() -> Self {
        Self {
            background: 0x1a110e,
            surface: 0x1a110e,
            surface_low: 0x231a16,
            surface_container: 0x271e1a,
            surface_high: 0x322824,
            text: 0xf1dfd9,
            text_dim: 0xd8c2ba,
            text_tertiary: mix(0xd8c2ba, 0x1a110e, 0.30),
            text_muted: mix(0xd8c2ba, 0x1a110e, 0.58),
            edge: 0x53433e,
            edge_strong: 0xa08d86,
            primary: 0xffb597,
            on_primary: 0x552107,
            success: 0x4ade80,
            error: 0xffb4ab,
        }
    }

    /// The 3D view's clear colour, as wgpu wants it.
    ///
    /// The Qt application does not paint its viewport black: `viewportBackground` is
    /// `mix(surfaceVariant, outline, 0.25)`, a warm grey that belongs to the same palette as
    /// the panels. A black canvas against brown panels reads as two different applications.
    pub fn viewport(&self) -> [f32; 3] {
        rgb_components(self.viewport_hex())
    }

    /// The canvas as hex, from OrcaSlicer's own viewport.
    ///
    /// Measured off a live OrcaSlicer window on this machine: the canvas is `(84,84,90)`, the bed's
    /// face `(53,53,59)`, the grid `(64,64,72)`. Those three are the reference the owner keeps
    /// pointing at, so they are the values, not a formula that lands near them: a derived canvas
    /// came out black, then lighter than the plate, and each version was wrong in a new way
    /// (D191, D192).
    fn viewport_hex(&self) -> u32 {
        ORCA_CANVAS
    }

    /// The plate face, one step above the canvas as it is in OrcaSlicer.
    pub fn plate(&self) -> u32 {
        ORCA_PLATE
    }

    /// The plate edge, darker than its face so the plate reads as a solid.
    pub fn plate_side(&self) -> [f32; 3] {
        rgb_components(mix(ORCA_PLATE, 0x000000, 0.35))
    }

    /// The grid: OrcaSlicer's line colour, which is the plate lifted about 36 levels.
    pub fn grid(&self) -> [f32; 3] {
        rgb_components(ORCA_GRID)
    }
    /// The dim text colour as components, for a caller mixing in linear space.
    pub fn text_dim_components(&self) -> [f32; 3] {
        rgb_components(self.text_dim)
    }

    fn catppuccin() -> Self {
        // Catppuccin Mocha.
        Self::new(0x1e1e2e, 0xcdd6f4, 0x89b4fa, 0xa6e3a1, 0xf38ba8)
    }

    fn nord() -> Self {
        // Nord: Polar Night background, Snow Storm text, Frost accent.
        Self::new(0x2e3440, 0xeceff4, 0x88c0d0, 0xa3be8c, 0xbf616a)
    }

    fn gruvbox() -> Self {
        // Gruvbox dark: hard background, light fg, orange accent.
        Self::new(0x282828, 0xebdbb2, 0xd79921, 0xb8bb26, 0xfb4934)
    }

    fn dracula() -> Self {
        Self::new(0x282a36, 0xf8f8f2, 0xbd93f9, 0x50fa7b, 0xff5555)
    }

    fn tokyo_night() -> Self {
        Self::new(0x1a1b26, 0xc0caf5, 0x7aa2f7, 0x9ece6a, 0xf7768e)
    }

    /// A palette from matugen's MD3 roles, which use different names for the same ideas.
    fn from_md3(roles: &Md3Roles) -> Self {
        let background = roles.background;
        let text = roles.surface_text;
        Self {
            background,
            surface: roles.surface,
            surface_low: roles.surface_container_low,
            surface_container: roles.surface_container,
            surface_high: roles.surface_container_high,
            text,
            text_dim: roles.surface_variant_text,
            text_tertiary: mix(roles.surface_variant_text, background, 0.30),
            text_muted: mix(roles.surface_variant_text, background, 0.58),
            edge: roles.outline_variant,
            edge_strong: roles.outline,
            primary: roles.primary,
            on_primary: roles.primary_text,
            success: 0x4ade80,
            error: roles.error,
        }
    }
}

/// The MD3 roles this application reads out of a matugen palette.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Md3Roles {
    pub background: u32,
    pub surface: u32,
    pub surface_container_low: u32,
    pub surface_container: u32,
    pub surface_container_high: u32,
    pub surface_text: u32,
    pub surface_variant_text: u32,
    pub outline: u32,
    pub outline_variant: u32,
    pub primary: u32,
    pub primary_text: u32,
    pub error: u32,
}

impl Md3Roles {
    /// Reads the roles out of matugen's JSON with missing keys falling back to the
    /// Qt application's defaults: a palette half-present is still a palette.
    pub fn from_json(json: &str) -> Self {
        let defaults = Palette::nextlayer_default();
        let read = |key: &str, fallback: u32| json_color(json, key).unwrap_or(fallback);
        Self {
            background: read("background", defaults.background),
            surface: read("surface", defaults.surface),
            surface_container_low: read("surfaceContainerLow", defaults.surface_low),
            surface_container: read("surfaceContainer", defaults.surface_container),
            surface_container_high: read("surfaceContainerHigh", defaults.surface_high),
            surface_text: read("surfaceText", defaults.text),
            surface_variant_text: read("surfaceVariantText", defaults.text_dim),
            outline: read("outline", defaults.edge_strong),
            outline_variant: read("outlineVariant", defaults.edge),
            primary: read("primary", defaults.primary),
            primary_text: read("primaryText", defaults.on_primary),
            error: read("error", defaults.error),
        }
    }
}

/// The whole look for one frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    pub scheme: Scheme,
    pub palette: Palette,
}

impl Global for Theme {}

impl Default for Theme {
    fn default() -> Self {
        Self::new(Scheme::NextLayer)
    }
}

impl Theme {
    pub fn new(scheme: Scheme) -> Self {
        Self {
            scheme,
            palette: scheme.palette(),
        }
    }

    /// The theme to start with: `NEXTLAYER_THEME`, else the saved choice, else matugen if
    /// this machine has a palette for us, else the Qt application's own palette.
    ///
    /// That last fallback used to be Catppuccin, which is most of why this application did
    /// not look like the program it replaces: blue-violet against NextLayer's warm
    /// brown-black and peach. Looking like NextLayer is the default now; the other schemes
    /// are something a person chooses.
    pub fn load() -> Self {
        if let Some(scheme) = std::env::var("NEXTLAYER_THEME")
            .ok()
            .and_then(|value| Scheme::from_slug(&value))
        {
            return Self::new(scheme);
        }
        if let Some(scheme) = config_get("theme").as_deref().and_then(Scheme::from_slug) {
            return Self::new(scheme);
        }
        if matugen_path().is_some_and(|path| path.is_file()) {
            return Self::new(Scheme::Matugen);
        }
        Self::new(Scheme::NextLayer)
    }

    /// Remembers the scheme for the next run. Failure is not an error worth a dialog:
    /// the application keeps working with the theme it has.
    pub fn save(&self) {
        config_set("theme", self.scheme.slug());
    }

    /// Writes the choice to an explicit file, which is what the tests use instead of
    /// touching the real config.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn save_to(&self, path: &Path) {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(path, format!("theme={}\n", self.scheme.slug()));
    }

    /// The theme for this frame, defaulting when no window set one (tests, first frame).
    pub fn current(cx: &App) -> Self {
        cx.try_global::<Theme>().cloned().unwrap_or_default()
    }
}

/// `~/.config/nextlayer-rust/ui.conf`.
pub fn config_path() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
        .unwrap_or_else(|| PathBuf::from(".config"))
        .join("nextlayer-rust")
        .join("ui.conf")
}

/// The matugen palette this application reads: `$NEXTLAYER_PALETTE`, else the file a
/// matugen template writes for us.
pub fn matugen_path() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("NEXTLAYER_PALETTE") {
        return Some(PathBuf::from(path));
    }
    let cache = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))?;
    Some(cache.join("matugen").join("nextlayer-colors.json"))
}

/// The palette matugen generated for us, if there is one.
fn matugen_palette() -> Option<Palette> {
    let path = matugen_path()?;
    let json = std::fs::read_to_string(&path).ok()?;
    Some(Palette::from_md3(&Md3Roles::from_json(&json)))
}

/// One key out of `~/.config/nextlayer-rust/ui.conf`.
pub fn config_get(key: &str) -> Option<String> {
    let text = std::fs::read_to_string(config_path()).ok()?;
    text.lines()
        .filter_map(|line| line.split_once('='))
        .find(|(name, _)| name.trim() == key)
        .map(|(_, value)| value.trim().to_owned())
}

/// Sets one key in `~/.config/nextlayer-rust/ui.conf`, keeping the others.
///
/// The theme and the last preset selection live in the same file, and either can be written
/// without the other: rewriting the whole file would silently forget what was not written.
pub fn config_set(key: &str, value: &str) {
    let path = config_path();
    let mut lines: Vec<String> = std::fs::read_to_string(&path)
        .map(|text| text.lines().map(str::to_owned).collect())
        .unwrap_or_default();
    let entry = format!("{key}={value}");
    match lines.iter_mut().find(|line| {
        line.split_once('=')
            .is_some_and(|(name, _)| name.trim() == key)
    }) {
        Some(line) => *line = entry,
        None => lines.push(entry),
    }
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(&path, lines.join("\n") + "\n");
}

/// Qt's `minPanelWidth` / `maxPanelWidth`: how narrow and how wide the docked sidebar may be
/// dragged (`main.qml:25-26`).
pub const PANEL_MIN_WIDTH: f32 = 320.0;
pub const PANEL_MAX_WIDTH: f32 = 680.0;

/// The width Qt designs the panel at (`Metrics.settingsWidth`), and what a double-click
/// on the grip returns it to.
pub const DEFAULT_PANEL_WIDTH: f32 = 514.0;

/// Whether the settings sidebar docks on the left. Qt's own default is the right
/// (`panelOnLeft: false`); this application has always docked it on the left, so that is the
/// default here and the switch is in Preferences, which is where Qt puts it too (D185).
pub fn panel_on_left() -> bool {
    config_get("panel_left")
        .map(|value| value.trim() != "0")
        .unwrap_or(true)
}

/// Stores that choice.
pub fn set_panel_on_left(left: bool) {
    config_set("panel_left", if left { "1" } else { "0" });
}

/// The docked sidebar's width, clamped to the range the grip may drag it through.
pub fn panel_width() -> f32 {
    config_get("panel_width")
        .and_then(|value| value.trim().parse::<f32>().ok())
        .filter(|width| width.is_finite())
        .map(|width| width.clamp(PANEL_MIN_WIDTH, PANEL_MAX_WIDTH))
        .unwrap_or(DEFAULT_PANEL_WIDTH)
}

/// Stores it.
pub fn set_panel_width(width: f32) {
    config_set(
        "panel_width",
        &format!("{:.0}", width.clamp(PANEL_MIN_WIDTH, PANEL_MAX_WIDTH)),
    );
}
/// How long a said sentence stays in the viewport's toast, in seconds.
///
/// Qt's `statusTimer` interval is 6 000 ms (`main.qml:1035`) and its Preferences has a slider
/// from 2 to 20 seconds; this reads the same setting, defaulting to Qt's number.
pub fn status_seconds() -> f64 {
    config_get("status_seconds")
        .and_then(|value| value.trim().parse::<f64>().ok())
        .filter(|value| (2.0..=20.0).contains(value))
        .unwrap_or(6.0)
}

/// Stores that setting, clamped to the range Qt's Preferences slider draws.
pub fn set_status_seconds(seconds: f64) {
    config_set(
        "status_seconds",
        &format!("{:.0}", seconds.clamp(2.0, 20.0)),
    );
}

/// Whether the build plate is drawn in the viewport (Qt's `showBedPlate`, default true).
pub fn show_bed_plate() -> bool {
    config_get("show_bed")
        .map(|value| value.trim() != "0")
        .unwrap_or(true)
}

pub fn set_show_bed_plate(show: bool) {
    config_set("show_bed", if show { "1" } else { "0" });
}

/// Whether the bed's grid is drawn (Qt's `showGrid`, default true).
pub fn show_grid() -> bool {
    config_get("show_grid")
        .map(|value| value.trim() != "0")
        .unwrap_or(true)
}

pub fn set_show_grid(show: bool) {
    config_set("show_grid", if show { "1" } else { "0" });
}

/// Whether the camera's vertical field of view, in degrees (Qt's `fieldOfView`,
/// default 45, slider 20–80 in 1° steps).
pub fn field_of_view_deg() -> f32 {
    config_get("field_of_view")
        .and_then(|value| value.trim().parse::<f32>().ok())
        .filter(|value| value.is_finite())
        .map(|value| value.clamp(20.0, 80.0))
        .unwrap_or(45.0)
}

pub fn set_field_of_view_deg(degrees: f32) {
    config_set(
        "field_of_view",
        &format!("{:.0}", degrees.clamp(20.0, 80.0)),
    );
}

/// Whether a setting change re-slices once a plate has been sliced once (Qt's `autoslice`).
pub fn autoslice() -> bool {
    config_get("autoslice")
        .map(|value| value.trim() == "1")
        .unwrap_or(false)
}

pub fn set_autoslice(enabled: bool) {
    config_set("autoslice", if enabled { "1" } else { "0" });
}

/// The unit lengths are shown in. The engine, presets and project files stay in
/// millimetres; this is the editor boundary's display unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LengthUnit {
    Millimetres,
    Inches,
}

impl LengthUnit {
    pub const ALL: [LengthUnit; 2] = [LengthUnit::Millimetres, LengthUnit::Inches];

    pub fn label(self) -> &'static str {
        match self {
            LengthUnit::Millimetres => "mm",
            LengthUnit::Inches => "inch",
        }
    }

    pub fn suffix(self) -> &'static str {
        match self {
            LengthUnit::Millimetres => "mm",
            LengthUnit::Inches => "in",
        }
    }

    pub fn decimals(self) -> usize {
        match self {
            LengthUnit::Millimetres => 2,
            LengthUnit::Inches => 4,
        }
    }

    pub fn to_display(self, millimetres: f64) -> f64 {
        match self {
            LengthUnit::Millimetres => millimetres,
            LengthUnit::Inches => millimetres / 25.4,
        }
    }

    pub fn to_millimetres(self, value: f64) -> f64 {
        match self {
            LengthUnit::Millimetres => value,
            LengthUnit::Inches => value * 25.4,
        }
    }

    pub fn from_slug(slug: &str) -> Option<Self> {
        match slug.trim().to_ascii_lowercase().as_str() {
            "mm" => Some(LengthUnit::Millimetres),
            "in" | "inch" => Some(LengthUnit::Inches),
            _ => None,
        }
    }

    pub fn slug(self) -> &'static str {
        match self {
            LengthUnit::Millimetres => "mm",
            LengthUnit::Inches => "inch",
        }
    }
}

/// The saved display unit (Qt's `Units.system`, default mm).
pub fn units() -> LengthUnit {
    config_get("units")
        .and_then(|value| LengthUnit::from_slug(&value))
        .unwrap_or(LengthUnit::Millimetres)
}

pub fn set_units(unit: LengthUnit) {
    config_set("units", unit.slug());
}

/// `theme=<slug>` out of a config file's text, for the tests that check the format.
#[cfg_attr(not(test), allow(dead_code))]
fn scheme_from_config(text: &str) -> Option<Scheme> {
    text.lines()
        .filter_map(|line| line.split_once('='))
        .find(|(key, _)| key.trim() == "theme")
        .and_then(|(_, value)| Scheme::from_slug(value))
}

/// The `"key": "#rrggbb"` value for `key` in a flat JSON object.
///
/// A twenty-line reader rather than a JSON dependency: the file matugen writes is flat,
/// and a dependency bought for this would be a dependency to keep updated forever.
fn json_color(json: &str, key: &str) -> Option<u32> {
    let needle = format!("\"{key}\"");
    let start = json.find(&needle)? + needle.len();
    let rest = &json[start..];
    let colon = rest.find(':')?;
    let rest = rest[colon + 1..].trim_start();
    let hash = rest.find('#')?;
    let digits: String = rest[hash + 1..]
        .chars()
        .take_while(|character| character.is_ascii_hexdigit())
        .collect();
    if digits.len() != 6 {
        return None;
    }
    u32::from_str_radix(&digits, 16).ok()
}

/// One hex colour as the three floats a GPU clear wants, in the same 0..=1 scale, so the
/// 3D canvas and the panels are painted from one palette rather than two.
fn rgb_components(colour: u32) -> [f32; 3] {
    [
        ((colour >> 16) & 0xff) as f32 / 255.0,
        ((colour >> 8) & 0xff) as f32 / 255.0,
        (colour & 0xff) as f32 / 255.0,
    ]
}

/// Blends `b` into `a` by `amount` (0 = a, 1 = b), per channel.
fn mix(a: u32, b: u32, amount: f32) -> u32 {
    let amount = amount.clamp(0.0, 1.0);
    let channel = |shift: u32| -> u32 {
        let a = ((a >> shift) & 0xff) as f32;
        let b = ((b >> shift) & 0xff) as f32;
        ((a * (1.0 - amount) + b * amount).round() as u32).min(255)
    };
    (channel(16) << 16) | (channel(8) << 8) | channel(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(colour: u32) -> f32 {
        let channel = |shift: u32| {
            let value = ((colour >> shift) & 0xff) as f32 / 255.0;
            if value <= 0.03928 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
    }

    fn contrast(a: u32, b: u32) -> f32 {
        let (la, lb) = (luminance(a), luminance(b));
        let (light, dark) = if la > lb { (la, lb) } else { (lb, la) };
        (light + 0.05) / (dark + 0.05)
    }

    #[test]
    fn every_scheme_is_readable_and_distinct() {
        let mut backgrounds = Vec::new();
        for scheme in Scheme::ALL {
            let palette = scheme.palette();
            let ratio = contrast(palette.text, palette.background);
            assert!(
                ratio >= 7.0,
                "{}: text on background is only {ratio:.1}:1",
                scheme.label()
            );
            assert!(
                contrast(palette.text_dim, palette.background) >= 4.5,
                "{}: dimmed text is too dim",
                scheme.label()
            );
            assert!(
                contrast(palette.primary, palette.background) >= 3.0,
                "{}: the accent disappears into the background",
                scheme.label()
            );
            backgrounds.push(palette.background);
        }
        backgrounds.dedup();
        assert!(
            backgrounds.len() >= 5,
            "the schemes should not all share one background"
        );
    }

    #[test]
    fn length_units_convert_as_qt_does() {
        assert_eq!(LengthUnit::Millimetres.suffix(), "mm");
        assert_eq!(LengthUnit::Millimetres.decimals(), 2);
        assert_eq!(LengthUnit::Inches.suffix(), "in");
        assert_eq!(LengthUnit::Inches.decimals(), 4);
        assert_eq!(LengthUnit::from_slug("inch"), Some(LengthUnit::Inches));
        assert_eq!(LengthUnit::from_slug(" in "), Some(LengthUnit::Inches));
        assert_eq!(LengthUnit::from_slug("mm"), Some(LengthUnit::Millimetres));
        assert_eq!(LengthUnit::from_slug("cm"), None);
        let inches = LengthUnit::Inches.to_display(25.4);
        assert!((inches - 1.0).abs() < 1e-9);
        assert!((LengthUnit::Inches.to_millimetres(1.0) - 25.4).abs() < 1e-9);
        assert_eq!(
            LengthUnit::Millimetres.to_display(25.4),
            25.4,
            "millimetres stay untouched"
        );
    }

    #[test]
    fn a_scheme_slug_survives_a_config_file() {
        for scheme in Scheme::ALL {
            assert_eq!(Scheme::from_slug(scheme.slug()), Some(scheme));
            assert_eq!(
                Scheme::from_slug(&format!(" {} ", scheme.slug())),
                Some(scheme)
            );
        }
        assert_eq!(Scheme::from_slug("solarized"), None);
        assert_eq!(
            scheme_from_config("# a comment\ntheme=nord\n"),
            Some(Scheme::Nord)
        );
        assert_eq!(scheme_from_config("theme=nope"), None);
        assert_eq!(scheme_from_config(""), None);
    }

    #[test]
    fn matugens_json_is_read_by_key() {
        // The shape matugen writes, trimmed to the roles this application uses.
        let json = r##"{
 "primary": "#b3c5ff",
 "primaryText": "#1a2e60",
 "background": "#121318",
 "surface": "#121318",
 "surfaceText": "#e3e2e9",
 "surfaceVariantText": "#c5c6d0",
 "surfaceContainerLow": "#1a1b21",
 "surfaceContainer": "#1e1f25",
 "surfaceContainerHigh": "#292a2f",
 "outline": "#8f909a",
 "outlineVariant": "#45464f",
 "error": "#ffb4ab"
}"##;
        let roles = Md3Roles::from_json(json);
        assert_eq!(roles.background, 0x121318);
        assert_eq!(roles.surface_container, 0x1e1f25);
        assert_eq!(roles.primary, 0xb3c5ff);
        assert_eq!(roles.error, 0xffb4ab);

        let palette = Palette::from_md3(&roles);
        assert_eq!(palette.background, 0x121318);
        assert_eq!(palette.primary, 0xb3c5ff);
        assert_eq!(palette.surface_high, 0x292a2f);
        assert!(contrast(palette.text, palette.background) > 7.0);
    }

    #[test]
    fn a_palette_with_missing_keys_falls_back_instead_of_failing() {
        let roles = Md3Roles::from_json(r##"{"primary": "#ff0000"}"##);
        assert_eq!(roles.primary, 0xff0000);
        assert_eq!(roles.background, Palette::nextlayer_default().background);
        assert_eq!(json_color(r##"{"a": "#12"}"##, "a"), None);
        assert_eq!(json_color("not json", "a"), None);
    }

    #[test]
    fn the_selector_wraps_through_every_scheme() {
        let mut scheme = Scheme::ALL[0];
        for _ in 0..Scheme::ALL.len() {
            scheme = scheme.next();
        }
        assert_eq!(
            scheme,
            Scheme::ALL[0],
            "seven steps return where we started"
        );
        assert_eq!(Scheme::Matugen.next(), Scheme::Catppuccin);
        // The Qt application's palette is what this one wears by default.
        assert_eq!(Scheme::ALL[0], Scheme::NextLayer);
        assert_eq!(Theme::default().scheme, Scheme::NextLayer);
    }

    #[test]
    fn the_choice_is_remembered_in_a_file() {
        let path = std::env::temp_dir().join(format!(
            "nextlayer-theme-{}-{}.conf",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let theme = Theme::new(Scheme::Dracula);
        theme.save_to(&path);
        let text = std::fs::read_to_string(&path).expect("the choice was written");
        assert_eq!(scheme_from_config(&text), Some(Scheme::Dracula));
        assert_eq!(
            Theme::new(Scheme::Dracula).palette,
            Scheme::Dracula.palette()
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn mixing_moves_between_two_colours() {
        assert_eq!(mix(0x000000, 0xffffff, 0.0), 0x000000);
        assert_eq!(mix(0x000000, 0xffffff, 1.0), 0xffffff);
        assert_eq!(mix(0x000000, 0xffffff, 0.5), 0x808080);
        assert_eq!(mix(0x102030, 0x102030, 0.7), 0x102030);
    }
}
