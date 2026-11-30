use egui::text::{LayoutJob, TextFormat};
use egui::{
    Align, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Shadow, Stroke,
    TextStyle, Vec2, Visuals,
};
use hostmagic_core::types::AppTheme;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

const INTER_REGULAR_TTF: &[u8] = include_bytes!("../../../assets/fonts/Inter-Regular.ttf");
const JERSEY10_REGULAR_TTF: &[u8] = include_bytes!("../../../assets/fonts/Jersey10-Regular.ttf");

/// Font family backed by Jersey 10 (with Inter fallback) for titles and numbers.
pub fn display_font_family() -> FontFamily {
    FontFamily::Name("display".into())
}

/// Constructs a Jersey 10 display `FontId` for titles and numerals.
pub fn display_font(size: f32) -> FontId {
    FontId::new(size, display_font_family())
}

/// Constructs an Inter proportional `FontId` for body copy and controls.
pub fn body_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

/// Constructs a monospace `FontId` for technical labels, commands, and logs.
pub fn mono_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

/// Builds a `LayoutJob` rendering numeric tokens (digits plus leading `:` or
/// `.` separators between digits) in `num_font`, and surrounding text in `text_font`.
pub fn mixed_numeric_job(
    text: &str,
    text_font: FontId,
    num_font: FontId,
    text_color: Color32,
    num_color: Color32,
) -> LayoutJob {
    let mut job = LayoutJob::default();
    let bytes = text.as_bytes();
    let mut i = 0;

    let is_num_start = |idx: usize| -> bool {
        let b = bytes[idx];
        b.is_ascii_digit()
            || (b == b':' && idx + 1 < bytes.len() && bytes[idx + 1].is_ascii_digit())
    };

    while i < bytes.len() {
        if is_num_start(i) {
            let start = i;
            i += 1;
            while i < bytes.len() {
                let b = bytes[i];
                if b.is_ascii_digit()
                    || ((b == b'.' || b == b':')
                        && i + 1 < bytes.len()
                        && bytes[i + 1].is_ascii_digit())
                {
                    i += 1;
                } else {
                    break;
                }
            }
            job.append(
                &text[start..i],
                0.0,
                TextFormat {
                    font_id: num_font.clone(),
                    color: num_color,
                    valign: Align::Center,
                    ..Default::default()
                },
            );
        } else {
            let start = i;
            while i < bytes.len() && !is_num_start(i) {
                let ch_len = text[i..].chars().next().map_or(1, char::len_utf8);
                i += ch_len;
            }
            job.append(
                &text[start..i],
                0.0,
                TextFormat {
                    font_id: text_font.clone(),
                    color: text_color,
                    valign: Align::Center,
                    ..Default::default()
                },
            );
        }
    }
    job
}

#[derive(Debug, Clone, Copy)]
pub struct ConcretePalette {
    pub bg: Color32,
    pub surface: Color32,
    pub surface_alt: Color32,
    pub surface_hover: Color32,
    pub control_bg: Color32,
    pub ink: Color32,
    pub ink_secondary: Color32,
    pub ink_muted: Color32,
    pub border_strong: Color32,
    pub border_rule: Color32,
    pub border_hover: Color32,
    pub accent: Color32,
    pub primary_bg: Color32,
    pub primary_ink: Color32,
    pub live_bg: Color32,
    pub live_ink: Color32,
    pub live_border: Color32,
    pub stop_bg: Color32,
    pub stop_ink: Color32,
    pub warn_bg: Color32,
    pub warn_ink: Color32,
    pub danger: Color32,
    pub danger_bg: Color32,
    pub fe_bg: Color32,
    pub fe_ink: Color32,
    pub be_bg: Color32,
    pub be_ink: Color32,
    pub term_bg: Color32,
    pub term_ink: Color32,
}

