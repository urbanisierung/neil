//! Attachments and inline images in the GUI (docs/ATTACHMENTS.md). Every file read, copy,
//! decode and delete runs on a blocking thread; the UI only gets the finished result. The
//! pure rules (names, limits, prompt text, finding image paths) are in `crate::attach`.
use crate::UiState;
use crate::attach::{self as at, Shown, Staged};
use dioxus::prelude::*;
use neil_core::SessionId;
use std::path::{Path, PathBuf};

/// Where attachments and previews live: Neil's data dir (never a repository).
fn data_dir(h: &super::GuiHandle) -> Option<PathBuf> {
    h.prefs_dir.clone()
}

/// A preview of `src` at most `max` pixels on its longest side, cached under the data dir.
/// SVG files are shown as they are (small ones only). `None`: not an image Neil can show.
pub fn preview(data: &Path, src: &Path, max: u32) -> Option<PathBuf> {
    prune(data);
    let meta = std::fs::metadata(src).ok().filter(|m| m.is_file())?;
    let ext = src.extension()?.to_str()?.to_ascii_lowercase();
    if ext == "svg" {
        return (meta.len() <= 1024 * 1024).then(|| src.to_path_buf());
    }
    if meta.len() > at::MAX_DECODE_BYTES {
        return None;
    }
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    let dir = at::thumb_dir(data);
    let out = dir.join(at::thumb_name(src, meta.len(), mtime, max));
    if out.is_file() {
        return Some(out);
    }
    let mut r = image::ImageReader::open(src)
        .ok()?
        .with_guessed_format()
        .ok()?;
    let mut lim = image::Limits::default();
    lim.max_image_width = Some(16_384);
    lim.max_image_height = Some(16_384);
    lim.max_alloc = Some(at::MAX_PIXELS * 4);
    r.limits(lim);
    let img = r.decode().ok()?;
    let (w, h) = at::fit(img.width(), img.height(), max);
    let small = if (w, h) == (img.width(), img.height()) {
        img
    } else {
        img.thumbnail(w, h)
    };
    crate::recents::private_dirs(&dir).ok()?;
    let tmp = out.with_extension("tmp");
    // Owner-only like the attachment it comes from.
    let mut f = std::io::BufWriter::new(crate::recents::create_private(&tmp).ok()?);
    small.write_to(&mut f, image::ImageFormat::Png).ok()?;
    std::io::Write::flush(&mut f).ok()?;
    drop(f);
    std::fs::rename(&tmp, &out).ok()?;
    Some(out)
}

/// Remove thumbnails (age, size cap) and attachment folders not touched for [`at::KEEP_DAYS`] (once per run).
fn prune(data: &Path) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let keep = std::time::Duration::from_secs(at::KEEP_DAYS * 86_400);
        // Thumbnails: same age limit plus a size cap, only inside our own `thumbs` folder.
        at::prune_files(&at::thumb_dir(data), keep, at::THUMB_CAP_BYTES);
        let Ok(rd) = std::fs::read_dir(data.join("attachments")) else {
            return;
        };
        for e in rd.flatten() {
            let old = e
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|age| age > keep);
            if old && e.file_type().is_ok_and(|t| t.is_dir()) {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
    });
}

/// What a file to stage comes from.
pub enum Source {
    Paths(Vec<PathBuf>),
    Png(Vec<u8>),
}

/// One file to write: a file to copy, clipboard bytes, or why it is left out.
type Job = Result<Result<PathBuf, Vec<u8>>, String>;

/// Copy `src` into the session's folder (blocking). Returns the staged files and one line
/// per file left out.
fn copy_in(data: &Path, id: &SessionId, first: usize, src: Source) -> (Vec<Staged>, Vec<String>) {
    prune(data);
    let dir = at::session_dir(data, id);
    let (mut ok, mut skipped) = (vec![], vec![]);
    if crate::recents::private_dirs(&dir).is_err() {
        return (
            ok,
            vec!["the attachment folder could not be created".into()],
        );
    }
    // What to write: the name shown, and the source (a file to copy or clipboard bytes).
    let jobs: Vec<(String, Job)> = match src {
        Source::Png(b) => vec![(format!("clipboard-{}.png", first + 1), Ok(Err(b)))],
        Source::Paths(paths) => paths
            .into_iter()
            .map(|p| {
                let name = p
                    .file_name()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "file".into());
                let job = match std::fs::metadata(&p) {
                    Ok(m) if !m.is_file() => Err("not a file".to_string()),
                    Ok(m) if m.len() > at::MAX_FILE_BYTES => Err(format!(
                        "larger than {}",
                        at::size_label(at::MAX_FILE_BYTES)
                    )),
                    Ok(_) => Ok(Ok(p)),
                    Err(_) => Err("cannot be read".to_string()),
                };
                (name, job)
            })
            .collect(),
    };
    for (name, job) in jobs {
        let n = first + ok.len();
        if n >= at::MAX_STAGED {
            skipped.push(format!(
                "{name}: at most {} files per message",
                at::MAX_STAGED
            ));
            continue;
        }
        let dest = dir.join(at::safe_name(&name, n + 1));
        let wrote = match job {
            Err(e) => Err(e),
            Ok(Ok(p)) => crate::recents::copy_private(&p, &dest).map_err(|e| e.to_string()),
            Ok(Err(b)) => crate::recents::write_private(&dest, &b)
                .map(|()| b.len() as u64)
                .map_err(|e| e.to_string()),
        };
        match wrote {
            Ok(bytes) => {
                let image = at::is_image(&dest);
                let thumb = image.then(|| preview(data, &dest, at::THUMB_PX)).flatten();
                ok.push(Staged {
                    path: dest,
                    name,
                    image,
                    bytes,
                    thumb,
                });
            }
            Err(e) => skipped.push(format!("{name}: {e}")),
        }
    }
    (ok, skipped)
}

