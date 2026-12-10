//! egui spike: the sessions list in eframe 0.38 (glow, vsync off). Virtualisation is egui's
//! own `ScrollArea::show_rows` (only the visible range is built), the scroll offset is set
//! from the shared schedule each frame. Each row: one `allocate_exact_size` with
//! `Sense::click` (hit-test/focus/interaction id like a widget) + painter calls; text via
//! `painter.text` (egui's galley cache: a row's strings are laid out once, then re-used).
//! Frame = start-to-start of `ui` (includes tessellation, GL render and swap).
use eframe::egui::{self, Align2, Color32, FontFamily, FontId, Pos2, Rect, Sense, Stroke, Vec2, pos2, vec2};
use listdata::{FRAMES, H, HEAD_H, Mark, ROW_H, Session, Stats, W, cols, schedule, theme, timed};
use std::time::{Duration, Instant};

const LABEL: &str = "egui-list";

fn c(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

fn sans(px: f32) -> FontId {
    FontId::new(px, FontFamily::Proportional)
}
fn semi(px: f32) -> FontId {
    FontId::new(px, FontFamily::Name("semi".into()))
}
fn mono(px: f32) -> FontId {
    FontId::new(px, FontFamily::Monospace)
}

fn mark(p: &egui::Painter, center: Pos2, m: Mark) {
    let col = c(listdata::mark_rgb(m));
    let r = Rect::from_center_size(center, vec2(10.0, 10.0));
    match m {
        Mark::Blocked => {
            p.rect_filled(r, 1.0, col);
        }
        Mark::Stuck => {
            p.rect_stroke(r.shrink(1.0), 1.0, Stroke::new(2.0, col), egui::StrokeKind::Middle);
        }
        Mark::Flowing => {
            p.circle_filled(center, 5.0, col);
        }
        Mark::Ready => {
            p.rect_filled(Rect::from_min_size(r.min, vec2(10.0, 3.0)), 0.0, col);
            p.rect_filled(Rect::from_min_size(pos2(r.min.x, r.max.y - 3.0), vec2(10.0, 3.0)), 0.0, col);
        }
        Mark::Rest => {
            p.circle_stroke(center, 4.0, Stroke::new(2.0, col));
        }
    }
}

fn text_in(p: &egui::Painter, x: f32, w: f32, rect: Rect, s: &str, font: FontId, col: Color32) {
    let cell = Rect::from_min_max(pos2(x, rect.min.y), pos2(x + w, rect.max.y));
    p.with_clip_rect(cell.intersect(p.clip_rect())).text(pos2(x, rect.center().y), Align2::LEFT_CENTER, s, font, col);
}

fn row(ui: &mut egui::Ui, s: &Session, selected: bool) {
    let (rect, _resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H as f32), Sense::click());
    let p = ui.painter();
    if selected {
        p.rect_filled(rect, 0.0, c(theme::SEL));
        p.rect_filled(Rect::from_min_size(rect.min, vec2(3.0, rect.height())), 0.0, c(theme::ACC));
    }
    // Right-to-left fixed cells, title takes the rest (the lens flex row).
    let mut x = rect.max.x - cols::PAD_R - cols::AGE_W;
    let age_x = x;
    x -= cols::GAP + cols::UNREAD_W;
    let unread_x = x;
    x -= cols::GAP + cols::REASON_W;
    let reason_x = x;
    x -= cols::GAP + cols::PR_W;
    let pr_x = x;
    x -= cols::GAP + cols::BRANCH_W;
    let branch_x = x;
    x -= cols::GAP + cols::REPO_W;
    let repo_x = x;
    let mark_x = rect.min.x + 3.0 + cols::PAD_L;
    let title_x = mark_x + cols::MARK + cols::GAP;
    mark(p, pos2(mark_x + 5.0, rect.center().y), s.mark);
    let tf = if selected { semi(12.0) } else { sans(12.0) };
    text_in(p, title_x, repo_x - cols::GAP - title_x, rect, &s.title, tf, c(theme::FG));
    text_in(p, repo_x, cols::REPO_W, rect, s.repo, sans(11.0), c(theme::DIM));
    text_in(p, branch_x, cols::BRANCH_W, rect, &s.branch, mono(11.0), c(theme::FAINT));
    if !s.pr.is_empty() {
        let g = p.layout_no_wrap(s.pr.clone(), sans(11.0), c(theme::ACC));
        let b = Rect::from_min_size(pos2(pr_x, rect.center().y - 8.0), vec2(g.size().x + 12.0, 16.0));
        p.rect_filled(b, 8.0, c(theme::BADGE));
        p.galley(pos2(pr_x + 6.0, rect.center().y - g.size().y / 2.0), g, Color32::WHITE);
    }
    text_in(p, reason_x, cols::REASON_W, rect, s.reason, sans(11.0), c(theme::DIM));
    if s.unread {
        p.circle_filled(pos2(unread_x + 3.0, rect.center().y), 3.0, c(theme::ACC));
    }
    p.text(pos2(age_x + cols::AGE_W, rect.center().y), Align2::RIGHT_CENTER, &s.age, mono(11.0), c(theme::DIM));
}

