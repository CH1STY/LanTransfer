use eframe::egui::*;

pub const INK: Color32 = Color32::from_rgb(39, 40, 65);
pub const MUTED: Color32 = Color32::from_rgb(96, 99, 118);
pub const PURPLE: Color32 = Color32::from_rgb(64, 64, 92);
pub const LINE: Color32 = Color32::from_rgb(220, 221, 232);
pub const CANVAS: Color32 = Color32::from_rgb(250, 250, 253);
pub const MINT: Color32 = Color32::from_rgb(118, 216, 177);
pub const CORAL: Color32 = Color32::from_rgb(247, 154, 145);
pub const GOLD: Color32 = Color32::from_rgb(248, 217, 151);
pub const BLUE: Color32 = Color32::from_rgb(99, 166, 221);

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}
impl Appearance {
    pub fn label(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Light => "Light",
            Self::Dark => "Dark",
        }
    }
    pub fn apply(self, ctx: &Context) {
        ctx.set_theme(match self {
            Self::System => ThemePreference::System,
            Self::Light => ThemePreference::Light,
            Self::Dark => ThemePreference::Dark,
        });
    }
}
#[derive(Clone, Copy)]
pub struct Palette {
    pub ink: Color32,
    pub muted: Color32,
    pub surface: Color32,
    pub canvas: Color32,
    pub line: Color32,
    pub accent: Color32,
    pub primary: Color32,
    pub input: Color32,
}
impl Palette {
    pub fn new(dark: bool) -> Self {
        if dark {
            Self {
                ink: Color32::from_rgb(232, 233, 242),
                muted: Color32::from_rgb(163, 166, 188),
                surface: Color32::from_rgb(31, 33, 47),
                canvas: Color32::from_rgb(23, 25, 37),
                line: Color32::from_rgb(53, 56, 76),
                accent: Color32::from_rgb(179, 167, 234),
                primary: Color32::from_rgb(92, 79, 143),
                input: Color32::from_rgb(39, 42, 58),
            }
        } else {
            Self {
                ink: INK,
                muted: MUTED,
                surface: Color32::WHITE,
                canvas: CANVAS,
                line: LINE,
                accent: PURPLE,
                primary: PURPLE,
                input: Color32::from_rgb(245, 245, 248),
            }
        }
    }
}
pub fn palette(ui: &Ui) -> Palette {
    Palette::new(ui.visuals().dark_mode)
}
pub fn install(ctx: &Context) {
    let mut fonts = FontDefinitions::default();
    if let Ok(data) = std::fs::read("C:/Windows/Fonts/segoeui.ttf") {
        fonts
            .font_data
            .insert("segoe".into(), FontData::from_owned(data).into());
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "segoe".into());
    }
    ctx.set_fonts(fonts);
    for mode in [Theme::Light, Theme::Dark] {
        let dark = mode == Theme::Dark;
        let c = Palette::new(dark);
        let mut s = (*ctx.style_of(mode)).clone();
        s.visuals = if dark {
            Visuals::dark()
        } else {
            Visuals::light()
        };
        for (kind, size) in [
            (TextStyle::Heading, 25.0),
            (TextStyle::Body, 14.0),
            (TextStyle::Button, 14.0),
            (TextStyle::Small, 12.0),
            (TextStyle::Monospace, 12.0),
        ] {
            s.text_styles.get_mut(&kind).unwrap().size = size;
        }
        s.spacing.item_spacing = vec2(10.0, 10.0);
        s.spacing.button_padding = vec2(14.0, 9.0);
        s.visuals.override_text_color = Some(c.ink);
        s.visuals.panel_fill = c.surface;
        s.visuals.window_fill = c.surface;
        s.visuals.extreme_bg_color = c.input;
        s.visuals.faint_bg_color = c.canvas;
        s.visuals.selection.bg_fill = c.primary;
        s.visuals.selection.stroke.color = Color32::WHITE;
        s.visuals.widgets.noninteractive.bg_fill = c.input;
        s.visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, c.line);
        s.visuals.widgets.inactive.bg_fill = c.surface;
        s.visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, c.line);
        s.visuals.widgets.hovered.bg_fill = if dark {
            Color32::from_rgb(54, 52, 76)
        } else {
            Color32::from_rgb(242, 241, 248)
        };
        s.visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, c.accent);
        s.visuals.widgets.active.bg_fill = c.input;
        s.visuals.widgets.inactive.weak_bg_fill = c.input;
        s.visuals.widgets.hovered.weak_bg_fill = s.visuals.widgets.hovered.bg_fill;
        s.visuals.widgets.active.weak_bg_fill = c.line;
        for widgets in [
            &mut s.visuals.widgets.inactive,
            &mut s.visuals.widgets.hovered,
            &mut s.visuals.widgets.active,
        ] {
            widgets.corner_radius = CornerRadius::same(9);
        }
        s.visuals.window_corner_radius = CornerRadius::same(16);
        ctx.set_style_of(mode, s);
    }
}
pub fn card(ui: &Ui) -> Frame {
    let c = palette(ui);
    Frame::new()
        .fill(c.surface)
        .stroke(Stroke::new(1.0_f32, c.line))
        .corner_radius(14)
        .inner_margin(18)
}
pub fn muted(ui: &mut Ui, text: impl Into<String>) {
    ui.add(Label::new(RichText::new(text).color(palette(ui).muted).size(12.0)).wrap());
}
pub fn title(ui: &mut Ui, text: &str) {
    ui.label(
        RichText::new(text)
            .strong()
            .size(16.0)
            .color(palette(ui).ink),
    );
}
pub fn primary<'a>(ui: &Ui, text: &'a str) -> Button<'a> {
    Button::new(RichText::new(text).color(Color32::WHITE))
        .fill(palette(ui).primary)
        .stroke(Stroke::NONE)
        .corner_radius(9)
        .min_size(vec2(0.0, 38.0))
}
pub fn file_color(ui: &Ui, color: Color32) -> Color32 {
    if color == PURPLE {
        palette(ui).accent
    } else {
        color
    }
}
pub fn badge(ui: &mut Ui, text: &str, color: Color32) {
    Frame::new()
        .fill(color.gamma_multiply(0.13))
        .corner_radius(20)
        .inner_margin(Margin::symmetric(10, 5))
        .show(ui, |ui| {
            ui.label(RichText::new(text).color(color).size(11.0).strong());
        });
}

