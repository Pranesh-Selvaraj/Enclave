//! Enclave's shared visual language for the desktop shell.
//!
//! The palette and lockup follow the Android app and `docs/brand/`: warm ink,
//! paper text, a single violet accent and the official keyhole lockup. The
//! lockup is the official vector source, rasterised at the exact display size.

use std::sync::Arc;

use eframe::egui;
use egui::{
    Color32, FontData, FontDefinitions, FontFamily, FontId, Frame, Image, Margin, Response,
    RichText, Stroke, TextStyle, Ui, Vec2,
};

// Warm-charcoal matte palette from the retired Svelte shell: deep warm ink,
// solid surfaces, hairline borders and a single violet accent.
pub const BG: Color32 = Color32::from_rgb(0x16, 0x13, 0x0F);
pub const SURFACE: Color32 = Color32::from_rgb(0x20, 0x1C, 0x17);
pub const SURFACE_VARIANT: Color32 = Color32::from_rgb(0x2A, 0x25, 0x1F);
pub const INSET: Color32 = Color32::from_rgb(0x10, 0x0E, 0x0B);
pub const PAPER: Color32 = Color32::from_rgb(0xEC, 0xE7, 0xDF);
pub const MUTED: Color32 = Color32::from_rgb(0xA3, 0x9B, 0x90);
pub const FAINT: Color32 = Color32::from_rgb(0x8E, 0x86, 0x78);
pub const ACCENT: Color32 = Color32::from_rgb(0x93, 0x86, 0xF6);
pub const ON_ACCENT: Color32 = Color32::from_rgb(0x17, 0x13, 0x0E);
pub const OUTLINE: Color32 = Color32::from_rgb(0x2F, 0x2A, 0x23);
pub const OUTLINE_STRONG: Color32 = Color32::from_rgb(0x3F, 0x38, 0x30);
pub const ERROR: Color32 = Color32::from_rgb(0xE0, 0x65, 0x5B);
pub const WARNING: Color32 = Color32::from_rgb(0xD9, 0xA8, 0x51);
pub const SUCCESS: Color32 = Color32::from_rgb(0x6F, 0xB9, 0x86);

// Warm-paper light theme.
pub const LIGHT_BG: Color32 = Color32::from_rgb(0xF1, 0xED, 0xE5);
pub const LIGHT_SURFACE: Color32 = Color32::from_rgb(0xFA, 0xF7, 0xF1);
pub const LIGHT_SURFACE_VARIANT: Color32 = Color32::from_rgb(0xEB, 0xE5, 0xDB);
pub const LIGHT_SURFACE_ACTIVE: Color32 = Color32::from_rgb(0xE2, 0xDB, 0xCF);
pub const LIGHT_INSET: Color32 = Color32::from_rgb(0xE6, 0xE0, 0xD5);
pub const LIGHT_TEXT: Color32 = Color32::from_rgb(0x21, 0x1D, 0x17);
pub const LIGHT_MUTED: Color32 = Color32::from_rgb(0x5D, 0x55, 0x49);
pub const LIGHT_FAINT: Color32 = Color32::from_rgb(0x67, 0x5F, 0x52);
pub const LIGHT_OUTLINE: Color32 = Color32::from_rgb(0xDD, 0xD6, 0xC9);
pub const LIGHT_OUTLINE_STRONG: Color32 = Color32::from_rgb(0xC8, 0xC0, 0xB0);
pub const LIGHT_ERROR: Color32 = Color32::from_rgb(0xB6, 0x4A, 0x3F);
pub const LIGHT_WARNING: Color32 = Color32::from_rgb(0x8E, 0x6C, 0x18);
pub const LIGHT_SUCCESS: Color32 = Color32::from_rgb(0x39, 0x7D, 0x53);

