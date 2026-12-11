//! Pure chart layout: path strings + pixel label positions; the GUI draws them as inline SVG paths.
use std::cell::RefCell;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Kind {
    #[default]
    Line,
    Bar,
    Area,
    Spark,
}
/// Time: x = unix seconds. Category: x = index into `Chart::categories`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Axis {
    #[default]
    Time,
    Category,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Theme {
    #[default]
    Dark,
    Light,
}
/// Points sorted by x.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Series {
    pub name: String,
    pub points: Arc<[(f64, f64)]>,
}
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Chart {
    pub key: String,
    pub title: String,
    pub kind: Kind,
    pub axis: Axis,
    pub unit: String,
    pub categories: Vec<String>,
    pub series: Vec<Series>,
    /// FNV-1a over the content; cache key.
    pub version: u64,
}

struct Fnv(u64);
impl Fnv {
    fn bytes(&mut self, b: &[u8]) {
        for &x in b {
            self.0 = (self.0 ^ u64::from(x)).wrapping_mul(0x100_0000_01b3);
        }
    }
    fn str(&mut self, s: &str) {
        self.bytes(s.as_bytes());
        self.bytes(&[0xff]);
    }
}

impl Chart {
    pub fn new(
        key: impl Into<String>,
        title: impl Into<String>,
        kind: Kind,
        axis: Axis,
        unit: impl Into<String>,
    ) -> Self {
        let mut c = Self {
            key: key.into(),
            title: title.into(),
            kind,
            axis,
            unit: unit.into(),
            ..Self::default()
        };
        c.version = c.hash();
        c
    }
    /// Sorts by x and drops non-finite points.
    pub fn series(mut self, name: impl Into<String>, mut points: Vec<(f64, f64)>) -> Self {
        points.retain(|p| p.0.is_finite() && p.1.is_finite());
        neil_core::sort::by(&mut *points, |a, b| a.0.total_cmp(&b.0));
        self.series.push(Series {
            name: name.into(),
            points: points.into(),
        });
        self.version = self.hash();
        self
    }
    pub fn categories(mut self, cats: Vec<String>) -> Self {
        self.categories = cats;
        self.version = self.hash();
        self
    }
    pub fn is_empty(&self) -> bool {
        self.series.iter().all(|s| s.points.is_empty())
    }
    fn hash(&self) -> u64 {
        let mut h = Fnv(0xcbf2_9ce4_8422_2325);
        h.str(&self.key);
        h.bytes(&[self.kind as u8, self.axis as u8]);
        h.str(&self.unit);
        for c in &self.categories {
            h.str(c);
        }
        for s in &self.series {
            h.str(&s.name);
            for &(x, y) in s.points.iter() {
                h.bytes(&x.to_bits().to_le_bytes());
                h.bytes(&y.to_bits().to_le_bytes());
            }
        }
        h.0
    }
}

/// Keeps the min-y and max-y point of each of `buckets` index buckets (spikes survive); O(n).
pub fn downsample(points: &[(f64, f64)], buckets: usize) -> Vec<(f64, f64)> {
    let b = buckets.max(1);
    let n = points.len();
    if n <= 2 * b {
        return points.to_vec();
    }
    let mut out = Vec::with_capacity(2 * b);
    let (mut cur, mut lo, mut hi) = (0, 0, 0);
    let flush = |lo: usize, hi: usize, out: &mut Vec<(f64, f64)>| {
        out.push(points[lo.min(hi)]);
        if lo != hi {
            out.push(points[lo.max(hi)]);
        }
    };
    for (i, p) in points.iter().enumerate() {
        let k = i * b / n;
        if k != cur {
            flush(lo, hi, &mut out);
            (cur, lo, hi) = (k, i, i);
        }
        if p.1 < points[lo].1 {
            lo = i;
        }
        if p.1 > points[hi].1 {
            hi = i;
        }
    }
    flush(lo, hi, &mut out);
    out
}

pub const MAX_POINTS: usize = 2048;

