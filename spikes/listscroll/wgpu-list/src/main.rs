//! HAND-ROLLED list spike: the wgpu-grid design extended from cells to free-positioned
//! quads. One instanced quad per rect or glyph (48 B: rect, atlas uv or "solid", colour,
//! corner radius, ring width; rounded rects/rings by SDF in the fragment shader), alpha
//! blended. Text is proportional (Inter 12/11 px, semibold for the selected title,
//! JetBrains Mono 11 px for branch/age) laid out by advance widths from fontdue, glyphs
//! rasterised lazily into an R8 shelf-packed atlas (whole atlas re-uploaded when it grew).
//! No shaping (no ligatures, no GPOS kerning, no fallback/bidi): enough for Latin UI rows,
//! not for arbitrary session titles. Windowing = `listdata::window`, cells placed with the
//! lens CSS widths. Present mode Immediate.
use bytemuck::{Pod, Zeroable};
use listdata::{FRAMES, H, HEAD_H, Mark, ROW_H, Session, Stats, W, cols, schedule, theme, timed, window};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowAttributes, WindowId};

const LABEL: &str = "wgpu-list";
const ATLAS: u32 = 1024;
const MAX_INST: usize = 16384;
const FONTS: [&str; 3] = [
    "/usr/share/fonts/opentype/inter/Inter-Regular.otf",
    "/usr/share/fonts/opentype/inter/Inter-SemiBold.otf",
    "/usr/share/fonts/truetype/jetbrains-mono/JetBrainsMono-Regular.ttf",
];
const SANS: u8 = 0;
const SEMI: u8 = 1;
const MONO: u8 = 2;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Inst {
    rect: [f32; 4], // x, y, w, h (px)
    uv: [f32; 4],   // atlas px rect; uv[0] < 0 = solid
    color: u32,     // rgba8
    radius: f32,
    ring: f32, // > 0: only a ring this wide
    _pad: u32,
}

const SHADER: &str = r#"
@group(0) @binding(0) var<uniform> screen: vec4<f32>;
@group(0) @binding(1) var atlas: texture_2d<f32>;
struct VOut { @builtin(position) pos: vec4<f32>, @location(0) local: vec2<f32>, @location(1) uv: vec2<f32>,
  @location(2) @interpolate(flat) color: vec4<f32>, @location(3) @interpolate(flat) size: vec2<f32>,
  @location(4) @interpolate(flat) rr: vec3<f32> };
@vertex fn vs(@builtin(vertex_index) vi: u32, @location(0) rect: vec4<f32>, @location(1) uv: vec4<f32>,
              @location(2) color: u32, @location(3) radius: f32, @location(4) ring: f32) -> VOut {
    let c = vec2<f32>(f32(vi & 1u), f32((vi >> 1u) & 1u));
    let px = rect.xy + c * rect.zw;
    var o: VOut;
    o.pos = vec4<f32>(px.x / screen.x * 2.0 - 1.0, 1.0 - px.y / screen.y * 2.0, 0.0, 1.0);
    o.local = c * rect.zw;
    o.uv = uv.xy + c * (uv.zw - uv.xy);
    o.color = unpack4x8unorm(color);
    o.size = rect.zw;
    o.rr = vec3<f32>(radius, ring, uv.x);
    return o;
}
fn sdf(p: vec2<f32>, half: vec2<f32>, r: f32) -> f32 {
    let q = abs(p) - half + vec2<f32>(r, r);
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - r;
}
@fragment fn fs(i: VOut) -> @location(0) vec4<f32> {
    var a: f32;
    if (i.rr.z < 0.0) {
        let d = sdf(i.local - i.size * 0.5, i.size * 0.5, i.rr.x);
        a = clamp(0.5 - d, 0.0, 1.0);
        if (i.rr.y > 0.0) { a = a * clamp(0.5 + d + i.rr.y, 0.0, 1.0); }
    } else {
        a = textureLoad(atlas, vec2<i32>(i.uv), 0).r;
    }
    return vec4<f32>(i.color.rgb, i.color.a * a);
}
"#;

fn pack(c: [u8; 3]) -> u32 {
    u32::from_le_bytes([c[0], c[1], c[2], 255])
}

#[derive(Clone, Copy)]
struct Glyph {
    uv: [f32; 4],
    x: f32,
    y: f32, // top of bitmap relative to baseline (negative = above)
    w: f32,
    h: f32,
    adv: f32,
}