// Monochrome theme: strictly neutral dark grayscale (mirrors the Android
// Monochrome palette) with no hue anywhere.
pub const MONO_BG: Color32 = Color32::from_rgb(0x0E, 0x0E, 0x0E);
pub const MONO_SURFACE: Color32 = Color32::from_rgb(0x1A, 0x1A, 0x1A);
pub const MONO_VARIANT: Color32 = Color32::from_rgb(0x24, 0x24, 0x24);
pub const MONO_INSET: Color32 = Color32::from_rgb(0x08, 0x08, 0x08);
pub const MONO_ACTIVE: Color32 = Color32::from_rgb(0x30, 0x30, 0x30);
pub const MONO_TEXT: Color32 = Color32::from_rgb(0xED, 0xED, 0xED);
pub const MONO_MUTED: Color32 = Color32::from_rgb(0xB5, 0xB5, 0xB5);
pub const MONO_FAINT: Color32 = Color32::from_rgb(0x8A, 0x8A, 0x8A);
pub const MONO_ACCENT: Color32 = Color32::from_rgb(0xE8, 0xE8, 0xE8);
pub const MONO_ON_ACCENT: Color32 = Color32::from_rgb(0x14, 0x14, 0x14);
pub const MONO_OUTLINE: Color32 = Color32::from_rgb(0x3A, 0x3A, 0x3A);
pub const MONO_OUTLINE_STRONG: Color32 = Color32::from_rgb(0x4D, 0x4D, 0x4D);
pub const MONO_ERROR: Color32 = Color32::from_rgb(0xD0, 0xD0, 0xD0);
pub const MONO_WARNING: Color32 = Color32::from_rgb(0xC4, 0xC4, 0xC4);
pub const MONO_SUCCESS: Color32 = Color32::from_rgb(0xB0, 0xB0, 0xB0);

pub fn grayscale(color: Color32) -> Color32 {
    let gray = (color.r() as f32 * 0.299 + color.g() as f32 * 0.587 + color.b() as f32 * 0.114)
        .round()
        .clamp(0.0, 255.0) as u8;
    Color32::from_rgb(gray, gray, gray)
}

const MONO_KEY: &str = "enclave-monochrome";

pub fn is_monochrome(ctx: &egui::Context) -> bool {
    ctx.data(|data| {
        data.get_temp::<bool>(egui::Id::unique(MONO_KEY))
            .unwrap_or(false)
    })
}

/// The retired app's accent presets.
pub const ACCENT_PRESETS: [(&str, &str, Color32); 6] = [
    ("violet", "Violet", Color32::from_rgb(0x8B, 0x7C, 0xF6)),
    ("blue", "Blue", Color32::from_rgb(0x4F, 0x8E, 0xF7)),
    ("green", "Green", Color32::from_rgb(0x2F, 0xBF, 0x71)),
    ("teal", "Teal", Color32::from_rgb(0x2B, 0xB6, 0xB6)),
    ("orange", "Orange", Color32::from_rgb(0xE8, 0x87, 0x3A)),
    ("red", "Red", Color32::from_rgb(0xE5, 0x53, 0x4B)),
];

pub fn accent_color(id: &str) -> Color32 {
    if let Some(color) = parse_hex_color(id) {
        return color;
    }
    ACCENT_PRESETS
        .iter()
        .find(|(preset, _, _)| *preset == id)
        .map(|(_, _, color)| *color)
        .unwrap_or(ACCENT)
}

pub fn parse_hex_color(value: &str) -> Option<Color32> {
    let digits = value.strip_prefix('#')?;
    if digits.len() != 6 || !digits.chars().all(|ch| ch.is_ascii_hexdigit()) {
        return None;
    }
    let red = u8::from_str_radix(&digits[0..2], 16).ok()?;
    let green = u8::from_str_radix(&digits[2..4], 16).ok()?;
    let blue = u8::from_str_radix(&digits[4..6], 16).ok()?;
    Some(Color32::from_rgb(red, green, blue))
}

pub fn accent_hex(color: Color32) -> String {
    format!("#{:02X}{:02X}{:02X}", color.r(), color.g(), color.b())
}

pub const LOCKUP_RATIO: f32 = 347.1 / 48.0;

pub fn semibold() -> FontFamily {
    FontFamily::Name("enclave-sans-semibold".into())
}

/// The keyhole brand mark: a paper tile with the dark keyhole cut out. Drawn
/// natively so the sidebar mark stays crisp at any scale and follows the
/// palette without another asset.
pub fn mark(ui: &mut Ui, size: f32) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, "Enclave"));
    let (tile, keyhole) = if is_monochrome(ui.ctx()) {
        (MONO_TEXT, MONO_BG)
    } else if ui.visuals().dark_mode {
        (PAPER, BG)
    } else {
        (LIGHT_TEXT, LIGHT_SURFACE)
    };
    let painter = ui.painter();
    painter.rect_filled(rect, egui::CornerRadius::same((size * 0.225) as u8), tile);
    let head = egui::pos2(rect.center().x, rect.top() + size * 0.375);
    painter.circle_filled(head, size * 0.30, keyhole);
    painter.circle_filled(head, size * 0.104, tile);
    let stem = egui::Rect::from_min_max(
        egui::pos2(rect.left() + size * 0.354, rect.top() + size * 0.566),
        egui::pos2(rect.right() - size * 0.354, rect.bottom() - size * 0.10),
    );
    painter.rect_filled(stem, egui::CornerRadius::same((size * 0.06) as u8), keyhole);
    response
}

