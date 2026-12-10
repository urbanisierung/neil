//! HAND-ROLLED spike: the alacritty/ghostty design. One instanced quad per cell
//! (bg colour + one glyph from an R8 atlas), the whole 235x49 cell buffer uploaded each
//! frame, no layout engine and no shaping: a terminal cell holds one glyph, so a monospace
//! grid needs only "char -> atlas slot". fontdue rasterises the atlas once at start-up
//! (printable ASCII, regular + bold JetBrains Mono); other chars draw as '?'.
use bytemuck::{Pod, Zeroable};
use std::sync::Arc;
use std::time::Instant;
use termgrid::{COLS, FRAMES, Idle, ROWS, Stats, VtEngine, Workload, rgb, timed};
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowAttributes, WindowId};

const LABEL: &str = "wgpu-grid";
const PX: f32 = 14.0;
const SLOTS: u32 = 96; // printable ASCII 32..=127
const REGULAR: &str = "/usr/share/fonts/truetype/jetbrains-mono/JetBrainsMono-Regular.ttf";
const BOLD: &str = "/usr/share/fonts/truetype/jetbrains-mono/JetBrainsMono-Bold.ttf";

/// One cell on the GPU: 16 bytes.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Inst {
    col_row: u32, // col | row << 16
    glyph: u32,   // atlas slot (0 = blank)
    fg: u32,      // rgba8
    bg: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Uniforms {
    cell: [f32; 2],
    screen: [f32; 2],
    atlas_cols: u32,
    _pad: [u32; 3],
}

const SHADER: &str = r#"
struct U { cell: vec2<f32>, screen: vec2<f32>, atlas_cols: u32 };
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var atlas: texture_2d<f32>;
struct VOut { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32>,
              @location(1) @interpolate(flat) fg: vec4<f32>, @location(2) @interpolate(flat) bg: vec4<f32> };
@vertex fn vs(@builtin(vertex_index) vi: u32, @location(0) cr: u32, @location(1) glyph: u32,
              @location(2) fg: u32, @location(3) bg: u32) -> VOut {
    let corner = vec2<f32>(f32(vi & 1u), f32((vi >> 1u) & 1u));
    let cell = vec2<f32>(f32(cr & 0xffffu), f32(cr >> 16u));
    let px = (cell + corner) * u.cell;
    var o: VOut;
    o.pos = vec4<f32>(px.x / u.screen.x * 2.0 - 1.0, 1.0 - px.y / u.screen.y * 2.0, 0.0, 1.0);
    let slot = vec2<f32>(f32(glyph % u.atlas_cols), f32(glyph / u.atlas_cols));
    o.uv = (slot + corner) * u.cell;
    o.fg = unpack4x8unorm(fg);
    o.bg = unpack4x8unorm(bg);
    return o;
}
@fragment fn fs(i: VOut) -> @location(0) vec4<f32> {
    let a = textureLoad(atlas, vec2<i32>(i.uv), 0).r;
    return vec4<f32>(mix(i.bg.rgb, i.fg.rgb, a), 1.0);
}
"#;

struct Atlas {
    cell: (u32, u32),
    cols: u32,
    size: (u32, u32),
    pixels: Vec<u8>,
}

/// Slot = (bold ? SLOTS : 0) + (ch - 32). Rasterised once.
fn build_atlas() -> Atlas {
    let fonts: Vec<fontdue::Font> = [REGULAR, BOLD]
        .iter()
        .map(|p| fontdue::Font::from_bytes(std::fs::read(p).unwrap(), Default::default()).unwrap())
        .collect();
    let m = fonts[0].metrics('M', PX);
    let lm = fonts[0].horizontal_line_metrics(PX).unwrap();
    let (cw, ch) = (m.advance_width.ceil() as u32, (PX * 1.35).ceil() as u32);
    let baseline = ((ch as f32 - (lm.ascent - lm.descent)) / 2.0 + lm.ascent).round() as i32;
    let cols = 32;
    let rows = (2 * SLOTS).div_ceil(cols);
    let size = (cols * cw, rows * ch);
    let mut pixels = vec![0u8; (size.0 * size.1) as usize];
    for (fi, font) in fonts.iter().enumerate() {
        for c in 33u8..127 {
            let slot = fi as u32 * SLOTS + (c - 32) as u32;
            let (gm, bmp) = font.rasterize(c as char, PX);
            let (ox, oy) = ((slot % cols) * cw, (slot / cols) * ch);
            for y in 0..gm.height {
                for x in 0..gm.width {
                    let px = gm.xmin + x as i32;
                    let py = baseline - gm.height as i32 - gm.ymin + y as i32;
                    if px >= 0 && py >= 0 && (px as u32) < cw && (py as u32) < ch {
                        let i = (oy + py as u32) * size.0 + ox + px as u32;
                        pixels[i as usize] = bmp[y * gm.width + x];
                    }
                }
            }
        }
    }
    Atlas { cell: (cw, ch), cols, size, pixels }
}