fn draw(ui: &mut egui::Ui, fleet: &[Session], frame: usize) {
    let (scroll, sel) = schedule(frame);
    let full = Rect::from_min_size(Pos2::ZERO, vec2(W as f32, H as f32));
    let p = ui.painter();
    p.rect_filled(full, 0.0, c(theme::PANEL));
    let head = Rect::from_min_size(Pos2::ZERO, vec2(W as f32, HEAD_H as f32));
    p.text(pos2(14.0, head.center().y), Align2::LEFT_CENTER, "Sessions", semi(13.0), c(theme::FG));
    p.text(pos2(90.0, head.center().y), Align2::LEFT_CENTER, format!("{} · row {}", listdata::N, sel + 1), sans(12.0), c(theme::DIM));
    p.hline(0.0..=W as f32, HEAD_H as f32 - 0.5, Stroke::new(1.0, c(theme::BD)));
    let body = Rect::from_min_max(pos2(0.0, HEAD_H as f32), pos2(W as f32, H as f32));
    ui.scope_builder(egui::UiBuilder::new().max_rect(body), |ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        egui::ScrollArea::vertical()
            .vertical_scroll_offset(scroll as f32)
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .auto_shrink([false, false])
            .show_rows(ui, ROW_H as f32, fleet.len(), |ui, range| {
                for i in range {
                    row(ui, &fleet[i], i == sel);
                }
            });
    });
}

struct App {
    fleet: Vec<Session>,
    stats: Stats,
    frame: usize,
    last: Option<Instant>,
    hold: Option<Instant>,
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if let Some(t) = self.hold {
            if Instant::now() >= t {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            } else {
                ctx.request_repaint_after(t - Instant::now());
            }
            draw(ui, &self.fleet, FRAMES - 1);
            return;
        }
        if self.last.is_some() {
            self.stats.end();
            if let Some(cpu) = frame.info().cpu_usage {
                self.stats.add_part("eframe_cpu_usage_prev(ui+tessellate+gl_calls)", Duration::from_secs_f32(cpu));
            }
        }
        self.last = Some(Instant::now());
        if self.frame == FRAMES {
            self.stats.report(LABEL);
            let hold = std::env::var("HOLD_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
            self.hold = Some(Instant::now() + Duration::from_millis(hold));
            ctx.request_repaint();
            return;
        }
        self.stats.begin();
        let t = Instant::now();
        timed(&mut self.stats, "ui_rows_layout_paint", || draw(ui, &self.fleet, self.frame));
        self.stats.add_part("ui_total", t.elapsed());
        listdata::first_frame(LABEL);
        self.frame += 1;
        ctx.request_repaint();
    }
}

fn main() -> eframe::Result {
    let opts = eframe::NativeOptions {
        glow_options: eframe::egui_glow::GlowConfiguration { vsync: false, ..Default::default() },
        viewport: egui::ViewportBuilder::default().with_inner_size([W as f32, H as f32]).with_title(LABEL),
        ..Default::default()
    };
    eframe::run_native(
        LABEL,
        opts,
        Box::new(|cc| {
            let mut fonts = egui::FontDefinitions::default();
            for (name, path) in [
                ("inter", "/usr/share/fonts/opentype/inter/Inter-Regular.otf"),
                ("semi", "/usr/share/fonts/opentype/inter/Inter-SemiBold.otf"),
                ("jbm", "/usr/share/fonts/truetype/jetbrains-mono/JetBrainsMono-Regular.ttf"),
            ] {
                let data = egui::FontData::from_owned(std::fs::read(path).unwrap());
                fonts.font_data.insert(name.into(), data.into());
            }
            fonts.families.get_mut(&FontFamily::Proportional).unwrap().insert(0, "inter".into());
            fonts.families.get_mut(&FontFamily::Monospace).unwrap().insert(0, "jbm".into());
            fonts.families.insert(FontFamily::Name("semi".into()), vec!["semi".into(), "inter".into()]);
            cc.egui_ctx.set_fonts(fonts);
            cc.egui_ctx.set_pixels_per_point(1.0);
            Ok(Box::new(App { fleet: listdata::fleet(), stats: Stats::default(), frame: 0, last: None, hold: None }))
        }),
    )
}