pub fn bold() -> FontFamily {
    FontFamily::Name("enclave-sans-bold".into())
}

pub fn medium() -> FontFamily {
    FontFamily::Name("enclave-sans-medium".into())
}

pub const TYPEFACES: [(&str, &str); 4] = [
    ("inter", "Inter"),
    ("system", "System"),
    ("serif", "Serif"),
    ("mono", "Mono"),
];

const INTER_REGULAR: &[u8] = include_bytes!("../assets/fonts/Inter-Regular.ttf");
const INTER_MEDIUM: &[u8] = include_bytes!("../assets/fonts/Inter-Medium.ttf");
const INTER_SEMIBOLD: &[u8] = include_bytes!("../assets/fonts/Inter-SemiBold.ttf");
const INTER_BOLD: &[u8] = include_bytes!("../assets/fonts/Inter-Bold.ttf");
const JETBRAINS_MONO: &[u8] = include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf");

fn load_face(paths: &[&str]) -> Option<Vec<u8>> {
    paths.iter().find_map(|path| {
        std::fs::read(path)
            .ok()
            .filter(|bytes| bytes.len() > 1024 && looks_like_font(bytes))
    })
}

/// Skip accidentally non-font files (for example a placeholder or HTML error
/// page at a known system font path).
fn looks_like_font(bytes: &[u8]) -> bool {
    matches!(
        bytes.get(0..4),
        Some([0x00, 0x01, 0x00, 0x00])
            | Some(b"OTTO")
            | Some(b"true")
            | Some(b"ttcf")
            | Some([0x00, 0x00, 0x01, 0x00])
    )
}

fn system_sans_paths() -> (&'static [&'static str], &'static [&'static str]) {
    (
        &[
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
            "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
            "/usr/share/fonts/truetype/freefont/FreeSans.ttf",
            "/System/Library/Fonts/Supplemental/Arial.ttf",
            "C:\\Windows\\Fonts\\segoeui.ttf",
            "C:\\Windows\\Fonts\\arial.ttf",
        ],
        &[
            "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
            "/usr/share/fonts/truetype/noto/NotoSans-Bold.ttf",
            "/usr/share/fonts/truetype/freefont/FreeSansBold.ttf",
            "/System/Library/Fonts/Supplemental/Arial Bold.ttf",
            "C:\\Windows\\Fonts\\segoeuib.ttf",
            "C:\\Windows\\Fonts\\arialbd.ttf",
        ],
    )
}

fn system_serif_paths() -> (&'static [&'static str], &'static [&'static str]) {
    (
        &[
            "/usr/share/fonts/truetype/dejavu/DejaVuSerif.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSerif-Regular.ttf",
            "/usr/share/fonts/truetype/noto/NotoSerif-Regular.ttf",
            "/usr/share/fonts/truetype/freefont/FreeSerif.ttf",
            "/System/Library/Fonts/Supplemental/Georgia.ttf",
            "/System/Library/Fonts/Supplemental/Times New Roman.ttf",
            "C:\\Windows\\Fonts\\georgia.ttf",
            "C:\\Windows\\Fonts\\times.ttf",
        ],
        &[
            "/usr/share/fonts/truetype/dejavu/DejaVuSerif-Bold.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSerif-Bold.ttf",
            "/usr/share/fonts/truetype/noto/NotoSerif-Bold.ttf",
            "/usr/share/fonts/truetype/freefont/FreeSerifBold.ttf",
            "/System/Library/Fonts/Supplemental/Georgia Bold.ttf",
            "/System/Library/Fonts/Supplemental/Times New Roman Bold.ttf",
            "C:\\Windows\\Fonts\\georgiab.ttf",
            "C:\\Windows\\Fonts\\timesbd.ttf",
        ],
    )
}