/// Downsamples every series to `MAX_POINTS`; loaders call this off the UI thread.
pub fn prepare(mut c: Chart) -> Chart {
    for s in &mut c.series {
        if s.points.len() > MAX_POINTS {
            s.points = downsample(&s.points, MAX_POINTS / 2).into();
        }
    }
    c.version = c.hash();
    c
}

fn nice(x: f64, round: bool) -> f64 {
    let e = 10f64.powf(x.log10().floor());
    let f = x / e;
    let m = if round {
        match f {
            f if f < 1.5 => 1.0,
            f if f < 3.0 => 2.0,
            f if f < 7.0 => 5.0,
            _ => 10.0,
        }
    } else {
        match f {
            f if f <= 1.0 => 1.0,
            f if f <= 2.0 => 2.0,
            f if f <= 5.0 => 5.0,
            _ => 10.0,
        }
    };
    m * e
}

/// Ascending 1/2/5 x 10^k ticks, first <= min, last >= max.
pub fn nice_ticks(min: f64, max: f64, n: usize) -> Vec<f64> {
    if !min.is_finite() || !max.is_finite() {
        return vec![0.0, 1.0];
    }
    let (mut lo, mut hi) = (min.min(max), min.max(max));
    if lo == hi {
        let d = if lo == 0.0 { 1.0 } else { lo.abs() * 0.1 };
        (lo, hi) = (lo - d, hi + d);
    }
    let step = nice(nice(hi - lo, false) / (n.max(2) - 1) as f64, true);
    let a = (lo / step).floor() as i64;
    let b = (hi / step).ceil() as i64;
    (a..=b).map(|k| k as f64 * step).collect()
}

fn trim(mut s: String) -> String {
    if s.contains('.') {
        s.truncate(s.trim_end_matches('0').trim_end_matches('.').len());
    }
    s
}

fn compact(v: f64) -> String {
    let a = v.abs();
    let (d, suf) = match a {
        a if a >= 1e9 => (1e9, "G"),
        a if a >= 1e6 => (1e6, "M"),
        a if a >= 1e3 => (1e3, "k"),
        _ => (1.0, ""),
    };
    let p = if suf.is_empty() { 2 } else { 1 };
    format!("{}{suf}", trim(format!("{:.p$}", v / d)))
}

/// Compact value: 1.2k, 3.4M, 0.25, `$1.20`, `42%`, else `v unit`.
pub fn fmt_value(v: f64, unit: &str) -> String {
    match unit {
        "$" if v.abs() < 1e3 => format!("${v:.2}"),
        "$" => format!("${}", compact(v)),
        "%" => format!("{}%", compact(v)),
        _ => format!("{} {unit}", compact(v)).trim().to_string(),
    }
}

fn span(c: &Chart) -> f64 {
    let mut r = (f64::MAX, f64::MIN);
    for s in &c.series {
        if let (Some(a), Some(b)) = (s.points.first(), s.points.last()) {
            r = (r.0.min(a.0), r.1.max(b.0));
        }
    }
    (r.1 - r.0).max(0.0)
}

