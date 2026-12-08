use egui::{
    Align2, Color32, ColorImage, FontId, Painter, Pos2, Rect, Sense, Stroke, StrokeKind,
    TextureHandle, TextureOptions, Ui, Vec2, pos2,
};
use std::sync::OnceLock;

const LOGO_PNG_BYTES: &[u8] = include_bytes!("../../../assets/icons/hostmagic.png");

#[derive(Clone)]
struct CachedBrandLogo {
    px: u32,
    texture: TextureHandle,
}

fn decoded_brand_logo() -> Option<&'static image::DynamicImage> {
    static DECODED: OnceLock<Option<image::DynamicImage>> = OnceLock::new();
    DECODED
        .get_or_init(|| image::load_from_memory(LOGO_PNG_BYTES).ok())
        .as_ref()
}

fn brand_logo_texture(ctx: &egui::Context, logical_size: f32) -> Option<TextureHandle> {
    let target_px = (logical_size * ctx.pixels_per_point())
        .round()
        .clamp(16.0, 512.0) as u32;
    let cache_id = egui::Id::unique("hostmagic_brand_logo_tex");

    if let Some(cached) = ctx.data(|d| d.get_temp::<CachedBrandLogo>(cache_id))
        && cached.px == target_px
    {
        return Some(cached.texture);
    }

    let img = decoded_brand_logo()?;
    let resized = img
        .resize_exact(target_px, target_px, image::imageops::FilterType::Triangle)
        .to_rgba8();
    let color_image = ColorImage::from_rgba_unmultiplied(
        [target_px as usize, target_px as usize],
        resized.as_raw(),
    );
    let texture = ctx.load_texture("hostmagic_brand_logo", color_image, TextureOptions::LINEAR);
    ctx.data_mut(|d| {
        d.insert_temp(
            cache_id,
            CachedBrandLogo {
                px: target_px,
                texture: texture.clone(),
            },
        );
    });
    Some(texture)
}

pub static PROJECT_ICONS: &[(&str, &str)] = &[
    ("box", "Box / Package (Default)"),
    ("globe", "Globe / Web Application"),
    ("server", "Server / Backend API"),
    ("database", "Database / Data Store"),
    ("cpu", "CPU / Microservice"),
    ("layout", "Layout / Frontend UI"),
    ("layers", "Layers / Fullstack"),
    ("terminal", "Terminal / CLI Tool"),
    ("code", "Code / Script"),
    ("zap", "Zap / Fast Service"),
    ("cloud", "Cloud / Gateway"),
    ("shield", "Shield / Auth & Security"),
    ("smartphone", "Smartphone / Mobile App"),
    ("shopping-bag", "Shopping Bag / E-Commerce"),
    ("activity", "Activity / Monitoring"),
    ("compass", "Compass / Discovery"),
    ("folder", "Folder / Workspace"),
    ("star", "Star / Featured"),
    ("rocket", "Rocket / Deployment"),
    ("coffee", "Coffee / Utility"),
    ("tool", "Tool / Maintenance"),
    ("feather", "Feather / Lightweight"),
    ("monitor", "Monitor / Client"),
    ("lock", "Lock / Private"),
];

pub fn available_project_icons() -> &'static [(&'static str, &'static str)] {
    PROJECT_ICONS
}

fn paint_monolith_h_in_rect(painter: &Painter, rect: Rect, accent: Color32, border: Color32) {
    painter.rect_filled(rect, 0.0, accent);
    painter.rect_stroke(rect, 0.0, Stroke::new(1.5, border), StrokeKind::Inside);
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        "H",
        FontId::proportional(rect.height() * 0.62),
        Color32::WHITE,
    );
}

pub fn paint_monolith_h(ui: &mut Ui, size: f32, accent: Color32, border: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    paint_monolith_h_in_rect(ui.painter(), rect, accent, border);
}