/// Install the typeface selected in Settings on top of the default fallback
/// chain (icons/emoji). Inter and JetBrains Mono are bundled; System and Serif
/// discover a common platform face and fall back to Inter when unavailable.
pub fn install_typeface(ctx: &egui::Context, typeface: &str) {
    let mut fonts = FontDefinitions::default();
    let proportional_fallback = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let mono_fallback = fonts
        .families
        .get(&FontFamily::Monospace)
        .cloned()
        .unwrap_or_default();

    for (name, bytes) in [
        ("enclave-sans-regular", INTER_REGULAR),
        ("enclave-sans-medium", INTER_MEDIUM),
        ("enclave-sans-semibold", INTER_SEMIBOLD),
        ("enclave-sans-bold", INTER_BOLD),
        ("enclave-mono", JETBRAINS_MONO),
    ] {
        fonts
            .font_data
            .insert(name.to_owned(), Arc::new(FontData::from_static(bytes)));
    }

    let mut regular_name = "enclave-sans-regular".to_owned();
    let mut medium_name = "enclave-sans-medium".to_owned();
    let mut semibold_name = "enclave-sans-semibold".to_owned();
    let mut bold_name = "enclave-sans-bold".to_owned();

    match typeface {
        "system" | "serif" => {
            let (regular_paths, bold_paths) = if typeface == "system" {
                system_sans_paths()
            } else {
                system_serif_paths()
            };
            if let Some(bytes) = load_face(regular_paths) {
                let name = format!("enclave-{typeface}-regular");
                fonts
                    .font_data
                    .insert(name.clone(), Arc::new(FontData::from_owned(bytes)));
                regular_name = name.clone();
                medium_name = name.clone();
                semibold_name = name.clone();
                bold_name = name;
            }
            if let Some(bytes) = load_face(bold_paths) {
                let name = format!("enclave-{typeface}-bold");
                fonts
                    .font_data
                    .insert(name.clone(), Arc::new(FontData::from_owned(bytes)));
                semibold_name = name.clone();
                bold_name = name;
            }
        }
        "mono" => {
            regular_name = "enclave-mono".to_owned();
            medium_name = "enclave-mono".to_owned();
            semibold_name = "enclave-mono".to_owned();
            bold_name = "enclave-mono".to_owned();
        }
        _ => {}
    }

    let chain = |primary: &str, secondary: Option<&str>, fallback: &[String]| {
        let mut family = Vec::new();
        for candidate in std::iter::once(primary)
            .chain(secondary)
            .chain(fallback.iter().map(String::as_str))
        {
            if !family.iter().any(|existing: &String| existing == candidate) {
                family.push(candidate.to_owned());
            }
        }
        family
    };

    fonts.families.insert(
        FontFamily::Proportional,
        chain(&regular_name, None, &proportional_fallback),
    );
    let mut mono = chain("enclave-mono", None, &mono_fallback);
    // Keep the embedded icon/emoji fallback in front of nothing else; the
    // bundled mono face is already primary for code and keyboard hints.
    mono.retain(|name| name != "Hack" || typeface != "mono");
    fonts.families.insert(FontFamily::Monospace, mono);
    fonts.families.insert(
        semibold(),
        chain(&semibold_name, Some(&regular_name), &proportional_fallback),
    );
    fonts.families.insert(
        bold(),
        chain(&bold_name, Some(&regular_name), &proportional_fallback),
    );
    fonts.families.insert(
        medium(),
        chain(&medium_name, Some(&regular_name), &proportional_fallback),
    );
    ctx.set_fonts(fonts);
}

/// Switch the active typeface, skipping the atlas rebuild when unchanged.
pub fn set_typeface(ctx: &egui::Context, typeface: &str) {
    let typeface = match typeface {
        "system" | "serif" | "mono" => typeface,
        _ => "inter",
    };
    let id = egui::Id::unique("enclave-active-typeface");
    if ctx.data(|data| data.get_temp::<String>(id)).as_deref() == Some(typeface) {
        return;
    }
    install_typeface(ctx, typeface);
    ctx.data_mut(|data| data.insert_temp(id, typeface.to_owned()));
}

/// Install Inter, JetBrains Mono and the Enclave palette into an egui context.
pub fn install(ctx: &egui::Context) {
    set_typeface(ctx, "inter");

    let mut style = (*ctx.style_of(egui::Theme::Dark)).clone();
    style
        .text_styles
        .insert(TextStyle::Body, FontId::new(15.0, FontFamily::Proportional));
    style.text_styles.insert(
        TextStyle::Button,
        FontId::new(14.5, FontFamily::Name("enclave-sans-medium".into())),
    );
    style
        .text_styles
        .insert(TextStyle::Heading, FontId::new(26.0, semibold()));
    style.spacing.scroll.bar_width = 8.0;
    style.spacing.scroll.floating = true;
    ctx.set_style_of(egui::Theme::Dark, style.clone());
    ctx.set_style_of(egui::Theme::Light, style);
    apply_appearance(
        ctx, "dark", "violet", "normal", false, "matte", "standard", false, "inter",
    );
}