/// Stage files for `id`'s next message. The copy and previews run on a blocking thread.
pub fn stage(mut ui: Signal<UiState>, h: &'static super::GuiHandle, id: SessionId, src: Source) {
    let Some(data) = data_dir(h) else {
        ui.write().toast = Some(crate::Toast::warn(
            "Nothing attached: Neil has no data folder to keep attachments in",
        ));
        return;
    };
    let first = ui.peek().attach.staged_for(&id).len();
    let i2 = id.clone();
    let task = h.rt.spawn_blocking(move || copy_in(&data, &i2, first, src));
    spawn(async move {
        let Ok((ok, skipped)) = tokio::task::unconstrained(task).await else {
            return;
        };
        let mut st = ui.write();
        let n = ok.len();
        for s in ok {
            st.attach.stage(&id, s);
        }
        st.toast = Some(match (n, skipped.first()) {
            (_, Some(why)) => crate::Toast::warn(format!("Not attached — {why}")),
            (0, None) => return,
            (n, None) => crate::Toast::ok(format!(
                "Attached {n} {} — sent with your next Enter in the terminal",
                if n == 1 { "file" } else { "files" }
            )),
        });
    });
}

/// Run `Cmd::Attach`: the file picker or the clipboard image, off the UI thread.
pub fn exec(mut ui: Signal<UiState>, h: &'static super::GuiHandle, id: SessionId, clipboard: bool) {
    let task =
        h.rt.spawn_blocking(move || -> Result<Option<Source>, String> {
            if clipboard {
                return crate::clip::paste_image(at::MAX_FILE_BYTES)
                    .map(|b| b.map(Source::Png))
                    .and_then(|s| {
                        s.map(Some)
                            .ok_or_else(|| "the clipboard holds no image".into())
                    });
            }
            if cfg!(target_os = "linux") && std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_none() {
                return Err(
                    "no desktop portal for a file picker — drop files on the terminal".into(),
                );
            }
            Ok(rfd::FileDialog::new()
                .set_title("Attach files")
                .set_directory(std::env::var_os("HOME").unwrap_or_default())
                .pick_files()
                .map(Source::Paths))
        });
    spawn(async move {
        match tokio::task::unconstrained(task).await {
            Ok(Ok(Some(src))) => stage(ui, super::handle(), id, src),
            Ok(Err(e)) => {
                ui.write().toast = Some(crate::Toast::warn(format!("Nothing attached — {e}")))
            }
            _ => {}
        }
    });
}

/// The bytes typed before the user's Enter: the staged files' paths as one bracketed paste
/// (taken from the tray; the copies stay on disk for the CLI to read).
pub fn take_for_send(
    st: &mut UiState,
    id: &SessionId,
    modes: neil_vt::InputModes,
) -> Option<Vec<u8>> {
    let staged = st.attach.take(id);
    let t = at::prompt_text(&staged);
    (!t.is_empty()).then(|| crate::termkeys::encode_paste(&t, modes))
}

/// Look for image paths in a fresh screen of `id` and show the ones that exist (blocking
/// part on its own thread). `seen` keeps the last reference list so an unchanged screen
/// costs nothing.
pub fn scan(
    mut ui: Signal<UiState>,
    h: &'static super::GuiHandle,
    id: &SessionId,
    text: &str,
    cwd: Option<String>,
    seen: &mut Option<(SessionId, Vec<String>)>,
) {
    let refs = at::image_refs(text);
    if refs.is_empty() || seen.as_ref().is_some_and(|(i, r)| i == id && *r == refs) {
        return;
    }
    *seen = Some((id.clone(), refs.clone()));
    let Some(data) = data_dir(h) else { return };
    let id = id.clone();
    let task = h.rt.spawn_blocking(move || {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let cwd = cwd.map(PathBuf::from);
        // Output text is untrusted: only files inside the work dir (or Neil's own data dir).
        let roots: Vec<PathBuf> = cwd.iter().cloned().chain([data.clone()]).collect();
        refs.iter()
            .take(at::MAX_REFS)
            .filter_map(|r| at::resolve(r, cwd.as_deref(), home.as_deref()))
            .filter_map(|p| at::confine(&p, &roots))
            .filter_map(|p| {
                let thumb = preview(&data, &p, at::THUMB_PX)?;
                let name = p.file_name()?.to_string_lossy().into_owned();
                Some(Shown {
                    path: p,
                    name,
                    thumb,
                })
            })
            .collect::<Vec<_>>()
    });
    spawn(async move {
        if let Ok(found) = tokio::task::unconstrained(task).await
            && !found.is_empty()
            && !ui
                .peek()
                .attach
                .shown
                .get(&id)
                .is_some_and(|v| found.iter().all(|f| v.contains(f)))
        {
            ui.write().attach.show(&id, found);
        }
    });
}