fn pack(c: [u8; 3]) -> u32 {
    u32::from_le_bytes([c[0], c[1], c[2], 255])
}

/// grid -> instances (the CPU side of a frame, besides the vt itself).
fn build_instances(vt: &dyn VtEngine, out: &mut Vec<Inst>) {
    const FG: [u8; 3] = [0xd5, 0xd7, 0xde];
    const BG: [u8; 3] = [0x1b, 0x1d, 0x23];
    out.clear();
    for row in 0..ROWS {
        let base = out.len();
        out.extend((0..COLS).map(|c| Inst {
            col_row: c as u32 | (row as u32) << 16,
            glyph: 0,
            fg: pack(FG),
            bg: pack(BG),
        }));
        vt.for_row_cells(row, &mut |col, cell| {
            let (mut fg, mut bg) = (rgb(cell.fg).unwrap_or(FG), rgb(cell.bg).unwrap_or(BG));
            if cell.inverse {
                std::mem::swap(&mut fg, &mut bg);
            }
            let b = cell.ch.as_bytes();
            let g = match b {
                [c @ 33..=126] => (*c - 32) as u32 + if cell.bold { SLOTS } else { 0 },
                [] | [b' '] => 0,
                _ => (b'?' - 32) as u32,
            };
            if let Some(i) = out.get_mut(base + col as usize) {
                *i = Inst { col_row: i.col_row, glyph: g, fg: pack(fg), bg: pack(bg) };
            }
        });
    }
}

struct Gpu {
    window: Arc<dyn Window>,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::RenderPipeline,
    bind: wgpu::BindGroup,
    cells: wgpu::Buffer,
}

fn init(window: Arc<dyn Window>, w: u32, h: u32) -> Gpu {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let surface = instance.create_surface(window.clone()).unwrap();
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        compatible_surface: Some(&surface),
        ..Default::default()
    }))
    .unwrap();
    println!("[{LABEL}] adapter={:?}", adapter.get_info());
    let (device, queue) =
        pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).unwrap();
    let mut cfg = surface.get_default_config(&adapter, w, h).unwrap();
    let caps = surface.get_capabilities(&adapter);
    // Uncapped: Immediate, else Mailbox, else whatever the surface has (reported).
    cfg.present_mode = [wgpu::PresentMode::Immediate, wgpu::PresentMode::Mailbox]
        .into_iter()
        .find(|m| caps.present_modes.contains(m))
        .unwrap_or(cfg.present_mode);
    cfg.desired_maximum_frame_latency = 1;
    // Colours are plain sRGB bytes blended as-is (like a terminal): use a non-sRGB view.
    if caps.formats.contains(&cfg.format.remove_srgb_suffix()) {
        cfg.format = cfg.format.remove_srgb_suffix();
    }
    println!("[{LABEL}] present_mode={:?} format={:?}", cfg.present_mode, cfg.format);
    surface.configure(&device, &cfg);

    let atlas = build_atlas();
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width: atlas.size.0, height: atlas.size.1, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::R8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        tex.as_image_copy(),
        &atlas.pixels,
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(atlas.size.0), rows_per_image: None },
        tex.size(),
    );
    let uni = Uniforms {
        cell: [atlas.cell.0 as f32, atlas.cell.1 as f32],
        screen: [w as f32, h as f32],
        atlas_cols: atlas.cols,
        _pad: [0; 3],
    };
    let ubuf = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: std::mem::size_of::<Uniforms>() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    queue.write_buffer(&ubuf, 0, bytemuck::bytes_of(&uni));
    let cells = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: (COLS as usize * ROWS as usize * std::mem::size_of::<Inst>()) as u64,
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
                attributes: &wgpu::vertex_attr_array![0 => Uint32, 1 => Uint32, 2 => Uint32, 3 => Uint32],
            })],
        },
        primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleStrip, ..Default::default() },
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs"),
            compilation_options: Default::default(),
            targets: &[Some(cfg.format.into())],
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
    Gpu { window, surface, device, queue, pipeline, bind, cells }
}