/// Lazily filled glyph atlas: (font, px, char) -> slot. Shelf packing, never evicts.
struct Text {
    fonts: Vec<fontdue::Font>,
    map: HashMap<(u8, u8, char), Glyph>,
    pixels: Vec<u8>,
    shelf: (u32, u32, u32), // x, y, height of the current shelf
    dirty: bool,
    rasterised: usize,
}

impl Text {
    fn new() -> Self {
        let fonts = FONTS
            .iter()
            .map(|p| fontdue::Font::from_bytes(std::fs::read(p).unwrap(), Default::default()).unwrap())
            .collect();
        Text { fonts, map: HashMap::new(), pixels: vec![0; (ATLAS * ATLAS) as usize], shelf: (0, 0, 0), dirty: true, rasterised: 0 }
    }

    fn glyph(&mut self, f: u8, px: u8, ch: char) -> Glyph {
        if let Some(g) = self.map.get(&(f, px, ch)) {
            return *g;
        }
        let (m, bmp) = self.fonts[f as usize].rasterize(ch, px as f32);
        let (w, h) = (m.width as u32, m.height as u32);
        let (mut x, mut y, mut sh) = self.shelf;
        if x + w + 1 > ATLAS {
            (x, y, sh) = (0, y + sh + 1, 0);
        }
        assert!(y + h < ATLAS, "atlas full");
        for r in 0..h {
            let o = ((y + r) * ATLAS + x) as usize;
            self.pixels[o..o + w as usize].copy_from_slice(&bmp[(r * w) as usize..((r + 1) * w) as usize]);
        }
        self.shelf = (x + w + 1, y, sh.max(h));
        self.dirty = true;
        self.rasterised += 1;
        let g = Glyph {
            uv: [x as f32, y as f32, (x + w) as f32, (y + h) as f32],
            x: m.xmin as f32,
            y: -(m.height as f32) - m.ymin as f32,
            w: w as f32,
            h: h as f32,
            adv: m.advance_width,
        };
        self.map.insert((f, px, ch), g);
        g
    }

    fn width(&mut self, f: u8, px: u8, s: &str) -> f32 {
        s.chars().map(|c| self.glyph(f, px, c).adv).sum()
    }

    /// Draw `s` left-aligned at `x`, vertically centred on `cy`, clipped at `x + max_w`
    /// (glyphs past the edge are dropped). Returns the advance used.
    #[allow(clippy::too_many_arguments)]
    fn draw(&mut self, out: &mut Vec<Inst>, f: u8, px: u8, x: f32, cy: f32, max_w: f32, s: &str, color: u32, clip_top: f32) -> f32 {
        let lm = self.fonts[f as usize].horizontal_line_metrics(px as f32).unwrap();
        let base = (cy + (lm.ascent + lm.descent) / 2.0).round();
        let mut pen = x;
        for ch in s.chars() {
            let g = self.glyph(f, px, ch);
            if pen + g.adv > x + max_w {
                break;
            }
            if g.w > 0.0 {
                let gx = (pen + g.x).round();
                let gy = base + g.y;
                if gy + g.h > clip_top {
                    // Clip to the list's top edge (rows scrolled under the head).
                    let cut = (clip_top - gy).max(0.0);
                    out.push(Inst {
                        rect: [gx, gy + cut, g.w, g.h - cut],
                        uv: [g.uv[0], g.uv[1] + cut, g.uv[2], g.uv[3]],
                        color,
                        radius: 0.0,
                        ring: 0.0,
                        _pad: 0,
                    });
                }
            }
            pen += g.adv;
        }
        pen - x
    }
}

fn solid(out: &mut Vec<Inst>, r: [f32; 4], color: [u8; 3], radius: f32, ring: f32) {
    out.push(Inst { rect: r, uv: [-1.0; 4], color: pack(color), radius, ring, _pad: 0 });
}

fn mark(out: &mut Vec<Inst>, x: f32, cy: f32, m: Mark) {
    let c = listdata::mark_rgb(m);
    let r = [x, cy - 5.0, 10.0, 10.0];
    match m {
        Mark::Blocked => solid(out, r, c, 1.0, 0.0),
        Mark::Stuck => solid(out, r, c, 1.0, 2.0),
        Mark::Flowing => solid(out, r, c, 5.0, 0.0),
        Mark::Ready => {
            solid(out, [x, cy - 5.0, 10.0, 3.0], c, 0.0, 0.0);
            solid(out, [x, cy + 2.0, 10.0, 3.0], c, 0.0, 0.0);
        }
        Mark::Rest => solid(out, r, c, 5.0, 2.0),
    }
}