pub fn paint_brand_logo(
    ui: &mut Ui,
    size: f32,
    fallback_accent: Color32,
    fallback_border: Color32,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    if let Some(tex) = brand_logo_texture(ui.ctx(), size) {
        ui.painter().image(
            tex.id(),
            rect,
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    } else {
        paint_monolith_h_in_rect(ui.painter(), rect, fallback_accent, fallback_border);
    }
    resp
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlIcon {
    Play,
    Stop,
    Restart,
    Logs,
    Ide,
    LinkFolder,
    Config,
    Tunnel,
    Copy,
    Clear,
    Close,
    Check,
    Sun,
    Moon,
}

pub fn paint_control_icon(painter: &Painter, rect: Rect, icon: ControlIcon, color: Color32) {
    let s = Stroke::new(1.6, color);
    let pt = |nx: f32, ny: f32| -> Pos2 {
        pos2(
            rect.left() + nx * rect.width(),
            rect.top() + ny * rect.height(),
        )
    };

    match icon {
        ControlIcon::Play => {
            painter.add(egui::Shape::convex_polygon(
                vec![pt(0.24, 0.16), pt(0.86, 0.50), pt(0.24, 0.84)],
                color,
                Stroke::NONE,
            ));
        }
        ControlIcon::Stop => {
            painter.rect_filled(
                Rect::from_min_max(pt(0.22, 0.22), pt(0.78, 0.78)),
                0.0,
                color,
            );
        }
        ControlIcon::Restart => {
            let c = rect.center();
            let r = rect.width().min(rect.height()) * 0.36;
            let a0 = 0.45_f32;
            let a1 = 5.50_f32;
            let steps = 16usize;
            let pts: Vec<Pos2> = (0..=steps)
                .map(|i| {
                    let a = a0 + (a1 - a0) * (i as f32 / steps as f32);
                    pos2(c.x + r * a.cos(), c.y + r * a.sin())
                })
                .collect();
            if let Some(&end) = pts.last() {
                painter.add(egui::Shape::line(pts, s));
                let arm = r * 0.65;
                painter.line_segment([pos2(end.x, end.y - arm), end], s);
                painter.line_segment([pos2(end.x - arm, end.y), end], s);
            }
        }
        ControlIcon::Logs => paint_project_icon_in_rect(painter, rect, "terminal", color),
        ControlIcon::Ide => paint_project_icon_in_rect(painter, rect, "code", color),
        ControlIcon::LinkFolder => paint_project_icon_in_rect(painter, rect, "folder", color),
        ControlIcon::Tunnel => paint_project_icon_in_rect(painter, rect, "globe", color),
        ControlIcon::Config => {
            for (ny, kx) in [(0.20, 0.70), (0.50, 0.30), (0.80, 0.65)] {
                painter.line_segment([pt(0.10, ny), pt(kx - 0.14, ny)], s);
                painter.line_segment([pt(kx + 0.14, ny), pt(0.90, ny)], s);
                painter.line_segment([pt(kx, ny - 0.11), pt(kx, ny + 0.11)], s);
            }
        }
        ControlIcon::Copy => {
            painter.rect_stroke(
                Rect::from_min_max(pt(0.14, 0.30), pt(0.70, 0.88)),
                0.0,
                s,
                StrokeKind::Inside,
            );
            painter.add(egui::Shape::line(
                vec![
                    pt(0.32, 0.26),
                    pt(0.32, 0.12),
                    pt(0.86, 0.12),
                    pt(0.86, 0.70),
                    pt(0.74, 0.70),
                ],
                s,
            ));
        }
        ControlIcon::Clear => {
            painter.line_segment([pt(0.14, 0.26), pt(0.86, 0.26)], s);
            painter.add(egui::Shape::line(
                vec![
                    pt(0.36, 0.26),
                    pt(0.36, 0.14),
                    pt(0.64, 0.14),
                    pt(0.64, 0.26),
                ],
                s,
            ));
            painter.rect_stroke(
                Rect::from_min_max(pt(0.24, 0.26), pt(0.76, 0.86)),
                0.0,
                s,
                StrokeKind::Inside,
            );
            painter.line_segment([pt(0.42, 0.42), pt(0.42, 0.72)], Stroke::new(1.2, color));
            painter.line_segment([pt(0.58, 0.42), pt(0.58, 0.72)], Stroke::new(1.2, color));
        }
        ControlIcon::Close => {
            painter.line_segment([pt(0.20, 0.20), pt(0.80, 0.80)], s);
            painter.line_segment([pt(0.80, 0.20), pt(0.20, 0.80)], s);
        }
        ControlIcon::Check => {
            painter.add(egui::Shape::line(
                vec![pt(0.16, 0.52), pt(0.40, 0.76), pt(0.84, 0.24)],
                s,
            ));
        }
        ControlIcon::Sun => {
            let c = rect.center();
            let w = rect.width().min(rect.height());
            painter.circle_stroke(c, w * 0.22, s);
            let r1 = w * 0.35;
            let r2 = w * 0.48;
            let ray_stroke = Stroke::new(1.4, color);
            for k in 0..8 {
                let a = (k as f32) * std::f32::consts::FRAC_PI_4;
                painter.line_segment(
                    [
                        pos2(c.x + r1 * a.cos(), c.y + r1 * a.sin()),
                        pos2(c.x + r2 * a.cos(), c.y + r2 * a.sin()),
                    ],
                    ray_stroke,
                );
            }
        }
        ControlIcon::Moon => {
            let c = rect.center();
            let w = rect.width().min(rect.height());
            let r = w * 0.42;
            let a_start = -0.55 * std::f32::consts::PI;
            let sweep = 1.20 * std::f32::consts::PI;
            let mut pts = Vec::with_capacity(34);
            for k in 0..20 {
                let a = a_start - sweep * (k as f32 / 19.0);
                pts.push(pos2(c.x + r * a.cos(), c.y + r * a.sin()));
            }
            let p0 = *pts.last().unwrap_or(&c);
            let p2 = *pts.first().unwrap_or(&c);
            let p1 = pos2(c.x - w * 0.18, c.y + w * 0.18);
            for k in 1..15 {
                let t = k as f32 / 15.0;
                let u = 1.0 - t;
                pts.push(pos2(
                    u * u * p0.x + 2.0 * u * t * p1.x + t * t * p2.x,
                    u * u * p0.y + 2.0 * u * t * p1.y + t * t * p2.y,
                ));
            }
            painter.add(egui::Shape::closed_line(pts, s));
        }
    }
}

pub fn paint_project_icon(ui: &mut Ui, icon_id: &str, size: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    paint_project_icon_in_rect(ui.painter(), rect, icon_id, color);
}

pub fn paint_project_icon_in_rect(painter: &Painter, rect: Rect, icon_id: &str, color: Color32) {
    let s = Stroke::new(1.6, color);
    let pt = |nx: f32, ny: f32| -> Pos2 {
        pos2(
            rect.left() + nx * rect.width(),
            rect.top() + ny * rect.height(),
        )
    };

    match icon_id {
        "globe" => {
            painter.circle_stroke(rect.center(), rect.width() * 0.38, s);
            painter.line_segment([pt(0.12, 0.5), pt(0.88, 0.5)], s);
            painter.line_segment([pt(0.5, 0.12), pt(0.5, 0.88)], s);
        }
        "server" => {
            painter.rect_stroke(
                Rect::from_min_max(pt(0.12, 0.14), pt(0.88, 0.44)),
                0.0,
                s,
                StrokeKind::Inside,
            );
            painter.rect_stroke(
                Rect::from_min_max(pt(0.12, 0.56), pt(0.88, 0.86)),
                0.0,
                s,
                StrokeKind::Inside,
            );
            painter.circle_filled(pt(0.26, 0.29), 1.5, color);
            painter.circle_filled(pt(0.26, 0.71), 1.5, color);
        }
        "database" => {
            painter.rect_stroke(
                Rect::from_min_max(pt(0.18, 0.16), pt(0.82, 0.84)),
                0.0,
                s,
                StrokeKind::Inside,
            );
            painter.line_segment([pt(0.18, 0.38), pt(0.82, 0.38)], s);
            painter.line_segment([pt(0.18, 0.62), pt(0.82, 0.62)], s);
        }
        "cpu" => {
            painter.rect_stroke(
                Rect::from_min_max(pt(0.22, 0.22), pt(0.78, 0.78)),
                0.0,
                s,
                StrokeKind::Inside,
            );
            painter.rect_filled(
                Rect::from_min_max(pt(0.38, 0.38), pt(0.62, 0.62)),
                0.0,
                color,
            );
            for d in [0.35, 0.65] {
                painter.line_segment([pt(d, 0.08), pt(d, 0.22)], s);
                painter.line_segment([pt(d, 0.78), pt(d, 0.92)], s);
                painter.line_segment([pt(0.08, d), pt(0.22, d)], s);
                painter.line_segment([pt(0.78, d), pt(0.92, d)], s);
            }
        }
        "layout" => {
            painter.rect_stroke(rect.shrink(rect.width() * 0.12), 0.0, s, StrokeKind::Inside);
            painter.line_segment([pt(0.12, 0.38), pt(0.88, 0.38)], s);
            painter.line_segment([pt(0.4, 0.38), pt(0.4, 0.88)], s);
        }
        "layers" => {
            for dy in [0.0, 0.2, 0.4] {
                painter.line_segment([pt(0.15, 0.3 + dy), pt(0.5, 0.15 + dy)], s);
                painter.line_segment([pt(0.5, 0.15 + dy), pt(0.85, 0.3 + dy)], s);
                painter.line_segment([pt(0.85, 0.3 + dy), pt(0.5, 0.45 + dy)], s);
                painter.line_segment([pt(0.5, 0.45 + dy), pt(0.15, 0.3 + dy)], s);
            }
        }
        "terminal" => {
            painter.line_segment([pt(0.16, 0.24), pt(0.44, 0.5)], s);
            painter.line_segment([pt(0.44, 0.5), pt(0.16, 0.76)], s);
            painter.line_segment([pt(0.48, 0.76), pt(0.84, 0.76)], s);
        }
        "code" => {
            painter.line_segment([pt(0.35, 0.26), pt(0.12, 0.5)], s);
            painter.line_segment([pt(0.12, 0.5), pt(0.35, 0.74)], s);
            painter.line_segment([pt(0.65, 0.26), pt(0.88, 0.5)], s);
            painter.line_segment([pt(0.88, 0.5), pt(0.65, 0.74)], s);
        }
        "zap" => {
            painter.line_segment([pt(0.56, 0.12), pt(0.18, 0.54)], s);
            painter.line_segment([pt(0.18, 0.54), pt(0.52, 0.54)], s);
            painter.line_segment([pt(0.52, 0.54), pt(0.44, 0.88)], s);
            painter.line_segment([pt(0.44, 0.88), pt(0.82, 0.46)], s);
            painter.line_segment([pt(0.82, 0.46), pt(0.48, 0.46)], s);
            painter.line_segment([pt(0.48, 0.46), pt(0.56, 0.12)], s);
        }
        "cloud" => {
            painter.rect_stroke(
                Rect::from_min_max(pt(0.14, 0.36), pt(0.86, 0.78)),
                0.0,
                s,
                StrokeKind::Inside,
            );
            painter.rect_stroke(
                Rect::from_min_max(pt(0.28, 0.2), pt(0.7, 0.36)),
                0.0,
                s,
                StrokeKind::Inside,
            );
        }
        "shield" => {
            painter.line_segment([pt(0.5, 0.12), pt(0.82, 0.24)], s);
            painter.line_segment([pt(0.82, 0.24), pt(0.76, 0.66)], s);
            painter.line_segment([pt(0.76, 0.66), pt(0.5, 0.88)], s);
            painter.line_segment([pt(0.5, 0.88), pt(0.24, 0.66)], s);
            painter.line_segment([pt(0.24, 0.66), pt(0.18, 0.24)], s);
            painter.line_segment([pt(0.18, 0.24), pt(0.5, 0.12)], s);
        }
        "smartphone" => {
            painter.rect_stroke(
                Rect::from_min_max(pt(0.26, 0.12), pt(0.74, 0.88)),
                0.0,
                s,
                StrokeKind::Inside,
            );
            painter.circle_filled(pt(0.5, 0.76), 1.6, color);
        }
        "shopping-bag" => {
            painter.rect_stroke(
                Rect::from_min_max(pt(0.18, 0.32), pt(0.82, 0.86)),
                0.0,
                s,
                StrokeKind::Inside,
            );
            painter.line_segment([pt(0.34, 0.32), pt(0.34, 0.16)], s);
            painter.line_segment([pt(0.34, 0.16), pt(0.66, 0.16)], s);
            painter.line_segment([pt(0.66, 0.16), pt(0.66, 0.32)], s);
        }
        "activity" => {
            painter.line_segment([pt(0.08, 0.5), pt(0.28, 0.5)], s);
            painter.line_segment([pt(0.28, 0.5), pt(0.42, 0.18)], s);
            painter.line_segment([pt(0.42, 0.18), pt(0.58, 0.82)], s);
            painter.line_segment([pt(0.58, 0.82), pt(0.72, 0.5)], s);
            painter.line_segment([pt(0.72, 0.5), pt(0.92, 0.5)], s);
        }
        "compass" => {
            painter.circle_stroke(rect.center(), rect.width() * 0.38, s);
            painter.line_segment([pt(0.35, 0.65), pt(0.65, 0.35)], s);
        }
        "folder" => {
            painter.rect_stroke(
                Rect::from_min_max(pt(0.12, 0.28), pt(0.88, 0.82)),
                0.0,
                s,
                StrokeKind::Inside,
            );
            painter.line_segment([pt(0.12, 0.28), pt(0.2, 0.16)], s);
            painter.line_segment([pt(0.2, 0.16), pt(0.48, 0.16)], s);
            painter.line_segment([pt(0.48, 0.16), pt(0.54, 0.28)], s);
        }
        "star" => {
            painter.line_segment([pt(0.5, 0.12), pt(0.62, 0.4)], s);
            painter.line_segment([pt(0.62, 0.4), pt(0.88, 0.42)], s);
            painter.line_segment([pt(0.88, 0.42), pt(0.68, 0.62)], s);
            painter.line_segment([pt(0.68, 0.62), pt(0.74, 0.88)], s);
            painter.line_segment([pt(0.74, 0.88), pt(0.5, 0.74)], s);
            painter.line_segment([pt(0.5, 0.74), pt(0.26, 0.88)], s);
            painter.line_segment([pt(0.26, 0.88), pt(0.32, 0.62)], s);
            painter.line_segment([pt(0.32, 0.62), pt(0.12, 0.42)], s);
            painter.line_segment([pt(0.12, 0.42), pt(0.38, 0.4)], s);
            painter.line_segment([pt(0.38, 0.4), pt(0.5, 0.12)], s);
        }
        "rocket" => {
            painter.line_segment([pt(0.5, 0.12), pt(0.75, 0.56)], s);
            painter.line_segment([pt(0.75, 0.56), pt(0.5, 0.74)], s);
            painter.line_segment([pt(0.5, 0.74), pt(0.25, 0.56)], s);
            painter.line_segment([pt(0.25, 0.56), pt(0.5, 0.12)], s);
            painter.line_segment([pt(0.34, 0.76), pt(0.22, 0.88)], s);
            painter.line_segment([pt(0.66, 0.76), pt(0.78, 0.88)], s);
        }
        "coffee" => {
            painter.rect_stroke(
                Rect::from_min_max(pt(0.16, 0.34), pt(0.72, 0.84)),
                0.0,
                s,
                StrokeKind::Inside,
            );
            painter.rect_stroke(
                Rect::from_min_max(pt(0.72, 0.42), pt(0.86, 0.68)),
                0.0,
                s,
                StrokeKind::Inside,
            );
            painter.line_segment([pt(0.32, 0.16), pt(0.32, 0.28)], s);
            painter.line_segment([pt(0.52, 0.16), pt(0.52, 0.28)], s);
        }
        "tool" => {
            painter.line_segment([pt(0.22, 0.78), pt(0.78, 0.22)], s);
            painter.rect_stroke(
                Rect::from_min_max(pt(0.62, 0.14), pt(0.86, 0.38)),
                0.0,
                s,
                StrokeKind::Inside,
            );
        }
        "feather" => {
            painter.line_segment([pt(0.18, 0.82), pt(0.82, 0.18)], s);
            painter.line_segment([pt(0.38, 0.62), pt(0.76, 0.62)], s);
            painter.line_segment([pt(0.54, 0.46), pt(0.82, 0.46)], s);
        }
        "monitor" => {
            painter.rect_stroke(
                Rect::from_min_max(pt(0.12, 0.18), pt(0.88, 0.68)),
                0.0,
                s,
                StrokeKind::Inside,
            );
            painter.line_segment([pt(0.5, 0.68), pt(0.5, 0.84)], s);
            painter.line_segment([pt(0.3, 0.84), pt(0.7, 0.84)], s);
        }
        "lock" => {
            painter.rect_stroke(
                Rect::from_min_max(pt(0.18, 0.44), pt(0.82, 0.86)),
                0.0,
                s,
                StrokeKind::Inside,
            );
            painter.line_segment([pt(0.32, 0.44), pt(0.32, 0.2)], s);
            painter.line_segment([pt(0.32, 0.2), pt(0.68, 0.2)], s);
            painter.line_segment([pt(0.68, 0.2), pt(0.68, 0.44)], s);
        }
        _ => {
            // "box" default geometric cube
            painter.line_segment([pt(0.5, 0.12), pt(0.84, 0.3)], s);
            painter.line_segment([pt(0.84, 0.3), pt(0.84, 0.7)], s);
            painter.line_segment([pt(0.84, 0.7), pt(0.5, 0.88)], s);
            painter.line_segment([pt(0.5, 0.88), pt(0.16, 0.7)], s);
            painter.line_segment([pt(0.16, 0.7), pt(0.16, 0.3)], s);
            painter.line_segment([pt(0.16, 0.3), pt(0.5, 0.12)], s);
            painter.line_segment([pt(0.16, 0.3), pt(0.5, 0.48)], s);
            painter.line_segment([pt(0.5, 0.48), pt(0.84, 0.3)], s);
            painter.line_segment([pt(0.5, 0.48), pt(0.5, 0.88)], s);
        }
    }
}
