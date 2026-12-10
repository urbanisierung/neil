//! wgpu-grid's renderer (copied from ../wgpu-grid/src/main.rs: same 16 B instance, shader,
//! fontdue R8 atlas, `build_instances`), retargeted from the swapchain to an `Rgba8Unorm`
//! texture that the vello renderer samples as a registered resource. Device and queue are
//! the vello renderer's own (`renderer_specific_context()` -> `wgpu_context::DeviceHandle`).
use bytemuck::{Pod, Zeroable};
use termgrid::{COLS, ROWS, VtEngine, rgb};

const PX: f32 = 14.0;
const SLOTS: u32 = 96;
const REGULAR: &str = "/usr/share/fonts/truetype/jetbrains-mono/JetBrainsMono-Regular.ttf";
const BOLD: &str = "/usr/share/fonts/truetype/jetbrains-mono/JetBrainsMono-Bold.ttf";
pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, PartialEq)]
pub struct Inst {
    col_row: u32,
    glyph: u32,
    fg: u32,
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

pub fn build_instances(vt: &dyn VtEngine, out: &mut Vec<Inst>) {
    const FG: [u8; 3] = [0xd5, 0xd7, 0xde];
    const BG: [u8; 3] = [0x1b, 0x1d, 0x23];
    out.clear();
    for row in 0..ROWS {
        let base = out.len();
        out.extend((0..COLS).map(|c| Inst { col_row: c as u32 | (row as u32) << 16, glyph: 0, fg: pack(FG), bg: pack(BG) }));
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

pub struct Grid {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::RenderPipeline,
    pipeline_win: wgpu::RenderPipeline,
    bind_win: wgpu::BindGroup,
    bind: wgpu::BindGroup,
    cells: wgpu::Buffer,
    pub tex: wgpu::Texture,
    view: wgpu::TextureView,
    pub size: (u32, u32),
    insts: Vec<Inst>,
    prev: Vec<Inst>,
    pub dirty_rows: usize,
}

impl Grid {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let atlas = build_atlas();
        let size = (atlas.cell.0 * COLS as u32, atlas.cell.1 * ROWS as u32);
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("term-grid"),
            size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let atex = device.create_texture(&wgpu::TextureDescriptor {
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
            atex.as_image_copy(),
            &atlas.pixels,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(atlas.size.0), rows_per_image: None },
            atex.size(),
        );
        let uni = Uniforms {
            cell: [atlas.cell.0 as f32, atlas.cell.1 as f32],
            screen: [size.0 as f32, size.1 as f32],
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
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: None, source: wgpu::ShaderSource::Wgsl(SHADER.into()) });
        let mk = |format: wgpu::TextureFormat| device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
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
                targets: &[Some(format.into())],
            }),
            multiview_mask: None,
            cache: None,
        });
        let pipeline = mk(FORMAT);
        // RETAINED path: draw straight into the window's retained frame (Bgra8Unorm).
        let pipeline_win = mk(wgpu::TextureFormat::Bgra8Unorm);
        let mkb = |p: &wgpu::RenderPipeline| device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &p.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: ubuf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&atex.create_view(&Default::default())) },
            ],
        });
        let (bind, bind_win) = (mkb(&pipeline), mkb(&pipeline_win));
        let view = tex.create_view(&Default::default());
        Grid {
            device: device.clone(),
            queue: queue.clone(),
            pipeline,
            pipeline_win,
            bind_win,
            bind,
            cells,
            tex,
            view,
            size,
            insts: Vec::new(),
            prev: Vec::new(),
            dirty_rows: 0,
        }
    }

    pub fn build(&mut self, vt: &dyn VtEngine) {
        build_instances(vt, &mut self.insts);
    }

    /// Upload + draw into the texture. `damage`: upload and redraw only rows that changed
    /// (the texture keeps its content between frames, unlike a swapchain image).
    pub fn upload_draw(&mut self, damage: bool) {
        self.upload_draw_to(damage, None);
    }

    /// `target`: draw into that view (the window's retained frame) at `origin` instead of the
    /// grid texture; always LoadOp::Load (the frame keeps the rest of the window).
    pub fn upload_draw_to(&mut self, damage: bool, target: Option<(&wgpu::TextureView, (f32, f32))>) {
        let row = COLS as usize;
        let mut runs: Vec<(usize, usize)> = Vec::new();
        let full = !damage || self.prev.len() != self.insts.len();
        if full {
            runs.push((0, ROWS as usize));
        } else {
            let mut r = 0;
            while r < ROWS as usize {
                let same = |r: usize| self.insts[r * row..(r + 1) * row] == self.prev[r * row..(r + 1) * row];
                if same(r) {
                    r += 1;
                    continue;
                }
                let s = r;
                while r < ROWS as usize && !same(r) {
                    r += 1;
                }
                runs.push((s, r));
            }
        }
        for &(s, e) in &runs {
            self.dirty_rows += e - s;
            let off = (s * row * std::mem::size_of::<Inst>()) as u64;
            self.queue.write_buffer(&self.cells, off, bytemuck::cast_slice(&self.insts[s * row..e * row]));
        }
        if damage {
            self.prev.clone_from(&self.insts);
        }
        if runs.is_empty() {
            return;
        }
        let mut enc = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target.map_or(&self.view, |t| t.0),
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: if full && target.is_none() { wgpu::LoadOp::Clear(wgpu::Color::BLACK) } else { wgpu::LoadOp::Load },
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            if let Some((_, (x, y))) = target {
                pass.set_pipeline(&self.pipeline_win);
                pass.set_bind_group(0, &self.bind_win, &[]);
                pass.set_viewport(x, y, self.size.0 as f32, self.size.1 as f32, 0.0, 1.0);
            } else {
                pass.set_pipeline(&self.pipeline);
                pass.set_bind_group(0, &self.bind, &[]);
            }
            pass.set_vertex_buffer(0, self.cells.slice(..));
            for &(s, e) in &runs {
                pass.draw(0..4, (s * row) as u32..(e * row) as u32);
            }
        }
        // Submitted before the vello renderer's own submit (same queue): sampled up to date.
        self.queue.submit([enc.finish()]);
    }
}