/// Rows -> instances: the whole CPU side of a frame (windowing, text layout, quads).
fn build(t: &mut Text, fleet: &[Session], frame: usize, out: &mut Vec<Inst>) {
    out.clear();
    let (scroll, sel) = schedule(frame);
    let w = window(scroll);
    let top = HEAD_H as f32;
    solid(out, [0.0, 0.0, W as f32, H as f32], theme::PANEL, 0.0, 0.0);
    for i in 0..w.count {
        let s = &fleet[w.first + i];
        let y = top + (i as f32) * ROW_H as f32 - w.y_off as f32;
        let (y0, h) = (y.max(top), (y + ROW_H as f32 - y.max(top)));
        let cy = y + ROW_H as f32 / 2.0;
        let selected = s.id as usize == sel;
        if selected {
            solid(out, [0.0, y0, W as f32, h], theme::SEL, 0.0, 0.0);
            solid(out, [0.0, y0, 3.0, h], theme::ACC, 0.0, 0.0);
        }
        let mut x = W as f32 - cols::PAD_R - cols::AGE_W;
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
        let mark_x = 3.0 + cols::PAD_L;
        if cy - 5.0 >= top {
            mark(out, mark_x, cy, s.mark);
        }
        let title_x = mark_x + cols::MARK + cols::GAP;
        let tf = if selected { SEMI } else { SANS };
        t.draw(out, tf, 12, title_x, cy, repo_x - cols::GAP - title_x, &s.title, pack(theme::FG), top);
        t.draw(out, SANS, 11, repo_x, cy, cols::REPO_W, s.repo, pack(theme::DIM), top);
        t.draw(out, MONO, 11, branch_x, cy, cols::BRANCH_W, &s.branch, pack(theme::FAINT), top);
        if !s.pr.is_empty() {
            let bw = t.width(SANS, 11, &s.pr) + 12.0;
            if cy - 8.0 >= top {
                solid(out, [pr_x, cy - 8.0, bw.min(cols::PR_W), 16.0], theme::BADGE, 8.0, 0.0);
            }
            t.draw(out, SANS, 11, pr_x + 6.0, cy, cols::PR_W - 6.0, &s.pr, pack(theme::ACC), top);
        }
        t.draw(out, SANS, 11, reason_x, cy, cols::REASON_W, s.reason, pack(theme::DIM), top);
        if s.unread && cy - 3.0 >= top {
            solid(out, [unread_x, cy - 3.0, 6.0, 6.0], theme::ACC, 3.0, 0.0);
        }
        let aw = t.width(MONO, 11, &s.age);
        t.draw(out, MONO, 11, age_x + cols::AGE_W - aw, cy, aw + 1.0, &s.age, pack(theme::DIM), top);
    }
    // Head bar over the list.
    solid(out, [0.0, 0.0, W as f32, top - 1.0], theme::PANEL, 0.0, 0.0);
    solid(out, [0.0, top - 1.0, W as f32, 1.0], theme::BD, 0.0, 0.0);
    t.draw(out, SEMI, 13, 14.0, top / 2.0, 200.0, "Sessions", pack(theme::FG), 0.0);
    let count = format!("{} · row {}", listdata::N, sel + 1);
    t.draw(out, SANS, 12, 90.0, top / 2.0, 300.0, &count, pack(theme::DIM), 0.0);
}

struct Gpu {
    window: Arc<dyn Window>,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::RenderPipeline,
    bind: wgpu::BindGroup,
    tex: wgpu::Texture,
    insts: wgpu::Buffer,
}

fn init(window: Arc<dyn Window>, w: u32, h: u32) -> Gpu {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let surface = instance.create_surface(window.clone()).unwrap();
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        compatible_surface: Some(&surface),
        ..Default::default()
    }))
    .unwrap();
    println!("[{LABEL}] adapter={} backend={:?}", adapter.get_info().name, adapter.get_info().backend);
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).unwrap();
    let mut cfg = surface.get_default_config(&adapter, w, h).unwrap();
    let caps = surface.get_capabilities(&adapter);
    cfg.present_mode = [wgpu::PresentMode::Immediate, wgpu::PresentMode::Mailbox]
        .into_iter()
        .find(|m| caps.present_modes.contains(m))
        .unwrap_or(cfg.present_mode);
    cfg.desired_maximum_frame_latency = 1;
    if caps.formats.contains(&cfg.format.remove_srgb_suffix()) {
        cfg.format = cfg.format.remove_srgb_suffix();
    }
    println!("[{LABEL}] present_mode={:?} format={:?}", cfg.present_mode, cfg.format);
    surface.configure(&device, &cfg);
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width: ATLAS, height: ATLAS, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::R8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let ubuf = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 16,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    queue.write_buffer(&ubuf, 0, bytemuck::cast_slice(&[w as f32, h as f32, 0.0, 0.0]));
    let insts = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: (MAX_INST * std::mem::size_of::<Inst>()) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(SHADER.into()),
    });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: None,
        layout: None,
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs"),
            compilation_options: Default::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<Inst>() as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Uint32, 3 => Float32, 4 => Float32],
            })],
        },
        primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleStrip, ..Default::default() },
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: cfg.format,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    });
    let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: ubuf.as_entire_binding() },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(&tex.create_view(&Default::default())),
            },
        ],
    });
    Gpu { window, surface, device, queue, pipeline, bind, tex, insts }
}