pub fn palette(theme: AppTheme) -> ConcretePalette {
    match theme {
        AppTheme::Light => ConcretePalette {
            bg: Color32::from_rgb(0xf4, 0xf3, 0xee),
            surface: Color32::from_rgb(0xff, 0xff, 0xff),
            surface_alt: Color32::from_rgb(0xeb, 0xe9, 0xe1),
            surface_hover: Color32::from_rgb(0xe3, 0xe0, 0xd5),
            control_bg: Color32::from_rgb(0xff, 0xff, 0xff),
            ink: Color32::from_rgb(0x0a, 0x0a, 0x0a),
            ink_secondary: Color32::from_rgb(0x45, 0x45, 0x40),
            ink_muted: Color32::from_rgb(0x66, 0x66, 0x5f),
            border_strong: Color32::from_rgb(0x58, 0x58, 0x52),
            border_rule: Color32::from_rgb(0xd3, 0xd0, 0xc5),
            border_hover: Color32::from_rgb(0x0a, 0x0a, 0x0a),
            accent: Color32::from_rgb(0xd9, 0x32, 0x00),
            primary_bg: Color32::from_rgb(0x0a, 0x0a, 0x0a),
            primary_ink: Color32::from_rgb(0xff, 0xff, 0xff),
            live_bg: Color32::from_rgb(0xdc, 0xfc, 0xe7),
            live_ink: Color32::from_rgb(0x0a, 0x4a, 0x24),
            live_border: Color32::from_rgb(0x0e, 0x6b, 0x3a),
            stop_bg: Color32::from_rgb(0xeb, 0xe9, 0xe1),
            stop_ink: Color32::from_rgb(0x4a, 0x4a, 0x45),
            warn_bg: Color32::from_rgb(0xfe, 0xf3, 0xc7),
            warn_ink: Color32::from_rgb(0x78, 0x35, 0x0f),
            danger: Color32::from_rgb(0xc8, 0x1e, 0x1e),
            danger_bg: Color32::from_rgb(0xfe, 0xe2, 0xe2),
            fe_bg: Color32::from_rgb(0xe7, 0xef, 0xff),
            fe_ink: Color32::from_rgb(0x0c, 0x3b, 0x99),
            be_bg: Color32::from_rgb(0xf3, 0xec, 0xe6),
            be_ink: Color32::from_rgb(0x5c, 0x2d, 0x0c),
            term_bg: Color32::from_rgb(0x0f, 0x0f, 0x0e),
            term_ink: Color32::from_rgb(0xf4, 0xf3, 0xee),
        },
        AppTheme::Dark => ConcretePalette {
            bg: Color32::from_rgb(0x00, 0x00, 0x00),
            surface: Color32::from_rgb(0x11, 0x11, 0x10),
            surface_alt: Color32::from_rgb(0x18, 0x18, 0x16),
            surface_hover: Color32::from_rgb(0x23, 0x23, 0x20),
            control_bg: Color32::from_rgb(0x16, 0x16, 0x14),
            ink: Color32::from_rgb(0xf4, 0xf3, 0xee),
            ink_secondary: Color32::from_rgb(0xc8, 0xc6, 0xbc),
            ink_muted: Color32::from_rgb(0x98, 0x95, 0x8b),
            border_strong: Color32::from_rgb(0x3a, 0x3a, 0x35),
            border_rule: Color32::from_rgb(0x24, 0x24, 0x21),
            border_hover: Color32::from_rgb(0x96, 0x93, 0x8a),
            accent: Color32::from_rgb(0xf0, 0x4b, 0x18),
            primary_bg: Color32::from_rgb(0xf4, 0xf3, 0xee),
            primary_ink: Color32::from_rgb(0x0a, 0x0a, 0x0a),
            live_bg: Color32::from_rgb(0x0d, 0x2c, 0x1b),
            live_ink: Color32::from_rgb(0x6e, 0xe7, 0x9d),
            live_border: Color32::from_rgb(0x23, 0x74, 0x46),
            stop_bg: Color32::from_rgb(0x18, 0x18, 0x16),
            stop_ink: Color32::from_rgb(0xa8, 0xa5, 0x9b),
            warn_bg: Color32::from_rgb(0x29, 0x1f, 0x09),
            warn_ink: Color32::from_rgb(0xfc, 0xd3, 0x4d),
            danger: Color32::from_rgb(0xf8, 0x51, 0x49),
            danger_bg: Color32::from_rgb(0x2f, 0x10, 0x10),
            fe_bg: Color32::from_rgb(0x12, 0x20, 0x38),
            fe_ink: Color32::from_rgb(0x8b, 0xb8, 0xff),
            be_bg: Color32::from_rgb(0x29, 0x1b, 0x11),
            be_ink: Color32::from_rgb(0xf4, 0xb0, 0x7e),
            term_bg: Color32::from_rgb(0x05, 0x05, 0x05),
            term_ink: Color32::from_rgb(0xf4, 0xf3, 0xee),
        },
    }
}