fn civil(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// Category name, or UTC `MM-DD HH:00` (span < 2 days) / `MM-DD`.
pub fn fmt_x(c: &Chart, x: f64) -> String {
    if c.axis == Axis::Category {
        return c
            .categories
            .get(x.max(0.0) as usize)
            .cloned()
            .unwrap_or_default();
    }
    let t = x.floor() as i64;
    let (_, m, d) = civil(t.div_euclid(86_400));
    if span(c) < 172_800.0 {
        format!("{m:02}-{d:02} {:02}:00", t.rem_euclid(86_400) / 3600)
    } else {
        format!("{m:02}-{d:02}")
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PathSpec {
    pub d: String,
    pub stroke: &'static str,
    /// "none" or a colour.
    pub fill: &'static str,
    pub width: f32,
    pub opacity: f32,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Tick {
    pub px: f32,
    pub label: String,
}
#[derive(Clone, Debug, PartialEq)]
pub struct HoverCol {
    pub x0: f32,
    pub x1: f32,
    pub cx: f32,
    pub label: String,
    /// (series name, formatted value, colour)
    pub values: Vec<(String, String, &'static str)>,
}
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Layout {
    pub w: f32,
    pub h: f32,
    /// x0, y0, x1, y1 in px.
    pub plot: (f32, f32, f32, f32),
    pub paths: Vec<PathSpec>,
    pub y_ticks: Vec<Tick>,
    pub x_ticks: Vec<Tick>,
    pub hover: Vec<HoverCol>,
    pub legend: Vec<(String, &'static str)>,
    pub empty: bool,
}

const DARK: [&str; 4] = ["#7c9cff", "#3fb97f", "#f2c037", "#c08cff"];
const LIGHT: [&str; 4] = ["#3355cc", "#187a4d", "#946000", "#8a3fc7"];

pub fn colour(theme: Theme, i: usize) -> &'static str {
    match theme {
        Theme::Dark => DARK[i % 4],
        Theme::Light => LIGHT[i % 4],
    }
}
pub fn grid_colour(theme: Theme) -> &'static str {
    match theme {
        Theme::Dark => "#23252e",
        Theme::Light => "#dcd9cf",
    }
}

fn num(s: &mut String, v: f64) {
    let t = (v * 10.0).round() as i64;
    if t < 0 {
        s.push('-');
    }
    let t = t.unsigned_abs();
    let (mut n, mut buf, mut i) = (t / 10, [0u8; 20], 20);
    loop {
        i -= 1;
        buf[i] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    s.extend(buf[i..].iter().map(|&b| b as char));
    if !t.is_multiple_of(10) {
        s.push('.');
        s.push((b'0' + (t % 10) as u8) as char);
    }
}

fn xy(s: &mut String, cmd: &str, x: f64, y: f64) {
    s.push_str(cmd);
    num(s, x);
    s.push(' ');
    num(s, y);
}

fn spec(d: String, stroke: &'static str, fill: &'static str, width: f32, opacity: f32) -> PathSpec {
    PathSpec {
        d,
        stroke,
        fill,
        width,
        opacity,
    }
}

fn nearest(p: &[(f64, f64)], x: f64) -> Option<(f64, f64)> {
    let i = p.partition_point(|q| q.0 < x);
    let a = p.get(i.wrapping_sub(1)).copied();
    match (a, p.get(i).copied()) {
        (Some(a), Some(b)) => Some(if x - a.0 <= b.0 - x { a } else { b }),
        (a, b) => a.or(b),
    }
}

pub fn layout(c: &Chart, w: f32, h: f32, theme: Theme) -> Layout {
    let mut l = Layout {
        w,
        h,
        ..Layout::default()
    };
    if c.is_empty() {
        l.empty = true;
        return l;
    }
    let spark = c.kind == Kind::Spark;
    let cat = c.axis == Axis::Category;
    let (x0, y0, x1, y1) = if spark {
        (1.0, 1.0, (w - 1.0).max(2.0), (h - 1.0).max(2.0))
    } else {
        (40.0, 4.0, (w - 4.0).max(41.0), (h - 16.0).max(5.0))
    };
    let (pw, ph) = (f64::from(x1 - x0), f64::from(y1 - y0));
    l.plot = (x0, y0, x1, y1);
    let ds: Vec<Vec<(f64, f64)>> = c
        .series
        .iter()
        .map(|s| {
            if cat {
                s.points.to_vec()
            } else {
                downsample(&s.points, pw as usize)
            }
        })
        .collect();
    l.legend = c
        .series
        .iter()
        .enumerate()
        .map(|(i, s)| (s.name.clone(), colour(theme, i)))
        .collect();
    let all = || ds.iter().flatten();
    let ncat = if cat {
        let m = all().map(|p| p.0 as usize + 1).max().unwrap_or(0);
        c.categories.len().max(m)
    } else {
        0
    };
    let (mut xa, mut xb) = if cat {
        (-0.5, ncat as f64 - 0.5)
    } else {
        all().fold((f64::MAX, f64::MIN), |r, p| (r.0.min(p.0), r.1.max(p.0)))
    };
    if xb <= xa {
        (xa, xb) = (xa - 0.5, xa + 0.5);
    }
    let px = |x: f64| f64::from(x0) + (x - xa) / (xb - xa) * pw;
    let (mut ymin, ymax) = all().fold((f64::MAX, f64::MIN), |r, p| (r.0.min(p.1), r.1.max(p.1)));
    if ymin >= 0.0 && !spark {
        ymin = 0.0;
    }
    let ticks = nice_ticks(ymin, ymax, ((ph / 28.0) as usize).max(2));
    let (lo, hi) = if spark {
        if ymax <= ymin {
            (ymin - 0.5, ymax + 0.5)
        } else {
            (ymin, ymax)
        }
    } else {
        (ticks[0], ticks[ticks.len() - 1])
    };
    let py = |y: f64| f64::from(y1) - (y - lo) / (hi - lo) * ph;
    let base = py(0f64.clamp(lo, hi));

    if !spark {
        let mut d = String::with_capacity(ticks.len() * 24);
        for &t in &ticks {
            let y = py(t);
            xy(&mut d, "M", f64::from(x0), y);
            xy(&mut d, " L", f64::from(x1), y);
            d.push(' ');
            l.y_ticks.push(Tick {
                px: y as f32,
                // Ticks carry only short units ($, %); the readout has the full one.
                label: fmt_value(
                    t,
                    if matches!(c.unit.as_str(), "$" | "%") {
                        &c.unit
                    } else {
                        ""
                    },
                ),
            });
        }
        l.paths.push(spec(d, grid_colour(theme), "none", 1.0, 1.0));
        let m = ((pw / 90.0) as usize).max(2);
        let xs: Vec<f64> = if cat {
            let n = ncat.min(m);
            (0..n)
                .map(|k| (k * ncat.saturating_sub(1) / (n - 1).max(1)) as f64)
                .collect()
        } else {
            (0..m)
                .map(|k| xa + (xb - xa) * k as f64 / (m - 1) as f64)
                .collect()
        };
        for x in xs {
            l.x_ticks.push(Tick {
                px: px(x) as f32,
                label: fmt_x(c, x),
            });
        }
    }

    for (i, p) in ds.iter().enumerate() {
        if p.is_empty() {
            continue;
        }
        let col = colour(theme, i);
        match c.kind {
            Kind::Line | Kind::Area | Kind::Spark => {
                let mut d = String::with_capacity(p.len() * 14 + 32);
                for (j, &(x, y)) in p.iter().enumerate() {
                    xy(&mut d, if j == 0 { "M" } else { " L" }, px(x), py(y));
                }
                if c.kind == Kind::Area {
                    let mut f = d.clone();
                    xy(&mut f, " L", px(p[p.len() - 1].0), base);
                    xy(&mut f, " L", px(p[0].0), base);
                    f.push_str(" Z");
                    l.paths.push(spec(f, "none", col, 0.0, 0.18));
                }
                l.paths.push(spec(d, col, "none", 1.5, 1.0));
            }
            Kind::Bar => {
                let ns = ds.len();
                let (bw, off) = if cat {
                    let slot = pw / ncat as f64;
                    let g = slot * 0.8;
                    (
                        (g / ns as f64).max(1.0),
                        (slot - g) / 2.0 + i as f64 * (g / ns as f64).max(1.0),
                    )
                } else {
                    // Series side by side within a point's slot (not on top of each other).
                    let g = pw / p.len() as f64 * 0.8;
                    let b = (g / ns as f64).max(1.0);
                    (b, i as f64 * b - g / 2.0 + b / 2.0)
                };
                let mut d = String::with_capacity(p.len() * 32);
                for &(x, y) in p {
                    let left = if cat {
                        f64::from(x0) + x.round() * pw / ncat as f64 + off
                    } else {
                        (px(x) - bw / 2.0 + off)
                            .clamp(f64::from(x0), (f64::from(x1) - bw).max(f64::from(x0)))
                    };
                    let t = py(y);
                    xy(&mut d, "M", left, t.min(base));
                    d.push_str(" h");
                    num(&mut d, bw);
                    d.push_str(" v");
                    num(&mut d, (t - base).abs());
                    d.push_str(" h-");
                    num(&mut d, bw);
                    d.push_str(" Z ");
                }
                l.paths.push(spec(d, "none", col, 0.0, 1.0));
            }
        }
    }

    let cols = if cat {
        ncat
    } else {
        // One column per data point when there are few (keyboard steps by point).
        let pts = ds.iter().map(Vec::len).max().unwrap_or(1);
        ((pw / 6.0) as usize).min(pts).clamp(1, 120)
    };
    let cw = pw / cols as f64;
    for j in 0..cols {
        let (a, cx) = (
            f64::from(x0) + j as f64 * cw,
            f64::from(x0) + (j as f64 + 0.5) * cw,
        );
        let dx = if cat {
            j as f64
        } else {
            xa + (cx - f64::from(x0)) / pw * (xb - xa)
        };
        let values = ds
            .iter()
            .enumerate()
            .filter_map(|(i, p)| {
                let q = nearest(p, dx).filter(|q| !cat || (q.0 - dx).abs() <= 0.5)?;
                Some((
                    c.series[i].name.clone(),
                    fmt_value(q.1, &c.unit),
                    colour(theme, i),
                ))
            })
            .collect();
        l.hover.push(HoverCol {
            x0: a as f32,
            x1: (a + cw) as f32,
            cx: cx as f32,
            label: fmt_x(c, dx),
            values,
        });
    }
    l
}

type Key = (String, u64, u32, u32, Theme);
/// Tiny move-to-front LRU of layouts.
pub struct Cache {
    cap: usize,
    items: Vec<(Key, Arc<Layout>)>,
}
impl Cache {
    pub fn new(cap: usize) -> Self {
        Self {
            cap: cap.max(1),
            items: Vec::new(),
        }
    }
    pub fn get(&mut self, c: &Chart, w: f32, h: f32, theme: Theme) -> Arc<Layout> {
        let k = (
            c.key.clone(),
            c.version,
            w.round() as u32,
            h.round() as u32,
            theme,
        );
        if let Some(i) = self.items.iter().position(|e| e.0 == k) {
            let e = self.items.remove(i);
            self.items.insert(0, e);
        } else {
            self.items.insert(0, (k, Arc::new(layout(c, w, h, theme))));
            self.items.truncate(self.cap);
        }
        self.items[0].1.clone()
    }
}

thread_local! { static CACHE: RefCell<Cache> = RefCell::new(Cache::new(32)); }

/// `layout` through a per-thread cache of 32.
pub fn cached(c: &Chart, w: f32, h: f32, theme: Theme) -> Arc<Layout> {
    CACHE.with(|k| k.borrow_mut().get(c, w, h, theme))
}

/// The one adapter every data source implements. Implementations run off the UI thread and
/// return `prepare`d charts.
pub trait ChartSource {
    fn id(&self) -> &str;
    fn label(&self) -> &str;
    fn charts(&self) -> Vec<Chart>;
}

/// Keyboard state of the palette-opened "Charts" overlay.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct ChartsUi {
    pub sel: usize,
    /// Hover column under the keyboard.
    pub cursor: Option<usize>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChartsKey {
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    Close,
}
impl ChartsUi {
    /// Returns false when the overlay should close.
    pub fn key(&mut self, k: ChartsKey, n_charts: usize, n_cols_of_sel: usize) -> bool {
        let last = n_cols_of_sel.checked_sub(1);
        match k {
            ChartsKey::Close => return false,
            ChartsKey::Up | ChartsKey::Down => {
                let max = n_charts.saturating_sub(1);
                self.sel = if k == ChartsKey::Up {
                    self.sel.saturating_sub(1)
                } else {
                    (self.sel + 1).min(max)
                };
                self.sel = self.sel.min(max);
                self.cursor = None;
            }
            _ => {
                let Some(last) = last else { return true };
                self.cursor = Some(match (k, self.cursor) {
                    (ChartsKey::Left, None) | (ChartsKey::End, _) => last,
                    (ChartsKey::Left, Some(i)) => i.saturating_sub(1),
                    (ChartsKey::Right, None) | (ChartsKey::Home, _) => 0,
                    (_, Some(i)) => (i + 1).min(last),
                    (_, None) => 0,
                });
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wave(n: usize) -> Vec<(f64, f64)> {
        (0..n)
            .map(|i| (i as f64 * 60.0, ((i * 7919) % 1000) as f64))
            .collect()
    }
    fn line(n: usize) -> Chart {
        Chart::new("k", "t", Kind::Line, Axis::Time, "").series("a", wave(n))
    }

    #[test]
    fn downsample_props() {
        let p: Vec<(f64, f64)> = (0..5000).map(|i| (i as f64, (i % 997) as f64)).collect();
        let d = downsample(&p, 100);
        assert!(d.len() <= 200 && d.len() > 100);
        let mx = |v: &[(f64, f64)]| v.iter().map(|p| p.1).fold(f64::MIN, f64::max);
        let mn = |v: &[(f64, f64)]| v.iter().map(|p| p.1).fold(f64::MAX, f64::min);
        assert_eq!((mx(&d), mn(&d)), (mx(&p), mn(&p)));
        assert!(d.windows(2).all(|w| w[0].0 < w[1].0));
        assert_eq!(downsample(&p[..10], 100), p[..10].to_vec());
        let m: Vec<(f64, f64)> = (0..1000).map(|i| (i as f64, i as f64)).collect();
        let d = downsample(&m, 10);
        assert_eq!((d[0], d[d.len() - 1]), (m[0], m[999]));
    }

    #[test]
    fn ticks() {
        let t = nice_ticks(0.0, 97.0, 6);
        assert_eq!(t, vec![0.0, 20.0, 40.0, 60.0, 80.0, 100.0]);
        let t = nice_ticks(3.0, 3.0, 5);
        assert!(t[0] < 3.0 && t[t.len() - 1] > 3.0);
        let t = nice_ticks(-7.0, 12.0, 5);
        assert!(t[0] <= -7.0 && t[t.len() - 1] >= 12.0);
        assert!(t.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn values() {
        assert_eq!(fmt_value(1234.0, ""), "1.2k");
        assert_eq!(fmt_value(3_400_000.0, ""), "3.4M");
        assert_eq!(fmt_value(0.25, ""), "0.25");
        assert_eq!(fmt_value(1.2, "$"), "$1.20");
        assert_eq!(fmt_value(42.0, "%"), "42%");
        assert_eq!(fmt_value(5.0, "ms"), "5 ms");
        assert_eq!(fmt_value(-1500.0, ""), "-1.5k");
    }

    #[test]
    fn x_labels() {
        let c = Chart::new("k", "t", Kind::Line, Axis::Time, "")
            .series("a", vec![(0.0, 1.0), (7200.0, 2.0)]);
        assert_eq!(fmt_x(&c, 3600.0), "01-01 01:00");
        let c = Chart::new("k", "t", Kind::Line, Axis::Time, "")
            .series("a", vec![(0.0, 1.0), (86400.0 * 60.0, 2.0)]);
        assert_eq!(fmt_x(&c, 86400.0 * 59.0), "03-01");
        let c = Chart::new("k", "t", Kind::Bar, Axis::Category, "").categories(vec!["a".into()]);
        assert_eq!(
            (fmt_x(&c, 0.0), fmt_x(&c, 5.0)),
            ("a".into(), String::new())
        );
    }

    #[test]
    fn version() {
        assert_eq!(line(10).version, line(10).version);
        let mut p = wave(10);
        p[3].1 += 1.0;
        let c = Chart::new("k", "t", Kind::Line, Axis::Time, "").series("a", p);
        assert_ne!(c.version, line(10).version);
        let c = Chart::new("k", "t", Kind::Line, Axis::Time, "")
            .series("a", vec![(2.0, 1.0), (f64::NAN, 1.0), (1.0, 5.0)]);
        assert_eq!(c.series[0].points[0].0, 1.0);
        assert_eq!(c.series[0].points.len(), 2);
    }

    #[test]
    fn prepare_caps() {
        let c = prepare(line(10_000));
        assert!(c.series[0].points.len() <= MAX_POINTS);
    }

    #[test]
    fn layout_empty() {
        let c = Chart::new("k", "t", Kind::Line, Axis::Time, "");
        let l = layout(&c, 300.0, 100.0, Theme::Dark);
        assert!(l.empty && l.w == 300.0 && l.h == 100.0 && l.paths.is_empty());
    }

    #[test]
    fn layout_line() {
        let l = layout(&line(500), 400.0, 120.0, Theme::Light);
        assert!(!l.empty && !l.y_ticks.is_empty() && !l.x_ticks.is_empty());
        let p = l.paths.last().unwrap();
        assert!(p.d.starts_with('M'));
        let (_, y0, _, y1) = l.plot;
        let ys: Vec<f32> =
            p.d.split(['M', 'L'])
                .filter_map(|s| s.split_whitespace().nth(1)?.parse().ok())
                .collect();
        assert!(!ys.is_empty() && ys.iter().all(|&y| y >= y0 - 0.1 && y <= y1 + 0.1));
        assert!(l.hover.len() <= 120 && !l.hover.is_empty());
        let mut sp = line(50);
        sp.kind = Kind::Spark;
        let s = layout(&sp, 100.0, 20.0, Theme::Dark);
        assert!(s.y_ticks.is_empty() && s.paths.len() == 1 && s.paths[0].width == 1.5);
    }

    #[test]
    fn layout_bar_category() {
        let cats: Vec<String> = ["a", "b", "c"].map(String::from).to_vec();
        let c = Chart::new("b", "t", Kind::Bar, Axis::Category, "")
            .categories(cats)
            .series("s1", vec![(0.0, 3.0), (1.0, 5.0), (2.0, 1.0)])
            .series("s2", vec![(0.0, 2.0), (2.0, 4.0)]);
        let l = layout(&c, 300.0, 120.0, Theme::Dark);
        assert_eq!(l.hover.len(), 3);
        assert_eq!(l.hover[1].values.len(), 1);
        assert_eq!(l.hover[0].label, "a");
        assert_eq!(l.paths.len(), 3);
        assert!(l.paths[1].d.contains(" v") && l.paths[1].d.ends_with("Z "));
    }

    #[test]
    fn cache_arc() {
        let mut k = Cache::new(2);
        let c = line(100);
        let a = k.get(&c, 300.0, 100.0, Theme::Dark);
        assert!(Arc::ptr_eq(&a, &k.get(&c, 300.4, 100.0, Theme::Dark)));
        assert!(!Arc::ptr_eq(&a, &k.get(&c, 300.0, 100.0, Theme::Light)));
        let c2 = Chart::new("k", "t", Kind::Line, Axis::Time, "").series("a", wave(101));
        assert!(!Arc::ptr_eq(&a, &k.get(&c2, 300.0, 100.0, Theme::Dark)));
        assert!(Arc::ptr_eq(
            &cached(&c, 9.0, 9.0, Theme::Dark),
            &cached(&c, 9.0, 9.0, Theme::Dark)
        ));
    }

    #[test]
    fn nav() {
        let mut u = ChartsUi::default();
        assert!(u.key(ChartsKey::Down, 3, 5) && u.sel == 1);
        u.key(ChartsKey::Down, 3, 5);
        u.key(ChartsKey::Down, 3, 5);
        assert_eq!(u.sel, 2);
        u.key(ChartsKey::Left, 3, 5);
        assert_eq!(u.cursor, Some(4));
        u.key(ChartsKey::Right, 3, 5);
        assert_eq!(u.cursor, Some(4));
        u.key(ChartsKey::Home, 3, 5);
        assert_eq!(u.cursor, Some(0));
        u.key(ChartsKey::Left, 3, 5);
        assert_eq!(u.cursor, Some(0));
        u.key(ChartsKey::End, 3, 5);
        assert_eq!(u.cursor, Some(4));
        u.key(ChartsKey::Up, 3, 5);
        assert_eq!((u.sel, u.cursor), (1, None));
        u.key(ChartsKey::Right, 3, 5);
        assert_eq!(u.cursor, Some(0));
        assert!(!u.key(ChartsKey::Close, 3, 5));
    }
}
