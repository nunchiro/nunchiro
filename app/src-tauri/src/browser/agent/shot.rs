//! `screenshot`: a PNG of an agent tab, written to the app's own `<home>/browser-shots/<space>.png` (the space is the
//! session; the core deletes the file when the session closes, sessions/close.rs `remove_hooks`).
use super::*;
use objc2::{class, msg_send, rc::Retained, runtime::AnyObject};
use std::path::{Path, PathBuf};

/// The tallest page `--full` lays out for the picture (points); a taller one is cut at the bottom.
pub(super) const FULL_MAX: f64 = 8000.0;
/// The largest PNG kept.
pub(super) const BYTES_MAX: usize = 20 * 1024 * 1024;
/// The most pixels a picture is drawn with: a larger one is drawn narrower (scaled down whole), so a tall page on a
/// Retina screen never makes WebKit and the encoder handle hundreds of megabytes.
pub(super) const PIXELS_MAX: f64 = 16_000_000.0;
/// How long WebKit has to draw it.
const SHOT_WAIT: Duration = Duration::from_secs(5);

/// The file a space's screenshot goes to; `None` for a space whose name is not a plain file name.
pub(super) fn file_name(space: &str) -> Option<String> {
    (!space.is_empty()
        && space
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'))
    .then(|| format!("{space}.png"))
}

/// The verb: the current tab's title, address and place, and its picture.
pub(super) fn verb(app: &AppHandle, space: &str, full: bool) -> Result<Value, String> {
    let wv = current(app, space)?;
    let info = js(&wv, json!({"op": "info", "height": full}))?;
    let mut r = json!({"title": info["title"], "url": info["url"]});
    let height = full.then(|| info["height"].as_f64().unwrap_or(0.0));
    take(&wv, space, height, &mut r)?;
    place(space, wv.label(), &mut r);
    Ok(r)
}

/// Draws `wv` (with `full`, laid out at that page height, capped) and writes the PNG; `r` gets its path and size.
fn take(wv: &tauri::Webview, space: &str, full: Option<f64>, r: &mut Value) -> Result<(), String> {
    let name = file_name(space).ok_or("This space has no screenshot file name")?;
    let height = full.map(|h| h.min(FULL_MAX));
    let (tx, rx) = mpsc::channel();
    let (sent, rec) = (Instant::now(), hops());
    wv.with_webview(move |pv| {
        hop_in(&rec, |h| h.main += sent.elapsed());
        unsafe { snapshot(pv.inner().cast(), height, None, tx) }
    })
    .map_err(|e| e.to_string())?;
    let got = rx.recv_timeout(SHOT_WAIT.min(left()));
    hop(|h| (h.call, h.calls) = (h.call + sent.elapsed(), h.calls + 1));
    let (png, w, h) =
        got.map_err(|_| "The page did not draw in time; nothing was saved".to_string())??;
    if png.len() > BYTES_MAX {
        return Err(format!(
            "The screenshot is over {} MB; try without --full",
            BYTES_MAX >> 20
        ));
    }
    let file = save(&crate::home()?.join("browser-shots"), &name, &png)?;
    r["file"] = file.display().to_string().into();
    r["width"] = w.into();
    r["height"] = h.into();
    r["bytes"] = png.len().into();
    r["cut"] = full.is_some_and(|h| h > FULL_MAX).into();
    Ok(())
}

/// A witnessed Step's evidence (`step`): the PNG of `rect` (view points), drawn at about one pixel per point.
pub(super) fn crop(wv: &tauri::Webview, rect: mac::Rect) -> Result<Vec<u8>, String> {
    let (tx, rx) = mpsc::channel();
    wv.with_webview(move |pv| unsafe { snapshot(pv.inner().cast(), None, Some(rect), tx) })
        .map_err(|e| e.to_string())?;
    let (png, ..) = rx
        .recv_timeout(SHOT_WAIT.min(left()))
        .map_err(|_| "The page did not draw in time; nothing was pressed".to_string())??;
    Ok(png)
}

/// Writes `png` as `dir/name`, never through a link: `dir` must be a real folder (made 0700 when missing), the bytes go
/// to a new `.part` file (`O_EXCL | O_NOFOLLOW`) renamed over the name, so the CLI never reads half a file.
pub(super) fn save(dir: &Path, name: &str, png: &[u8]) -> Result<PathBuf, String> {
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
    match std::fs::symlink_metadata(dir) {
        Ok(m) if m.is_dir() => {}
        Ok(_) => return Err("browser-shots is not a folder (a link?); nothing was saved".into()),
        Err(_) => std::fs::DirBuilder::new()
            .mode(0o700)
            .create(dir)
            .map_err(|e| e.to_string())?,
    }
    let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
    let (file, part) = (dir.join(name), dir.join(format!(".{name}.part")));
    let _ = std::fs::remove_file(&part); // a crashed run's leftover (a link is removed, not followed)
    let mut out = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&part)
        .map_err(|e| e.to_string())?;
    std::io::Write::write_all(&mut out, png).map_err(|e| e.to_string())?;
    drop(out);
    std::fs::rename(&part, &file).map_err(|e| e.to_string())?;
    Ok(file)
}

