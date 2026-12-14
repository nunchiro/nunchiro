//! Submenu builders split out of `main.rs` to keep the main menu function and entry file compact.
use tauri::{
    AppHandle,
    menu::{IsMenuItem, MenuItem, PredefinedMenuItem, Submenu},
};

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
    let undo = PredefinedMenuItem::undo(app, None)?;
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
