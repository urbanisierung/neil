//! Dev-only: render an HTML file through Blitz (the renderer behind dioxus-native)
//! headlessly to a PNG. See README.md.

use std::path::{Path, PathBuf};
use std::time::Instant;

use anyrender::ImageRenderer;
use anyrender_vello_cpu::VelloCpuImageRenderer;
use blitz_dom::DocumentConfig;
use blitz_html::HtmlDocument;
use blitz_traits::shell::{ColorScheme, Viewport};

struct Args {
    input: PathBuf,
    output: PathBuf,
    width: u32,
    height: u32,
    scale: f32,
    scheme: ColorScheme,
}

fn parse_args() -> Result<Args, String> {
    let mut pos = Vec::new();
    let (mut width, mut height, mut scale) = (1440u32, 900u32, 1.0f32);
    let mut scheme = ColorScheme::Light;
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        let mut val = |name: &str| it.next().ok_or(format!("{name} needs a value"));
        match a.as_str() {
            "--width" => {
                width = val("--width")?
                    .parse()
                    .map_err(|e| format!("--width: {e}"))?
            }
            "--height" => {
                height = val("--height")?
                    .parse()
                    .map_err(|e| format!("--height: {e}"))?
            }
            "--scale" => {
                scale = val("--scale")?
                    .parse()
                    .map_err(|e| format!("--scale: {e}"))?
            }
            "--dark" => scheme = ColorScheme::Dark,
            "--light" => scheme = ColorScheme::Light,
            s if s.starts_with("--") => return Err(format!("unknown flag {s}")),
            _ => pos.push(PathBuf::from(a)),
        }
    }
    let [input, output] = <[PathBuf; 2]>::try_from(pos).map_err(|_| {
        "usage: blitz-shot <in.html> <out.png> [--width N --height N --scale F --dark|--light]"
            .to_string()
    })?;
    Ok(Args {
        input,
        output,
        width,
        height,
        scale,
        scheme,
    })
}

/// Replace each `<link ... rel="stylesheet" ... href="x">` with `<style>` holding the file
/// next to the HTML. Remote or unreadable hrefs are left alone.
fn inline_stylesheets(html: &str, dir: &Path) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(start) = rest.find("<link") {
        out.push_str(&rest[..start]);
        let tail = &rest[start..];
        let Some(end) = tail.find('>') else { break };
        let tag = &tail[..=end];
        let css = attr(tag, "href")
            .filter(|_| tag.contains("stylesheet") && !tag.contains("://"))
            .and_then(|h| std::fs::read_to_string(dir.join(h)).ok());
        match css {
            Some(css) => out.push_str(&format!("<style>{css}</style>")),
            None => out.push_str(tag),
        }
        rest = &tail[end + 1..];
    }
    out.push_str(rest);
    out
}

fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let i = tag.find(&format!("{name}="))? + name.len() + 1;
    let q = tag[i..].chars().next()?;
    let body = &tag[i + 1..];
    if q == '"' || q == '\'' {
        body.split(q).next()
    } else {
        tag[i..].split([' ', '>']).next()
    }
}

fn run() -> Result<(), String> {
    let a = parse_args()?;
    let raw =
        std::fs::read_to_string(&a.input).map_err(|e| format!("{}: {e}", a.input.display()))?;
    let dir = a.input.parent().unwrap_or(Path::new("."));
    let html = inline_stylesheets(&raw, dir);

    let (pw, ph) = (
        (a.width as f32 * a.scale) as u32,
        (a.height as f32 * a.scale) as u32,
    );
    let config = DocumentConfig {
        viewport: Some(Viewport {
            color_scheme: a.scheme,
            window_size: (pw, ph),
            hidpi_scale: a.scale,
            zoom: 1.0,
        }),
        ..Default::default()
    };
    let mut doc = HtmlDocument::from_html(&html, config);

    let t = Instant::now();
    doc.resolve(0.0);
    let layout_ms = t.elapsed().as_secs_f64() * 1000.0;
    let nodes = doc.tree().len();

    let t = Instant::now();
    let mut renderer = VelloCpuImageRenderer::new(pw, ph);
    let mut buf = Vec::new();
    renderer.render_to_vec(
        |scene| blitz_paint::paint_scene(scene, &mut doc, a.scale as f64, pw, ph, 0, 0),
        &mut buf,
    );
    let paint_ms = t.elapsed().as_secs_f64() * 1000.0;

    let file =
        std::fs::File::create(&a.output).map_err(|e| format!("{}: {e}", a.output.display()))?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), pw, ph);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()
        .and_then(|mut w| w.write_image_data(&buf))
        .map_err(|e| format!("png: {e}"))?;

    println!("nodes={nodes} layout_ms={layout_ms:.1} paint_ms={paint_ms:.1}");
    Ok(())
}

fn main() {
    if let Err(e) = run() {
        eprintln!("blitz-shot: {e}");
        std::process::exit(1);
    }
}