struct App {
    gpu: Option<Gpu>,
    text: Option<Text>,
    fleet: Vec<Session>,
    insts: Vec<Inst>,
    stats: Stats,
    frame: usize,
    max_insts: usize,
    hold: Option<Instant>,
}

impl App {
    fn frame(&mut self) {
        self.stats.begin();
        let g = self.gpu.as_ref().unwrap();
        let t = self.text.as_mut().unwrap();
        let s = &mut self.stats;
        timed(s, "rows_layout_to_quads", || build(t, &self.fleet, self.frame, &mut self.insts));
        self.max_insts = self.max_insts.max(self.insts.len());
        timed(s, "atlas_upload", || {
            if t.dirty {
                g.queue.write_texture(
                    g.tex.as_image_copy(),
                    &t.pixels,
                    wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(ATLAS), rows_per_image: None },
                    g.tex.size(),
                );
                t.dirty = false;
            }
        });
        let frame = timed(s, "acquire", || match g.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f) | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            other => panic!("surface: {other:?}"),
        });
        timed(s, "upload_encode_submit", || {
            g.queue.write_buffer(&g.insts, 0, bytemuck::cast_slice(&self.insts));
            let view = frame.texture.create_view(&Default::default());
            let mut enc = g.device.create_command_encoder(&Default::default());
            {
                let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: None,
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                    })],
                    ..Default::default()
                });
                pass.set_pipeline(&g.pipeline);
                pass.set_bind_group(0, &g.bind, &[]);
                pass.set_vertex_buffer(0, g.insts.slice(..));
                pass.draw(0..4, 0..self.insts.len() as u32);
            }
            g.queue.submit([enc.finish()]);
        });
        let rc = listdata::thread_cpu();
        timed(s, "gpu_wait", || g.device.poll(wgpu::PollType::wait_indefinitely()).unwrap());
        timed(s, "present", || g.queue.present(frame));
        s.add_part("gpu_wait_present_main_thread_cpu", listdata::thread_cpu() - rc);
        s.end();
        listdata::first_frame(LABEL);
        self.frame += 1;
        if self.frame == FRAMES {
            self.stats.report(LABEL);
            println!("[{LABEL}] max_instances={} glyphs_rasterised={}", self.max_insts, t.rasterised);
            let hold = std::env::var("HOLD_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
            self.hold = Some(Instant::now() + std::time::Duration::from_millis(hold));
        } else {
            g.window.request_redraw();
        }
    }
}

impl ApplicationHandler for App {
    fn can_create_surfaces(&mut self, el: &dyn ActiveEventLoop) {
        let attrs = WindowAttributes::default()
            .with_title(LABEL)
            .with_surface_size(winit::dpi::PhysicalSize::new(W, H));
        let window: Arc<dyn Window> = Arc::from(el.create_window(attrs).unwrap());
        window.request_redraw();
        self.gpu = Some(init(window, W, H));
        self.text = Some(Text::new());
    }

    fn window_event(&mut self, el: &dyn ActiveEventLoop, _: WindowId, ev: WindowEvent) {
        match ev {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::RedrawRequested if self.frame < FRAMES => self.frame(),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, el: &dyn ActiveEventLoop) {
        if let Some(t) = self.hold {
            if Instant::now() >= t {
                el.exit();
            } else {
                el.set_control_flow(ControlFlow::WaitUntil(t));
            }
        }
    }
}

fn main() {
    let el = EventLoop::new().unwrap();
    el.set_control_flow(ControlFlow::Wait);
    el.run_app(App {
        gpu: None,
        text: None,
        fleet: listdata::fleet(),
        insts: Vec::new(),
        stats: Stats::default(),
        frame: 0,
        max_insts: 0,
        hold: None,
    })
    .unwrap();
}