#[derive(Clone, Copy)]
pub enum Icon {
    Folder,
    File,
    Send,
    Receive,
    Grid,
    Shield,
    Link,
    Search,
    Image,
    Music,
    Video,
}
pub fn draw_icon(p: &Painter, rect: Rect, icon: Icon, color: Color32) {
    let r = rect.shrink(rect.width() * 0.12);
    let a = r.min;
    let w = r.width();
    let h = r.height();
    let pt = |x: f32, y: f32| pos2(a.x + x * w, a.y + y * h);
    let stroke = Stroke::new(1.6_f32, color);
    let line = |from, to| {
        p.line_segment([from, to], stroke);
    };
    match icon {
        Icon::Folder => {
            let points = vec![
                pt(0.0, 0.22),
                pt(0.38, 0.22),
                pt(0.5, 0.36),
                pt(1.0, 0.36),
                pt(1.0, 0.86),
                pt(0.0, 0.86),
                pt(0.0, 0.22),
            ];
            p.add(Shape::line(points, stroke));
            line(pt(0.0, 0.43), pt(1.0, 0.43));
        }
        Icon::File => {
            p.add(Shape::line(
                vec![
                    pt(0.2, 0.05),
                    pt(0.67, 0.05),
                    pt(0.88, 0.28),
                    pt(0.88, 0.95),
                    pt(0.2, 0.95),
                    pt(0.2, 0.05),
                ],
                stroke,
            ));
            line(pt(0.66, 0.05), pt(0.66, 0.3));
            line(pt(0.66, 0.3), pt(0.88, 0.3));
            line(pt(0.36, 0.52), pt(0.71, 0.52));
            line(pt(0.36, 0.7), pt(0.71, 0.7));
        }
        Icon::Send | Icon::Receive => {
            line(pt(0.15, 0.7), pt(0.15, 0.95));
            line(pt(0.15, 0.95), pt(0.85, 0.95));
            line(pt(0.85, 0.95), pt(0.85, 0.7));
            let (top, bottom) = if matches!(icon, Icon::Send) {
                (0.08, 0.7)
            } else {
                (0.72, 0.1)
            };
            line(pt(0.5, top), pt(0.5, bottom));
            let dir = if top < bottom { 1.0 } else { -1.0 };
            line(pt(0.5, top), pt(0.28, top + dir * 0.22));
            line(pt(0.5, top), pt(0.72, top + dir * 0.22));
        }
        Icon::Grid => {
            for x in [0.05, 0.58] {
                for y in [0.05, 0.58] {
                    p.rect_stroke(
                        Rect::from_min_size(pt(x, y), vec2(w * 0.32, h * 0.32)),
                        2,
                        stroke,
                        StrokeKind::Inside,
                    );
                }
            }
        }
        Icon::Shield => {
            p.add(Shape::line(
                vec![
                    pt(0.5, 0.03),
                    pt(0.9, 0.2),
                    pt(0.84, 0.68),
                    pt(0.5, 0.97),
                    pt(0.16, 0.68),
                    pt(0.1, 0.2),
                    pt(0.5, 0.03),
                ],
                stroke,
            ));
            line(pt(0.3, 0.47), pt(0.45, 0.64));
            line(pt(0.45, 0.64), pt(0.73, 0.34));
        }
        Icon::Link => {
            p.circle_stroke(pt(0.34, 0.65), w * 0.23, stroke);
            p.circle_stroke(pt(0.66, 0.34), w * 0.23, stroke);
            line(pt(0.33, 0.67), pt(0.67, 0.33));
        }
        Icon::Search => {
            p.circle_stroke(pt(0.4, 0.4), w * 0.31, stroke);
            line(pt(0.63, 0.63), pt(0.95, 0.95));
        }
        Icon::Image => {
            p.rect_stroke(r.shrink(1.0), 3, stroke, StrokeKind::Inside);
            p.circle_filled(pt(0.7, 0.3), w * 0.08, color);
            p.add(Shape::line(
                vec![
                    pt(0.12, 0.8),
                    pt(0.4, 0.5),
                    pt(0.6, 0.72),
                    pt(0.75, 0.58),
                    pt(0.9, 0.8),
                ],
                stroke,
            ));
        }
        Icon::Music => {
            line(pt(0.4, 0.75), pt(0.4, 0.13));
            line(pt(0.4, 0.13), pt(0.85, 0.04));
            line(pt(0.85, 0.04), pt(0.85, 0.65));
            p.circle_filled(pt(0.26, 0.78), w * 0.15, color);
            p.circle_filled(pt(0.71, 0.68), w * 0.15, color);
        }
        Icon::Video => {
            p.rect_stroke(r.shrink(1.0), 4, stroke, StrokeKind::Inside);
            p.add(Shape::convex_polygon(
                vec![pt(0.4, 0.25), pt(0.75, 0.5), pt(0.4, 0.75)],
                color,
                Stroke::NONE,
            ));
        }
    }
}
pub fn icon(ui: &mut Ui, kind: Icon, size: f32, color: Color32) {
    let (r, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    draw_icon(ui.painter(), r, kind, color);
}
pub fn nav(ui: &mut Ui, text: &str, kind: Icon, selected: bool) -> Response {
    let c = palette(ui);
    let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::click());
    if selected || response.hovered() {
        ui.painter()
            .rect_filled(r, 10, if selected { c.primary } else { c.canvas });
    }
    let color = if selected { Color32::WHITE } else { c.ink };
    let compact = r.width() < 100.0;
    draw_icon(
        ui.painter(),
        Rect::from_min_size(
            if compact {
                r.center() - vec2(10.0, 10.0)
            } else {
                r.min + vec2(14.0, 12.0)
            },
            vec2(20.0, 20.0),
        ),
        kind,
        color,
    );
    if !compact {
        ui.painter().text(
            r.min + vec2(47.0, 22.0),
            Align2::LEFT_CENTER,
            text,
            FontId::proportional(14.0),
            color,
        );
    }
    response.on_hover_text(text)
}