fn mix_color(from: Color32, to: Color32, amount: f32) -> Color32 {
    let lerp =
        |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * amount.clamp(0.0, 1.0)).round() as u8;
    Color32::from_rgb(
        lerp(from.r(), to.r()),
        lerp(from.g(), to.g()),
        lerp(from.b(), to.b()),
    )
}

/// Paint the ambient matte/soft/glassy backdrop on egui's background layer.
/// Central surfaces are transparent for non-matte styles, while Glassy also
/// makes window/panel surfaces translucent so the ambient light shows through.
pub fn paint_app_background(
    ctx: &egui::Context,
    rect: egui::Rect,
    base: Color32,
    accent: Color32,
    style: &str,
) {
    let (top_left, top_right, bottom_left, bottom_right) = match style {
        "soft" => (
            mix_color(base, accent, 0.10),
            mix_color(base, accent, 0.015),
            mix_color(base, accent, 0.015),
            mix_color(base, accent, 0.07),
        ),
        "glassy" => (
            mix_color(base, accent, 0.20),
            mix_color(base, accent, 0.035),
            mix_color(base, accent, 0.06),
            mix_color(base, accent, 0.16),
        ),
        _ => return,
    };
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(rect.left_top(), top_left);
    mesh.colored_vertex(rect.right_top(), top_right);
    mesh.colored_vertex(rect.left_bottom(), bottom_left);
    mesh.colored_vertex(rect.right_bottom(), bottom_right);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(2, 1, 3);
    let painter = ctx.layer_painter(egui::LayerId::background());
    painter.add(egui::Shape::mesh(mesh));
}

/// Apply the persisted appearance to both egui themes and switch the active
/// one. The gate forces dark independently, so this only runs while unlocked.
#[allow(clippy::too_many_arguments)]
pub fn apply_appearance(
    ctx: &egui::Context,
    mode: &str,
    accent_id: &str,
    density: &str,
    true_black: bool,
    background: &str,
    corners: &str,
    reduce_motion: bool,
    typeface: &str,
) {
    set_typeface(ctx, typeface);
    let monochrome = mode == "monochrome";
    ctx.data_mut(|data| data.insert_temp(egui::Id::unique(MONO_KEY), monochrome));
    let accent = accent_color(accent_id);
    let (widget_radius, window_radius, menu_radius) = match corners {
        "rounded" => (12, 18, 16),
        "rounder" => (16, 22, 20),
        _ => (8, 14, 12),
    };
    let (item_x, item_y, pad_x, pad_y, row) = match density {
        "narrow" => (8.0, 5.0, 10.0, 5.0, 24.0),
        "wide" => (12.0, 10.0, 14.0, 9.0, 30.0),
        _ => (10.0, 8.0, 12.0, 7.0, 26.0),
    };
    for theme in [egui::Theme::Dark, egui::Theme::Light] {
        let mut style = (*ctx.style_of(theme)).clone();
        style.visuals = if monochrome {
            monochrome_visuals()
        } else {
            match theme {
                egui::Theme::Dark => dark_visuals(accent, true_black),
                egui::Theme::Light => light_visuals(accent),
            }
        };
        if background == "glassy" {
            let fill = style.visuals.window_fill;
            style.visuals.window_fill =
                Color32::from_rgba_unmultiplied(fill.r(), fill.g(), fill.b(), 228);
        }
        style.visuals.window_corner_radius = egui::CornerRadius::same(window_radius);
        style.visuals.menu_corner_radius = egui::CornerRadius::same(menu_radius);
        for widget in [
            &mut style.visuals.widgets.noninteractive,
            &mut style.visuals.widgets.inactive,
            &mut style.visuals.widgets.hovered,
            &mut style.visuals.widgets.active,
            &mut style.visuals.widgets.open,
        ] {
            widget.corner_radius = egui::CornerRadius::same(widget_radius);
        }
        style.animation_time = if reduce_motion { 0.0 } else { 0.2 };
        style.spacing.item_spacing = Vec2::new(item_x, item_y);
        style.spacing.button_padding = Vec2::new(pad_x, pad_y);
        style.spacing.interact_size = Vec2::new(0.0, row);
        ctx.set_style_of(theme, style);
    }
    ctx.set_theme(match mode {
        "light" => egui::ThemePreference::Light,
        "auto" => egui::ThemePreference::System,
        "monochrome" => egui::ThemePreference::Dark,
        _ => egui::ThemePreference::Dark,
    });
    ctx.request_repaint();
}

