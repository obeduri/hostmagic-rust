use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, FontId};
use hostmagic_core::process::strip_ansi;

pub fn strip_ansi_clean(raw: &str) -> String {
    strip_ansi(raw)
}

fn ansi_code_to_color(code: u32, bright: bool, default_fg: Color32) -> Option<Color32> {
    match code {
        30 => Some(if bright {
            Color32::from_rgb(0x66, 0x66, 0x66)
        } else {
            Color32::from_rgb(0x3a, 0x3a, 0x3a)
        }),
        31 => Some(if bright {
            Color32::from_rgb(0xf8, 0x71, 0x71)
        } else {
            Color32::from_rgb(0xe0, 0x4f, 0x4f)
        }),
        32 => Some(if bright {
            Color32::from_rgb(0x6e, 0xe7, 0x9d)
        } else {
            Color32::from_rgb(0x34, 0xd3, 0x99)
        }),
        33 => Some(if bright {
            Color32::from_rgb(0xfd, 0xe0, 0x47)
        } else {
            Color32::from_rgb(0xfb, 0xbf, 0x24)
        }),
        34 => Some(if bright {
            Color32::from_rgb(0x93, 0xc5, 0xfd)
        } else {
            Color32::from_rgb(0x60, 0xa5, 0xfa)
        }),
        35 => Some(if bright {
            Color32::from_rgb(0xd8, 0xb4, 0xfe)
        } else {
            Color32::from_rgb(0xc0, 0x84, 0xfc)
        }),
        36 => Some(if bright {
            Color32::from_rgb(0x67, 0xe8, 0xf9)
        } else {
            Color32::from_rgb(0x22, 0xd3, 0xee)
        }),
        37 => Some(Color32::from_rgb(0xf4, 0xf3, 0xee)),
        90 => Some(Color32::from_rgb(0x88, 0x86, 0x7e)),
        91 => Some(Color32::from_rgb(0xf8, 0x71, 0x71)),
        92 => Some(Color32::from_rgb(0x6e, 0xe7, 0x9d)),
        93 => Some(Color32::from_rgb(0xfd, 0xe0, 0x47)),
        94 => Some(Color32::from_rgb(0x93, 0xc5, 0xfd)),
        95 => Some(Color32::from_rgb(0xd8, 0xb4, 0xfe)),
        96 => Some(Color32::from_rgb(0x67, 0xe8, 0xf9)),
        97 => Some(Color32::WHITE),
        39 => Some(default_fg),
        _ => None,
    }
}

pub fn parse_ansi_to_layout_job(
    lines: &[String],
    font_id: &FontId,
    default_fg: Color32,
) -> LayoutJob {
    let mut job = LayoutJob::default();
    for (line_idx, line) in lines.iter().enumerate() {
        let mut fg = default_fg;
        let mut bold = false;
        let mut rest = line.as_str();

        while let Some(esc_pos) = rest.find('\x1b') {
            if esc_pos > 0 {
                let text = &rest[..esc_pos];
                job.append(
                    text,
                    0.0,
                    TextFormat {
                        font_id: font_id.clone(),
                        color: fg,
                        ..Default::default()
                    },
                );
            }
            let after_esc = &rest[esc_pos + 1..];
            if let Some(after_bracket) = after_esc.strip_prefix('[')
                && let Some(cmd_pos) = after_bracket.find(|c: char| c.is_ascii_alphabetic())
            {
                let params = &after_bracket[..cmd_pos];
                let cmd_char = after_bracket.as_bytes()[cmd_pos] as char;
                if cmd_char == 'm' {
                    for code_str in params.split(';') {
                        let code = code_str.parse::<u32>().unwrap_or(0);
                        match code {
                            0 => {
                                fg = default_fg;
                                bold = false;
                            }
                            1 => bold = true,
                            2 => {
                                fg = default_fg.gamma_multiply(0.65);
                            }
                            22 => bold = false,
                            c => {
                                if let Some(col) = ansi_code_to_color(c, bold, default_fg) {
                                    fg = col;
                                }
                            }
                        }
                    }
                }
                rest = &after_bracket[cmd_pos + 1..];
                continue;
            }
            rest = after_esc;
        }

        if !rest.is_empty() {
            job.append(
                rest,
                0.0,
                TextFormat {
                    font_id: font_id.clone(),
                    color: fg,
                    ..Default::default()
                },
            );
        }
        if line_idx + 1 < lines.len() {
            job.append(
                "\n",
                0.0,
                TextFormat {
                    font_id: font_id.clone(),
                    color: default_fg,
                    ..Default::default()
                },
            );
        }
    }
    job
}