type Shot = Result<(Vec<u8>, u64, u64), String>;

/// The snapshot width (points) that keeps a `w` x `h` point picture at `scale` pixels per point within `PIXELS_MAX`;
/// `None` when it fits as drawn.
pub(super) fn fit_width(w: f64, h: f64, scale: f64) -> Option<f64> {
    let pixels = w * h * scale * scale;
    (w > 0.0 && pixels > PIXELS_MAX).then(|| (w * (PIXELS_MAX / pixels).sqrt()).floor().max(1.0))
}

/// An NSImage handed to the encoding thread. Safety: the image is not changed after WebKit hands it over, and NSImage
/// may be read from another thread.
struct Image(Retained<AnyObject>);
unsafe impl Send for Image {}

/// `takeSnapshotWithConfiguration:completionHandler:` of the view's bounds, or of `rect` only; with `height` the view is
/// that tall for the picture and gets its own frame back in the completion. Sends (PNG, pixel width, pixel height).
/// # Safety
/// `wk` is a live WKWebView and this runs on the main thread. The PNG is made on a thread of its own.
unsafe fn snapshot(
    wk: *mut AnyObject,
    height: Option<f64>,
    rect: Option<mac::Rect>,
    tx: mpsc::Sender<Shot>,
) {
    unsafe {
        let Some(keep) = Retained::retain(wk) else {
            let _ = tx.send(Err("The tab is closed".into()));
            return;
        };
        let before: mac::Rect = msg_send![wk, frame];
        let tall = height.filter(|h| *h > before.size.y);
        if let Some(h) = tall {
            let mut at = before;
            at.size.y = h;
            let _: () = msg_send![wk, setFrame: at];
        }
        let config: Retained<AnyObject> = msg_send![class!(WKSnapshotConfiguration), new];
        let window: *mut AnyObject = msg_send![wk, window];
        let scale: f64 = if window.is_null() {
            2.0
        } else {
            msg_send![window, backingScaleFactor]
        };
        let width = match rect {
            Some(r) => {
                let _: () = msg_send![&*config, setRect: r];
                Some((r.size.x / scale).max(1.0))
            }
            None => fit_width(before.size.x, tall.unwrap_or(before.size.y), scale),
        };
        if let Some(w) = width {
            let n: *mut AnyObject = msg_send![class!(NSNumber), numberWithDouble: w];
            let _: () = msg_send![&*config, setSnapshotWidth: n];
        }
        let block = block2::RcBlock::new(move |image: *mut AnyObject, error: *mut AnyObject| {
            if tall.is_some() {
                let _: () = msg_send![&*keep, setFrame: before];
            }
            if !error.is_null() {
                let _ = tx.send(Err(mac::error_text(error)));
                return;
            }
            let Some(image) = Retained::retain(image) else {
                let _ = tx.send(Err("The page drew no picture".into()));
                return;
            };
            // The TIFF and PNG encoding of a large picture takes long: off the main thread, so the window stays live.
            let (image, tx) = (Image(image), tx.clone());
            std::thread::spawn(move || {
                let image = image;
                objc2::rc::autoreleasepool(|_| {
                    let _ = tx.send(png(Retained::as_ptr(&image.0).cast_mut()));
                });
            });
        });
        let _: () =
            msg_send![wk, takeSnapshotWithConfiguration: &*config, completionHandler: &*block];
    }
}

/// An NSImage as PNG bytes through NSBitmapImageRep.
unsafe fn png(image: *mut AnyObject) -> Shot {
    unsafe {
        let tiff: *mut AnyObject = msg_send![image, TIFFRepresentation];
        let rep: *mut AnyObject = if tiff.is_null() {
            tiff
        } else {
            msg_send![class!(NSBitmapImageRep), imageRepWithData: tiff]
        };
        if rep.is_null() {
            return Err("The picture could not be read".into());
        }
        let none: *mut AnyObject = msg_send![class!(NSDictionary), dictionary];
        // NSBitmapImageFileTypePNG
        let data: *mut AnyObject =
            msg_send![rep, representationUsingType: 4usize, properties: none];
        if data.is_null() {
            return Err("The picture could not be made a PNG".into());
        }
        let len: usize = msg_send![data, length];
        let bytes: *const std::ffi::c_void = msg_send![data, bytes];
        let (w, h): (isize, isize) = (msg_send![rep, pixelsWide], msg_send![rep, pixelsHigh]);
        let png = if bytes.is_null() {
            Vec::new()
        } else {
            std::slice::from_raw_parts(bytes.cast::<u8>(), len).to_vec()
        };
        Ok((png, w.max(0) as u64, h.max(0) as u64))
    }
}