fn monochrome_visuals() -> egui::Visuals {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = MONO_BG;
    visuals.window_fill = MONO_SURFACE;
    visuals.extreme_bg_color = MONO_INSET;
    visuals.faint_bg_color = MONO_VARIANT;
    visuals.override_text_color = Some(MONO_TEXT);
    visuals.weak_text_color = Some(MONO_MUTED);
    visuals.hyperlink_color = MONO_ACCENT;
    visuals.error_fg_color = MONO_ERROR;
    visuals.warn_fg_color = MONO_WARNING;
    visuals.selection.bg_fill = MONO_ACCENT.gamma_multiply(0.14);
    visuals.selection.stroke = Stroke::new(1.0, MONO_ACCENT);
    visuals.window_corner_radius = egui::CornerRadius::same(14);
    visuals.menu_corner_radius = egui::CornerRadius::same(12);
    visuals.widgets.noninteractive.bg_fill = MONO_BG;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, MONO_OUTLINE);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, MONO_FAINT);
    visuals.widgets.inactive.bg_fill = MONO_VARIANT;
    visuals.widgets.inactive.weak_bg_fill = MONO_VARIANT;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, MONO_OUTLINE);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, MONO_TEXT);
    visuals.widgets.hovered.bg_fill = MONO_VARIANT;
    visuals.widgets.hovered.weak_bg_fill = MONO_VARIANT;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, MONO_ACCENT.gamma_multiply(0.75));
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, MONO_TEXT);
    visuals.widgets.active.bg_fill = MONO_ACTIVE;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, MONO_ACCENT);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, MONO_TEXT);
    visuals.widgets.open.bg_fill = MONO_VARIANT;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0, MONO_OUTLINE);
    finish_widgets(&mut visuals)
}

fn dark_visuals(accent: Color32, true_black: bool) -> egui::Visuals {
    let mut visuals = egui::Visuals::dark();
    let (bg, surface, inset, variant, active) = if true_black {
        (
            Color32::from_rgb(0x00, 0x00, 0x00),
            Color32::from_rgb(0x09, 0x09, 0x09),
            Color32::from_rgb(0x04, 0x04, 0x04),
            Color32::from_rgb(0x14, 0x14, 0x14),
            Color32::from_rgb(0x22, 0x22, 0x22),
        )
    } else {
        (
            BG,
            SURFACE,
            INSET,
            SURFACE_VARIANT,
            Color32::from_rgb(0x33, 0x2D, 0x26),
        )
    };
    visuals.panel_fill = bg;
    visuals.window_fill = surface;
    visuals.extreme_bg_color = inset;
    visuals.faint_bg_color = variant;
    visuals.override_text_color = Some(PAPER);
    visuals.weak_text_color = Some(MUTED);
    visuals.hyperlink_color = accent;
    visuals.error_fg_color = ERROR;
    visuals.warn_fg_color = WARNING;
    visuals.selection.bg_fill = accent.gamma_multiply(0.14);
    visuals.selection.stroke = Stroke::new(1.0, accent);
    visuals.window_corner_radius = egui::CornerRadius::same(14);
    visuals.menu_corner_radius = egui::CornerRadius::same(12);
    visuals.widgets.noninteractive.bg_fill = bg;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, OUTLINE);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, FAINT);
    visuals.widgets.inactive.bg_fill = variant;
    visuals.widgets.inactive.weak_bg_fill = variant;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, OUTLINE);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, PAPER);
    visuals.widgets.hovered.bg_fill = variant;
    visuals.widgets.hovered.weak_bg_fill = variant;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, accent.gamma_multiply(0.75));
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, PAPER);
    visuals.widgets.active.bg_fill = active;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, accent);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, PAPER);
    visuals.widgets.open.bg_fill = variant;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0, OUTLINE);
    finish_widgets(&mut visuals)
}