pub fn stat_card(
    ui: &mut Ui,
    width: f32,
    name: &str,
    count: usize,
    kind: Icon,
    color: Color32,
    selected: bool,
) {
    let c = palette(ui);
    Frame::new()
        .fill(if selected { c.primary } else { c.surface })
        .stroke(Stroke::new(1.0_f32, c.line))
        .corner_radius(12)
        .inner_margin(14)
        .show(ui, |ui| {
            ui.vertical(|ui| {
                ui.set_width((width - 30.0).max(40.0));
                ui.set_min_height(91.0);
                icon(
                    ui,
                    kind,
                    23.0,
                    if selected { Color32::WHITE } else { color },
                );
                ui.add_space(5.0);
                ui.label(RichText::new(format!("{count} selected")).size(11.0).color(
                    if selected {
                        Color32::from_gray(220)
                    } else {
                        c.muted
                    },
                ));
                ui.add(
                    Label::new(RichText::new(name).size(13.0).strong().color(if selected {
                        Color32::WHITE
                    } else {
                        c.ink
                    }))
                    .wrap(),
                );
            });
        });
}
pub fn file_kind(path: &std::path::Path) -> (Icon, Color32, &'static str) {
    if path.is_dir() {
        return (Icon::Folder, GOLD, "Folder");
    }
    match path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "heic" => (Icon::Image, BLUE, "Photo"),
        "mp4" | "mkv" | "mov" | "avi" | "webm" => (Icon::Video, CORAL, "Video"),
        "mp3" | "wav" | "flac" | "ogg" | "m4a" => (Icon::Music, MINT, "Audio"),
        _ => (Icon::File, PURPLE, "Document"),
    }
}
pub fn donut(ui: &mut Ui, values: &[usize; 4], label: &str, detail: &str) {
    let c = palette(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 180.0), Sense::hover());
    let center = rect.center();
    let radius = 65.0;
    let width: f32 = 22.0;
    ui.painter()
        .circle_stroke(center, radius, Stroke::new(width, c.line));
    let total = values.iter().sum::<usize>().max(1) as f32;
    let mut angle = -std::f32::consts::FRAC_PI_2;
    for (count, color) in values.iter().zip([c.accent, MINT, CORAL, GOLD]) {
        let end = angle + *count as f32 / total * std::f32::consts::TAU;
        if *count > 0 {
            let points = (0..=80)
                .map(|i| {
                    let t = angle + (end - angle) * i as f32 / 80.0;
                    center + vec2(t.cos(), t.sin()) * radius
                })
                .collect::<Vec<_>>();
            ui.painter()
                .add(Shape::line(points, Stroke::new(width, color)));
        }
        angle = end;
    }
    ui.painter().text(
        center - vec2(0.0, 9.0),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(24.0),
        c.ink,
    );
    ui.painter().text(
        center + vec2(0.0, 17.0),
        Align2::CENTER_CENTER,
        detail,
        FontId::proportional(11.0),
        c.muted,
    );
}