pub fn concrete_visuals(theme: AppTheme) -> Visuals {
    let p = palette(theme);
    let mut v = match theme {
        AppTheme::Light => Visuals::light(),
        AppTheme::Dark => Visuals::dark(),
    };

    v.panel_fill = p.bg;
    v.window_fill = p.surface;
    v.extreme_bg_color = p.control_bg;
    v.faint_bg_color = p.surface_alt;
    v.code_bg_color = p.surface_alt;
    v.override_text_color = Some(p.ink);
    v.hyperlink_color = p.accent;
    v.warn_fg_color = p.warn_ink;
    v.error_fg_color = p.danger;

    v.window_corner_radius = CornerRadius::ZERO;
    v.menu_corner_radius = CornerRadius::ZERO;
    v.window_shadow = Shadow::NONE;
    v.popup_shadow = Shadow::NONE;
    v.window_stroke = Stroke::new(2.0, p.border_strong);

    v.widgets.noninteractive.bg_fill = p.surface;
    v.widgets.noninteractive.weak_bg_fill = p.surface_alt;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.border_rule);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, p.ink);
    v.widgets.noninteractive.corner_radius = CornerRadius::ZERO;

    v.widgets.inactive.bg_fill = p.control_bg;
    v.widgets.inactive.weak_bg_fill = p.control_bg;
    v.widgets.inactive.bg_stroke = Stroke::new(1.5, p.border_strong);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, p.ink);
    v.widgets.inactive.corner_radius = CornerRadius::ZERO;

    v.widgets.hovered.bg_fill = p.surface_hover;
    v.widgets.hovered.weak_bg_fill = p.surface_hover;
    v.widgets.hovered.bg_stroke = Stroke::new(1.5, p.border_hover);
    v.widgets.hovered.fg_stroke = Stroke::new(1.5, p.ink);
    v.widgets.hovered.corner_radius = CornerRadius::ZERO;

    v.widgets.active.bg_fill = p.surface_alt;
    v.widgets.active.weak_bg_fill = p.surface_alt;
    v.widgets.active.bg_stroke = Stroke::new(2.0, p.accent);
    v.widgets.active.fg_stroke = Stroke::new(1.5, p.ink);
    v.widgets.active.corner_radius = CornerRadius::ZERO;

    v.widgets.open.bg_fill = p.surface;
    v.widgets.open.weak_bg_fill = p.surface_alt;
    v.widgets.open.bg_stroke = Stroke::new(1.5, p.border_hover);
    v.widgets.open.fg_stroke = Stroke::new(1.0, p.ink);
    v.widgets.open.corner_radius = CornerRadius::ZERO;

    v.selection.bg_fill = p.accent.gamma_multiply(0.28);
    v.selection.stroke = Stroke::new(1.5, p.accent);

    v
}

fn configure_concrete_style(style: &mut egui::Style) {
    style.spacing.item_spacing = Vec2::new(8.0, 8.0);
    style.spacing.button_padding = Vec2::new(10.0, 5.5);
    style.spacing.menu_margin = egui::Margin::same(6);
    style.spacing.window_margin = egui::Margin::same(14);
    style.spacing.interact_size = Vec2::new(36.0, 28.0);
    style.spacing.scroll.bar_width = 6.0;
    style.spacing.scroll.bar_inner_margin = 3.0;
    style.spacing.scroll.floating = true;
    style.spacing.scroll.foreground_color = false;
    style.spacing.scroll.dormant_handle_opacity = 0.45;

    let mut text_styles: BTreeMap<TextStyle, FontId> = BTreeMap::new();
    text_styles.insert(TextStyle::Small, body_font(11.5));
    text_styles.insert(TextStyle::Body, body_font(13.5));
    text_styles.insert(TextStyle::Button, body_font(12.5));
    text_styles.insert(TextStyle::Heading, display_font(22.0));
    text_styles.insert(TextStyle::Monospace, mono_font(12.5));
    style.text_styles = text_styles;
}