fn light_visuals(accent: Color32) -> egui::Visuals {
    let mut visuals = egui::Visuals::light();
    visuals.panel_fill = LIGHT_BG;
    visuals.window_fill = LIGHT_SURFACE;
    visuals.extreme_bg_color = LIGHT_INSET;
    visuals.faint_bg_color = LIGHT_SURFACE_VARIANT;
    visuals.override_text_color = Some(LIGHT_TEXT);
    visuals.weak_text_color = Some(LIGHT_MUTED);
    visuals.hyperlink_color = accent;
    visuals.error_fg_color = LIGHT_ERROR;
    visuals.warn_fg_color = LIGHT_WARNING;
    visuals.selection.bg_fill = accent.gamma_multiply(0.12);
    visuals.selection.stroke = Stroke::new(1.0, accent);
    visuals.window_corner_radius = egui::CornerRadius::same(14);
    visuals.menu_corner_radius = egui::CornerRadius::same(12);
    visuals.widgets.noninteractive.bg_fill = LIGHT_SURFACE;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, LIGHT_OUTLINE);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, LIGHT_FAINT);
    visuals.widgets.inactive.bg_fill = LIGHT_SURFACE_VARIANT;
    visuals.widgets.inactive.weak_bg_fill = LIGHT_SURFACE_VARIANT;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, LIGHT_OUTLINE);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, LIGHT_TEXT);
    visuals.widgets.hovered.bg_fill = LIGHT_SURFACE_VARIANT;
    visuals.widgets.hovered.weak_bg_fill = LIGHT_SURFACE_VARIANT;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, accent.gamma_multiply(0.75));
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, LIGHT_TEXT);
    visuals.widgets.active.bg_fill = LIGHT_SURFACE_ACTIVE;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, accent);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, LIGHT_TEXT);
    visuals.widgets.open.bg_fill = LIGHT_SURFACE_VARIANT;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0, LIGHT_OUTLINE);
    finish_widgets(&mut visuals)
}

fn finish_widgets(visuals: &mut egui::Visuals) -> egui::Visuals {
    for widget in [
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
        &mut visuals.widgets.open,
    ] {
        widget.corner_radius = egui::CornerRadius::same(8);
    }
    visuals.widgets.inactive.expansion = 0.0;
    visuals.widgets.hovered.expansion = 0.5;
    visuals.widgets.active.expansion = 0.0;
    visuals.clone()
}

/// A soft radial falloff stored as a texture so the glow has no rings or
/// polygon edges when it is stretched behind the lockup.
pub fn load_glow(ctx: &egui::Context) -> egui::TextureHandle {
    const SIZE: usize = 256;
    let mut pixels = Vec::with_capacity(SIZE * SIZE * 4);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let dx = (x as f32 + 0.5) / SIZE as f32 * 2.0 - 1.0;
            let dy = (y as f32 + 0.5) / SIZE as f32 * 2.0 - 1.0;
            let distance = (dx * dx + dy * dy).sqrt();
            let alpha = ((1.0 - distance).max(0.0).powf(2.2) * 255.0) as u8;
            pixels.extend_from_slice(&[255, 255, 255, alpha]);
        }
    }
    let image = egui::ColorImage::from_rgba_unmultiplied([SIZE, SIZE], &pixels);
    ctx.load_texture("enclave-glow", image, egui::TextureOptions::LINEAR)
}

/// Paint the official vector lockup, with the accent glow used on Android's gate.
pub fn lockup(
    ui: &mut Ui,
    glow_texture: egui::TextureId,
    width: f32,
    glow_alpha: f32,
    opacity: f32,
) {
    let height = width / LOCKUP_RATIO;
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(width * 1.75, height * 2.3), egui::Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, "Enclave lockup"));
    if glow_alpha > 0.001 {
        let glow_size = Vec2::splat(width * 1.75);
        let glow_rect = egui::Rect::from_center_size(rect.center(), glow_size);
        let glow = if is_monochrome(ui.ctx()) {
            MONO_ACCENT
        } else {
            ACCENT
        };
        Image::from_texture(egui::load::SizedTexture::new(glow_texture, glow_size))
            .tint(Color32::from_rgba_unmultiplied(
                glow.r(),
                glow.g(),
                glow.b(),
                (glow_alpha * 255.0) as u8,
            ))
            .paint_at(ui, glow_rect);
    }
    let image_rect = egui::Rect::from_center_size(rect.center(), Vec2::new(width, height));
    if is_monochrome(ui.ctx()) {
        Image::new(egui::include_image!("../assets/brand/lockup-mono.svg"))
            .tint(Color32::from_white_alpha((opacity * 255.0) as u8))
            .paint_at(ui, image_rect);
    } else {
        Image::new(egui::include_image!("../assets/brand/lockup-dark.svg"))
            .tint(Color32::from_white_alpha((opacity * 255.0) as u8))
            .paint_at(ui, image_rect);
    }
}