/// Open the large preview of `path` (made off the UI thread, at most [`at::VIEW_PX`]).
pub fn open_view(
    mut ui: Signal<UiState>,
    h: &'static super::GuiHandle,
    path: PathBuf,
    name: String,
) {
    let Some(data) = data_dir(h) else { return };
    let task =
        h.rt.spawn_blocking(move || preview(&data, &path, at::VIEW_PX));
    spawn(async move {
        match tokio::task::unconstrained(task).await {
            Ok(Some(p)) => ui.write().attach.viewing = Some((p, name)),
            Ok(None) => ui.write().toast = Some(crate::Toast::warn("This image cannot be shown")),
            Err(_) => {}
        }
    });
}

/// The chips above the terminal: what goes with the next message, each removable.
#[component]
pub fn AttachBar(id: SessionId, items: Vec<Staged>) -> Element {
    let mut ui = use_context::<Signal<UiState>>();
    rsx! {
        div { class: "attach-bar",
            for (i, s) in items.iter().enumerate() {
                div { class: "chip", key: "{s.path.display()}", title: "{s.path.display()}",
                    if let Some(t) = s.thumb.as_ref() {
                        img { class: "chip-thumb", src: "{at::file_url(t)}", alt: "{s.name}" }
                    } else {
                        span { class: "chip-icon", "📄" }
                    }
                    span { class: "chip-name", "{at::short_name(&s.name, 28)}" }
                    span { class: "chip-size", "{at::size_label(s.bytes)}" }
                    span {
                        class: "chip-x",
                        title: "Remove",
                        onclick: {
                            let id = id.clone();
                            move |e: MouseEvent| {
                                e.stop_propagation();
                                if let Some(s) = ui.write().attach.unstage(&id, i) {
                                    super::handle().rt.spawn_blocking(move || {
                                        let _ = std::fs::remove_file(&s.path);
                                    });
                                }
                            }
                        },
                        "×"
                    }
                }
            }
            span { class: "attach-hint", "Sent with your next Enter in the terminal" }
        }
    }
}

/// Images the session's output named: small previews, a click opens the large one.
#[component]
pub fn ImageStrip(items: Vec<Shown>) -> Element {
    let ui = use_context::<Signal<UiState>>();
    rsx! {
        div { class: "image-strip",
            span { class: "section-label", "Images" }
            for s in items.iter().cloned() {
                div {
                    class: "strip-item",
                    key: "{s.path.display()}",
                    title: "{s.path.display()}",
                    onclick: {
                        let (p, n) = (s.path.clone(), s.name.clone());
                        move |_| open_view(ui, super::handle(), p.clone(), n.clone())
                    },
                    img { class: "strip-thumb", src: "{at::file_url(&s.thumb)}", alt: "{s.name}" }
                    span { class: "strip-name", "{at::short_name(&s.name, 14)}" }
                }
            }
        }
    }
}

/// The large preview over everything; a click or Esc closes it.
#[component]
pub fn ImageViewer(path: PathBuf, name: String) -> Element {
    let mut ui = use_context::<Signal<UiState>>();
    rsx! {
        div { class: "overlay image-view", onclick: move |_| ui.write().attach.viewing = None,
            div { class: "image-view-box",
                img { class: "image-view-img", src: "{at::file_url(&path)}", alt: "{name}" }
                div { class: "muted", "{name} — click or Esc to close" }
            }
        }
    }
}

#[cfg(all(test, unix))]
mod private_tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn mode(p: &Path) -> u32 {
        std::fs::metadata(p).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn staged_files_thumbnails_and_their_dirs_are_owner_only() {
        let t = tempfile::tempdir().unwrap();
        let data = t.path().join("data");
        let src = t.path().join("pic.png");
        image::RgbImage::new(8, 8).save(&src).unwrap();
        std::fs::set_permissions(&src, std::fs::Permissions::from_mode(0o644)).unwrap();
        let id = SessionId::new();
        let (ok, skipped) = copy_in(&data, &id, 0, Source::Paths(vec![src]));
        assert!(skipped.is_empty(), "{skipped:?}");
        let s = &ok[0];
        assert_eq!(mode(&s.path), 0o600);
        assert_eq!(mode(s.path.parent().unwrap()), 0o700);
        assert_eq!(mode(&data.join("attachments")), 0o700);
        let thumb = s.thumb.as_ref().expect("thumbnail");
        assert_eq!(mode(thumb), 0o600);
        assert_eq!(mode(thumb.parent().unwrap()), 0o700);
        // Clipboard bytes too.
        let (ok, _) = copy_in(&data, &id, 1, Source::Png(vec![1, 2, 3]));
        assert_eq!(mode(&ok[0].path), 0o600);
    }
}
