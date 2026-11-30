//! `screenshot`: a PNG of an agent tab, written to the app's own `<home>/browser-shots/<space>.png`.
use super::*;
use objc2::{class, msg_send, rc::Retained, runtime::AnyObject};

/// The tallest page `--full` lays out for the picture (points); a taller one is cut at the bottom.
pub(super) const FULL_MAX: f64 = 8000.0;
/// The largest PNG kept.
pub(super) const BYTES_MAX: usize = 20 * 1024 * 1024;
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
        unsafe { snapshot(pv.inner().cast(), height, tx) }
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
    let dir = crate::home()?.join("browser-shots");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    // Written aside and renamed, so the CLI never reads half a file.
    let (file, part) = (dir.join(&name), dir.join(format!(".{name}.part")));
    std::fs::write(&part, &png).map_err(|e| e.to_string())?;
    std::fs::rename(&part, &file).map_err(|e| e.to_string())?;
    r["file"] = file.display().to_string().into();
    r["width"] = w.into();
    r["height"] = h.into();
    r["bytes"] = png.len().into();
    r["cut"] = full.is_some_and(|h| h > FULL_MAX).into();
    Ok(())
}

type Shot = Result<(Vec<u8>, u64, u64), String>;

/// `takeSnapshotWithConfiguration:completionHandler:` of the view's bounds; with `height` the view is that tall for
/// the picture and gets its own frame back in the completion. Sends (PNG, pixel width, pixel height).
/// # Safety
/// `wk` is a live WKWebView and this runs on the main thread.
unsafe fn snapshot(wk: *mut AnyObject, height: Option<f64>, tx: mpsc::Sender<Shot>) {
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
        let block = block2::RcBlock::new(move |image: *mut AnyObject, error: *mut AnyObject| {
            if tall.is_some() {
                let _: () = msg_send![&*keep, setFrame: before];
            }
            let _ = tx.send(if !error.is_null() {
                Err(mac::error_text(error))
            } else if image.is_null() {
                Err("The page drew no picture".into())
            } else {
                png(image)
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
