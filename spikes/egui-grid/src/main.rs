//! egui spike: the 235x49 grid painted by egui (eframe, glow backend, vsync off). One
//! `LayoutJob` per row (a section per colour/bold run, the bg as the section background);
//! egui's own galley cache re-uses rows whose job did not change. Timed: `ui` (vt + jobs +
//! galley layout + paint commands) and the whole frame interval (adds tessellation, GL
//! render and swap). eframe's `cpu_usage` of the previous frame is reported as well.
use eframe::egui::{self, Color32, FontId, TextFormat, text::LayoutJob};
use std::time::{Duration, Instant};
use termgrid::{FRAMES, Idle, ROWS, Stats, VtEngine, Workload, rgb, timed};

const LABEL: &str = "egui-grid";
const FG: [u8; 3] = [0xd5, 0xd7, 0xde];
const BG: [u8; 3] = [0x1b, 0x1d, 0x23];

fn c32(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

fn row_job(vt: &dyn VtEngine, row: u16) -> LayoutJob {
    let mut job = LayoutJob::default();
    let (mut text, mut cur): (String, Option<([u8; 3], [u8; 3], bool)>) = (String::new(), None);
    let flush = |job: &mut LayoutJob, text: &mut String, k: ([u8; 3], [u8; 3], bool)| {
        let family = if k.2 { egui::FontFamily::Name("bold".into()) } else { egui::FontFamily::Monospace };
        let fmt = TextFormat {
            font_id: FontId::new(14.0, family),
            line_height: Some(19.0),
            color: c32(k.0),
            background: if k.1 == BG { Color32::TRANSPARENT } else { c32(k.1) },
            ..Default::default()
        };
        job.append(text, 0.0, fmt);
        text.clear();
    };
    vt.for_row_cells(row, &mut |_, c| {
        let (mut fg, mut bg) = (rgb(c.fg).unwrap_or(FG), rgb(c.bg).unwrap_or(BG));
        if c.inverse {
            std::mem::swap(&mut fg, &mut bg);
        }
        let k = (fg, bg, c.bold);
        if cur.is_some_and(|p| p != k) {
            flush(&mut job, &mut text, cur.unwrap());
        }
        cur = Some(k);
        text.push_str(if c.ch.is_empty() { " " } else { c.ch });
    });
    if let Some(k) = cur {
        flush(&mut job, &mut text, k);
    }
    job
}

struct App {
    wl: Workload,
    stats: Stats,
    frame: usize,
    last: Option<Instant>,
    idle: Option<Idle>,
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if let Some(idle) = &self.idle {
            if Instant::now() >= idle.due() {
                idle.finish(LABEL);
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            } else {
                ctx.request_repaint_after(idle.due() - Instant::now());
            }
            return;
        }
        // A frame is start-to-start of `ui`, so it includes tessellation, GL render, swap.
        if self.last.is_some() {
            self.stats.end();
            if let Some(cpu) = frame.info().cpu_usage {
                self.stats.add_part("eframe_cpu_usage_prev(ui+tessellate+gl_calls)", Duration::from_secs_f32(cpu));
            }
        }
        self.last = Some(Instant::now());
        if self.frame == FRAMES {
            self.stats.report(LABEL);
            self.idle = Some(Idle::start());
            ctx.request_repaint_after(Duration::from_secs(termgrid::IDLE_SECS));
            return;
        }
        self.stats.begin();
        let t = Instant::now();
        let s = &mut self.stats;
        timed(s, "vt_feed", || self.wl.step());
        let jobs: Vec<LayoutJob> = timed(s, "grid_to_jobs", || (0..ROWS).map(|r| row_job(&self.wl.vt, r)).collect());
        timed(s, "galley_layout_paint", || {
            let painter = ui.painter();
            painter.rect_filled(ui.max_rect(), 0.0, c32(BG));
            for (r, job) in jobs.into_iter().enumerate() {
                let galley = ui.fonts_mut(|f| f.layout_job(job));
                painter.galley(egui::pos2(0.0, r as f32 * 19.0), galley, Color32::WHITE);
            }
        });
        s.add_part("ui_total", t.elapsed());
        termgrid::first_frame(LABEL);
        self.frame += 1;
        ctx.request_repaint();
    }
}

fn main() -> eframe::Result {
    let opts = eframe::NativeOptions {
        glow_options: eframe::egui_glow::GlowConfiguration { vsync: false, ..Default::default() },
        viewport: egui::ViewportBuilder::default().with_inner_size([2000.0, 940.0]).with_title(LABEL),
        ..Default::default()
    };
    eframe::run_native(
        LABEL,
        opts,
        Box::new(|cc| {
            let mut fonts = egui::FontDefinitions::default();
            for (name, file) in [("jbm", "Regular"), ("bold", "Bold")] {
                let path = format!("/usr/share/fonts/truetype/jetbrains-mono/JetBrainsMono-{file}.ttf");
                let data = egui::FontData::from_owned(std::fs::read(path).unwrap());
                fonts.font_data.insert(name.into(), data.into());
            }
            fonts.families.get_mut(&egui::FontFamily::Monospace).unwrap().insert(0, "jbm".into());
            fonts.families.insert(egui::FontFamily::Name("bold".into()), vec!["bold".into()]);
            cc.egui_ctx.set_fonts(fonts);
            cc.egui_ctx.set_pixels_per_point(1.0);
            Ok(Box::new(App { wl: Workload::new(), stats: Stats::default(), frame: 0, last: None, idle: None }))
        }),
    )
}