pub fn install_concrete_fonts(ctx: &egui::Context) {
    let fonts_id = egui::Id::NULL.with("hm_concrete_fonts_installed");
    if ctx.data(|d| d.get_temp::<bool>(fonts_id)).unwrap_or(false) {
        return;
    }
    ctx.data_mut(|d| d.insert_temp(fonts_id, true));

    let mut fonts = FontDefinitions::default();

    fonts.font_data.insert(
        "inter".into(),
        Arc::new(FontData::from_static(INTER_REGULAR_TTF)),
    );
    fonts.font_data.insert(
        "jersey10".into(),
        Arc::new(FontData::from_static(JERSEY10_REGULAR_TTF)),
    );

    if let Some(fam) = fonts.families.get_mut(&FontFamily::Proportional) {
        fam.insert(0, "inter".into());
    }

    let mut display_chain = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_else(|| vec!["inter".into()]);
    display_chain.insert(0, "jersey10".into());
    fonts.families.insert(display_font_family(), display_chain);

    let mono_candidates: &[&str] = &[
        #[cfg(target_os = "windows")]
        r"C:\Windows\Fonts\CascadiaMono.ttf",
        #[cfg(target_os = "windows")]
        r"C:\Windows\Fonts\consola.ttf",
        #[cfg(target_os = "macos")]
        "/System/Library/Fonts/Menlo.ttc",
        #[cfg(target_os = "linux")]
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
        #[cfg(target_os = "linux")]
        "/usr/share/fonts/TTF/DejaVuSansMono.ttf",
    ];
    for p in mono_candidates {
        if let Ok(bytes) = std::fs::read(Path::new(p))
            && bytes.len() < 12 * 1024 * 1024
        {
            fonts.font_data.insert(
                "hostmagic_mono".into(),
                Arc::new(FontData::from_owned(bytes)),
            );
            if let Some(fam) = fonts.families.get_mut(&FontFamily::Monospace) {
                fam.insert(0, "hostmagic_mono".into());
            }
            break;
        }
    }

    ctx.set_fonts(fonts);
}

pub fn apply_concrete_theme(ctx: &egui::Context, theme: AppTheme) {
    let egui_theme = match theme {
        AppTheme::Light => egui::Theme::Light,
        AppTheme::Dark => egui::Theme::Dark,
    };
    ctx.set_visuals_of(egui::Theme::Light, concrete_visuals(AppTheme::Light));
    ctx.set_visuals_of(egui::Theme::Dark, concrete_visuals(AppTheme::Dark));
    ctx.set_theme(egui_theme);
    ctx.set_visuals(concrete_visuals(theme));
    ctx.all_styles_mut(configure_concrete_style);
}

pub fn parse_hex_color(raw: &str) -> Option<Color32> {
    let trimmed = raw.trim().strip_prefix('#')?;
    if trimmed.len() == 6 {
        let r = u8::from_str_radix(&trimmed[0..2], 16).ok()?;
        let g = u8::from_str_radix(&trimmed[2..4], 16).ok()?;
        let b = u8::from_str_radix(&trimmed[4..6], 16).ok()?;
        Some(Color32::from_rgb(r, g, b))
    } else if trimmed.len() == 3 {
        let r = u8::from_str_radix(&trimmed[0..1], 16).ok()? * 17;
        let g = u8::from_str_radix(&trimmed[1..2], 16).ok()? * 17;
        let b = u8::from_str_radix(&trimmed[2..3], 16).ok()? * 17;
        Some(Color32::from_rgb(r, g, b))
    } else {
        None
    }
}

pub fn preset_swatches() -> &'static [(&'static str, &'static str)] {
    &[
        ("Signal Vermilion", "#d93200"),
        ("Cobalt Ink", "#1442a6"),
        ("Forest Signal", "#0e6b3a"),
        ("Carbon Ink", "#0a0a0a"),
        ("Signal Ochre", "#b45309"),
        ("Teal Steel", "#0f766e"),
        ("Crimson", "#c81e1e"),
        ("Stone Slate", "#4a4a45"),
        ("Cerulean", "#0284c7"),
        ("Marigold", "#d97706"),
        ("Emerald", "#059669"),
        ("Sienna", "#9a3412"),
    ]
}