fn damage() -> bool {
    std::env::var("DAMAGE").is_ok_and(|v| v == "1")
}

struct App {
    gpu: Option<Gpu>,
    wl: Workload,
    insts: Vec<Inst>,
    /// DAMAGE=1 (round 2): last uploaded cells; only rows that differ are uploaded.
    prev: Vec<Inst>,
    dirty_rows: usize,
    stats: Stats,
    frame: usize,
    idle: Option<Idle>,
}

impl App {
    fn frame(&mut self) {
        self.stats.begin();
        let g = self.gpu.as_ref().unwrap();
        let s = &mut self.stats;
        timed(s, "vt_feed", || self.wl.step_env());
        timed(s, "grid_to_instances", || build_instances(&self.wl.vt, &mut self.insts));
        let frame = timed(s, "acquire", || match g.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f) | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            other => panic!("surface: {other:?}"),
        });
        timed(s, "upload_encode_submit", || {
            if damage() && self.prev.len() == self.insts.len() {
                // Upload only changed rows (merged into contiguous runs). The swapchain image is
                // not preserved between frames, so the draw stays full-screen.
                let row = COLS as usize;
                let mut r = 0;
                while r < ROWS as usize {
                    let same = |r: usize| bytemuck::cast_slice::<Inst, u8>(&self.insts[r * row..(r + 1) * row])
                        == bytemuck::cast_slice::<Inst, u8>(&self.prev[r * row..(r + 1) * row]);
                    if same(r) { r += 1; continue; }
                    let start = r;
                    while r < ROWS as usize && !same(r) { r += 1; }
                    self.dirty_rows += r - start;
                    let off = (start * row * std::mem::size_of::<Inst>()) as u64;
                    g.queue.write_buffer(&g.cells, off, bytemuck::cast_slice(&self.insts[start * row..r * row]));
                }
            } else {
                self.dirty_rows += ROWS as usize;
                g.queue.write_buffer(&g.cells, 0, bytemuck::cast_slice(&self.insts));
            }
            if damage() {
                self.prev.clone_from(&self.insts);
            }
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
                pass.set_vertex_buffer(0, g.cells.slice(..));
                pass.draw(0..4, 0..self.insts.len() as u32);
            }
            g.queue.submit([enc.finish()]);
        });
        // GPU (llvmpipe/lavapipe raster) finishing the submitted work, then present.
        let rc = termgrid::thread_cpu();
        timed(s, "gpu_wait", || g.device.poll(wgpu::PollType::wait_indefinitely()).unwrap());
        timed(s, "present", || g.queue.present(frame));
        s.add_part("gpu_wait_present_main_thread_cpu", termgrid::thread_cpu() - rc);
        s.end();
        termgrid::first_frame(LABEL);
        self.frame += 1;
        if self.frame == FRAMES {
            self.stats.report(LABEL);
            println!("[{LABEL}] damage={} workload={} dirty_rows_per_frame={:.2}", damage(), if termgrid::typing() { "typing" } else { "flood" }, self.dirty_rows as f64 / FRAMES as f64);
            self.idle = Some(Idle::start());
        } else {
            g.window.request_redraw();
        }
    }
}

impl ApplicationHandler for App {
    fn can_create_surfaces(&mut self, el: &dyn ActiveEventLoop) {
        let (w, h) = (2000, 940);
        let attrs = WindowAttributes::default()
            .with_title(LABEL)
            .with_surface_size(winit::dpi::PhysicalSize::new(w, h));
        let window: Arc<dyn Window> = Arc::from(el.create_window(attrs).unwrap());
        window.request_redraw();
        self.gpu = Some(init(window, w, h));
    }

    fn window_event(&mut self, el: &dyn ActiveEventLoop, _: WindowId, ev: WindowEvent) {
        match ev {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::RedrawRequested if self.frame < FRAMES => self.frame(),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, el: &dyn ActiveEventLoop) {
        if let Some(idle) = &self.idle {
            if Instant::now() >= idle.due() {
                idle.finish(LABEL);
                el.exit();
            } else {
                el.set_control_flow(ControlFlow::WaitUntil(idle.due()));
            }
        }
    }
}

fn main() {
    let el = EventLoop::new().unwrap();
    el.set_control_flow(ControlFlow::Wait);
    el.run_app(App { gpu: None, wl: Workload::new(), insts: Vec::new(), prev: Vec::new(), dirty_rows: 0, stats: Stats::default(), frame: 0, idle: None })
        .unwrap();
}