/// A labelled, outlined password/text field matching the Android gate.
pub fn field(
    ui: &mut Ui,
    id: egui::Id,
    label: &str,
    value: &mut String,
    password: bool,
) -> Response {
    field_hint(
        ui,
        id,
        label,
        value,
        password,
        if password { "Enter your password" } else { "" },
    )
}

/// A labelled outlined field with an explicit placeholder hint.
pub fn field_hint(
    ui: &mut Ui,
    id: egui::Id,
    label: &str,
    value: &mut String,
    password: bool,
    hint: &str,
) -> Response {
    let mono = is_monochrome(ui.ctx());
    let (label_color, field_fill, field_outline, focus_stroke) = if mono {
        (MONO_MUTED, MONO_VARIANT, MONO_OUTLINE, MONO_ACCENT)
    } else {
        (MUTED, SURFACE_VARIANT, OUTLINE, ACCENT)
    };
    let label = ui.label(RichText::new(label).size(12.5).color(label_color));
    let frame = Frame::new()
        .fill(field_fill)
        .stroke(Stroke::new(1.0, field_outline))
        .corner_radius(10)
        .inner_margin(Margin::symmetric(12, 11));
    let inner = frame.show(ui, |ui| {
        ui.set_min_height(24.0);
        ui.add(
            egui::TextEdit::singleline(value)
                .id(id)
                .password(password)
                .frame(Frame::NONE)
                .desired_width(f32::INFINITY)
                .hint_text(hint)
                .font(FontId::new(15.5, FontFamily::Proportional)),
        )
    });
    if inner.inner.has_focus() {
        ui.painter().rect_stroke(
            inner.response.rect,
            egui::CornerRadius::same(10),
            Stroke::new(1.0, focus_stroke),
            egui::StrokeKind::Outside,
        );
    }
    ui.add_space(9.0);
    inner.inner.labelled_by(label.id)
}

/// The full-width violet action button used on the gate and recovery screen.
pub fn primary_button(ui: &mut Ui, label: &str, enabled: bool, width: f32) -> bool {
    let mono = is_monochrome(ui.ctx());
    let fill = if enabled {
        if mono {
            MONO_ACCENT
        } else {
            ACCENT
        }
    } else if mono {
        MONO_VARIANT
    } else {
        SURFACE_VARIANT
    };
    let text = if enabled {
        if mono {
            MONO_ON_ACCENT
        } else {
            ON_ACCENT
        }
    } else if mono {
        MONO_MUTED
    } else {
        MUTED
    };
    ui.add_enabled_ui(enabled, |ui| {
        ui.add_sized(
            [width, 50.0],
            egui::Button::new(
                RichText::new(label)
                    .size(15.0)
                    .family(semibold())
                    .color(text),
            )
            .fill(fill)
            .stroke(Stroke::NONE)
            .corner_radius(10),
        )
    })
    .inner
    .clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_accent_hex_round_trips() {
        let color = parse_hex_color("#7A5AF8").expect("valid hex");
        assert_eq!(color, Color32::from_rgb(0x7A, 0x5A, 0xF8));
        assert_eq!(accent_hex(color), "#7A5AF8");
        assert_eq!(accent_color("#7A5AF8"), color);
        assert!(parse_hex_color("7A5AF8").is_none());
        assert!(parse_hex_color("#7A5AF").is_none());
        assert!(parse_hex_color("#GG5AF8").is_none());
    }

    #[test]
    fn the_packaged_lockup_is_vector() {
        let svg = include_str!("../assets/brand/lockup-dark.svg");
        assert!(svg.contains("<path"));
        assert!(!svg.contains("<text"));
    }

    #[test]
    fn the_password_field_exposes_its_label_to_accesskit() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut value = String::new();
        let mut field_id = None;
        let mut output = context.run_ui(egui::RawInput::default(), |ui| {
            let response = field(
                ui,
                egui::Id::unique("accesskit-password"),
                "Password",
                &mut value,
                true,
            );
            field_id = Some(response.id);
        });
        output.textures_delta.clear();
        let update = output
            .platform_output
            .accesskit_update
            .expect("accesskit tree update");
        let id = field_id.expect("field id").accesskit_id();
        let node = update
            .nodes
            .iter()
            .find(|(node_id, _)| *node_id == id)
            .map(|(_, node)| node)
            .expect("password field node");
        assert_eq!(node.role(), egui::accesskit::Role::PasswordInput);
        assert!(!node.labelled_by().is_empty());
    }
}
