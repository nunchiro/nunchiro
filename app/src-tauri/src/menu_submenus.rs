//! Submenu builders split out of `main.rs` to keep the main menu function and entry file compact.
use tauri::{
    AppHandle, Manager,
    menu::{IsMenuItem, MenuItem, PredefinedMenuItem, Submenu},
};

/// Edit > Undo, the page's own command: the platform's undo item took Cmd+Z and knew only text, so the page's Undo offer
/// (a closed tab, say) never ran.
pub const UNDO: &str = "undo.last";

/// Runs Edit > Undo: `page` (the page's script) unless another view has the keyboard, such as a browser page's field;
/// that view gets the platform's own undo, as the predefined item gave it.
pub fn undo(app: &AppHandle, page: impl FnOnce()) {
    #[cfg(target_os = "macos")]
    {
        let (tx, rx) = std::sync::mpsc::channel();
        // A menu event is on the main thread, where `with_webview` runs its closure at once.
        if let Some(main) = app.get_webview("main") {
            let _ = main.with_webview(move |wv| {
                let _ = tx.send(undo_outside(wv.inner()));
            });
        }
        if rx.try_recv() == Ok(true) {
            return;
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = app;
    page();
}

/// Sends `undo:` to the key window's first responder when that is a view outside `page`; false when it is not.
#[cfg(target_os = "macos")]
fn undo_outside(page: *mut std::ffi::c_void) -> bool {
    use objc2_app_kit::{NSApplication, NSView};
    let Some(mtm) = objc2_foundation::MainThreadMarker::new() else {
        return false;
    };
    if page.is_null() {
        return false;
    }
    // SAFETY: Tauri hands out the live WKWebView of the main page, read here on the main thread.
    let page = unsafe { &*(page as *const NSView) };
    let app = NSApplication::sharedApplication(mtm);
    let outside = app
        .keyWindow()
        .and_then(|w| w.firstResponder())
        .is_some_and(|r| {
            r.downcast_ref::<NSView>()
                .is_some_and(|v| !v.isDescendantOf(page))
        });
    // SAFETY: `undo:` is the action the platform's own Undo item sends, with no target and no sender to outlive.
    outside && unsafe { app.sendAction_to_from(objc2::sel!(undo:), None, None) }
}

pub fn file_and_edit_menus(
    app: &AppHandle,
    files: &[MenuItem<tauri::Wry>],
    edits: &[MenuItem<tauri::Wry>],
) -> tauri::Result<(Submenu<tauri::Wry>, Submenu<tauri::Wry>)> {
    let sep_a = PredefinedMenuItem::separator(app)?;
    let sep_b = PredefinedMenuItem::separator(app)?;
    let mut file_items: Vec<&dyn IsMenuItem<tauri::Wry>> = Vec::new();
    for (idx, item) in files.iter().enumerate() {
        if idx == 3 {
            file_items.push(&sep_a);
        } else if idx == 5 {
            file_items.push(&sep_b);
        }
        file_items.push(item);
    }
    let file = Submenu::with_items(app, "File", true, &file_items)?;
    // Without an Edit menu macOS drops Cmd+C/V/X/A/Z in the webview.
    let undo = MenuItem::with_id(app, UNDO, "Undo", true, Some("CmdOrCtrl+Z"))?;
    let redo = PredefinedMenuItem::redo(app, None)?;
    let sep_e1 = PredefinedMenuItem::separator(app)?;
    let cut = PredefinedMenuItem::cut(app, None)?;
    let copy = PredefinedMenuItem::copy(app, None)?;
    let paste = PredefinedMenuItem::paste(app, None)?;
    let select_all = PredefinedMenuItem::select_all(app, None)?;
    let sep_e2 = PredefinedMenuItem::separator(app)?;
    let mut edit_items: Vec<&dyn IsMenuItem<tauri::Wry>> = vec![
        &undo,
        &redo,
        &sep_e1,
        &cut,
        &copy,
        &paste,
        &select_all,
        &sep_e2,
    ];
    for item in edits {
        edit_items.push(item);
    }
    let edit = Submenu::with_items(app, "Edit", true, &edit_items)?;
    Ok((file, edit))
}

pub fn view_menu(
    app: &AppHandle,
    pages: &[MenuItem<tauri::Wry>],
    bars: &[MenuItem<tauri::Wry>],
    zoom: &[MenuItem<tauri::Wry>],
    go_to_tab: &Submenu<tauri::Wry>,
) -> tauri::Result<Submenu<tauri::Wry>> {
    Submenu::with_items(
        app,
        "View",
        true,
        &[
            &pages[0],
            &pages[1],
            &PredefinedMenuItem::separator(app)?,
            &pages[2],
            &pages[3],
            &pages[4],
            &PredefinedMenuItem::separator(app)?,
            &bars[0],
            &bars[1],
            &bars[2],
            &PredefinedMenuItem::separator(app)?,
            &zoom[0],
            &zoom[1],
            &zoom[2],
            &PredefinedMenuItem::separator(app)?,
            go_to_tab,
        ],
    )
}