// A progress ring has a neutral remainder; category colors belong to the share overview.
pub fn progress_ring(ui: &mut Ui, value: f32, label: &str, detail: &str) {
    let c = palette(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 170.0), Sense::hover());
    let center = rect.center();
    let radius = 60.0;
    ui.painter()
        .circle_stroke(center, radius, Stroke::new(18.0_f32, c.line));
    if value > 0.0 {
        let points = (0..=120)
            .map(|i| {
                let a = -std::f32::consts::FRAC_PI_2
                    + value.clamp(0.0, 1.0) * std::f32::consts::TAU * i as f32 / 120.0;
                center + vec2(a.cos(), a.sin()) * radius
            })
            .collect::<Vec<_>>();
        ui.painter()
            .add(Shape::line(points, Stroke::new(18.0_f32, c.accent)));
    }
    ui.painter().text(
        center - vec2(0.0, 9.0),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(24.0),
        c.ink,
    );
    ui.painter().text(
        center + vec2(0.0, 17.0),
        Align2::CENTER_CENTER,
        detail,
        FontId::proportional(11.0),
        c.muted,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn system_theme_tracks_input_and_manual_override_wins() {
        let ctx = Context::default();
        install(&ctx);
        Appearance::System.apply(&ctx);
        let _ = ctx.run(
            RawInput {
                system_theme: Some(Theme::Dark),
                ..Default::default()
            },
            |_| {},
        );
        assert_eq!(ctx.theme(), Theme::Dark);
        assert!(ctx.style().visuals.dark_mode);
        Appearance::Light.apply(&ctx);
        let _ = ctx.run(
            RawInput {
                system_theme: Some(Theme::Dark),
                ..Default::default()
            },
            |_| {},
        );
        assert_eq!(ctx.theme(), Theme::Light);
        Appearance::System.apply(&ctx);
        let _ = ctx.run(
            RawInput {
                system_theme: Some(Theme::Light),
                ..Default::default()
            },
            |_| {},
        );
        assert_eq!(ctx.theme(), Theme::Light);
        let _ = ctx.run(
            RawInput {
                system_theme: Some(Theme::Dark),
                ..Default::default()
            },
            |_| {},
        );
        assert_eq!(ctx.theme(), Theme::Dark);
    }
}
