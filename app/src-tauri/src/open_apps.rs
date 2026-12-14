//! Read-only enumeration of open macOS desktop apps and their on-screen windows for `@` mentions.
//!
//! Uses only `NSWorkspace.sharedWorkspace.runningApplications` (regular GUI apps) and
//! `CGWindowListCopyWindowInfo(kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements, 0)`.
//! Never calls `CGRequestScreenCaptureAccess` or any API that triggers a macOS TCC prompt: if window titles are
//! unavailable because the app holds no Screen Recording grant, running apps are returned with empty window lists.
use std::collections::{HashMap, HashSet};

#[cfg(target_os = "macos")]
use std::sync::Mutex;

const MAX_APPS: usize = 32;
const MAX_WINDOWS_PER_APP: usize = 12;
const MAX_TITLE_CHARS: usize = 120;
#[cfg(target_os = "macos")]
const ICON_SIDE: usize = 32;
#[cfg(target_os = "macos")]
const ICON_CACHE_MAX: usize = 128;

/// Payload returned by the `list_open_apps` Tauri command.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenAppsReply {
    pub apps: Vec<OpenApp>,
}

/// One running GUI application and its visible titled windows.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenApp {
    pub bundle_id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_data_url: Option<String>,
    pub windows: Vec<OpenWindow>,
}

/// One on-screen normal-layer window belonging to an `OpenApp`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenWindow {
    pub window_id: u64,
    pub title: String,
}

/// Raw running-application record before privacy filtering, window grouping, and sorting.
#[derive(Debug, Clone)]
pub(crate) struct RawApp {
    pub(crate) bundle_id: String,
    pub(crate) name: String,
    pub(crate) pid: i32,
    pub(crate) is_active: bool,
    pub(crate) icon_data_url: Option<String>,
}

/// Raw on-screen window record from the window server before filtering and grouping.
#[derive(Debug, Clone)]
pub(crate) struct RawWindow {
    pub(crate) owner_pid: i32,
    pub(crate) window_id: u64,
    pub(crate) layer: i32,
    pub(crate) title: Option<String>,
}

/// Exact bundle-id denylist (matched case-insensitively): credential managers, system agents, and settings.
const DENIED_BUNDLE_EXACT: &[&str] = &[
    "dev.nunchiro",
    "com.apple.passwords",
    "com.apple.keychainaccess",
    "com.apple.securityagent",
    "com.apple.coreservicesuiagent",
    "com.apple.usernotificationcenter",
    "com.apple.loginwindow",
    "com.apple.systemuiserver",
    "com.apple.systempreferences",
    "com.apple.systemsettings",
];

/// Bundle-id prefixes (matched case-insensitively): Nunchiro family + password/credential managers.
const DENIED_BUNDLE_PREFIX: &[&str] = &[
    "dev.nunchiro.",
    "com.1password.",
    "com.agilebits.onepassword",
    "com.bitwarden.",
    "org.keepassxc.",
    "com.dashlane.",
    "com.lastpass.",
    "in.sinew.enpass",
    "io.enpass.",
    "me.proton.pass",
    "ch.protonmail.pass",
    "com.keepersecurity.",
    "com.nordsec.nordpass",
    "com.siber.roboform",
    "com.markmcguill.strongbox",
    "com.hicknhacksoftware.macpass",
    "com.keepassium.",
];

/// Localized app-name denylist fallback (matched case-insensitively) when bundle id is absent or renamed.
const DENIED_NAMES: &[&str] = &[
    "nunchiro",
    "nunchiro hands",
    "passwords",
    "keychain access",
    "1password",
    "bitwarden",
    "keepassxc",
    "dashlane",
    "lastpass",
    "enpass",
    "proton pass",
    "keeper password manager",
    "nordpass",
    "roboform",
    "strongbox",
    "macpass",
    "keepassium",
    "securityagent",
    "coreservicesuiagent",
    "usernotificationcenter",
    "loginwindow",
    "systemuiserver",
    "system settings",
    "system preferences",
];

/// Returns `true` when an app must never be exposed in `@` mention results.
pub(crate) fn is_denied_app(bundle_id: &str, name: &str, pid: i32, self_pid: i32) -> bool {
    if pid <= 0 || pid == self_pid {
        return true;
    }
    let bid = bundle_id.trim().to_ascii_lowercase();
    if !bid.is_empty()
        && (DENIED_BUNDLE_EXACT.contains(&bid.as_str())
            || DENIED_BUNDLE_PREFIX.iter().any(|p| bid.starts_with(p)))
    {
        return true;
    }
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    DENIED_NAMES.contains(&lower.as_str())
}

/// Collapses control characters/whitespace, trims, and caps long window titles cleanly with `…`.
pub(crate) fn normalize_title(raw: &str) -> Option<String> {
    let mut cleaned = String::with_capacity(raw.len().min(MAX_TITLE_CHARS + 4));
    let mut prev_space = true;
    for ch in raw.chars() {
        if ch.is_control() || ch.is_whitespace() {
            if !prev_space {
                cleaned.push(' ');
                prev_space = true;
            }
        } else {
            cleaned.push(ch);
            prev_space = false;
        }
    }
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut chars = trimmed.chars();
    let prefix: String = chars.by_ref().take(MAX_TITLE_CHARS).collect();
    if chars.next().is_some() {
        let head: String = prefix
            .chars()
            .take(MAX_TITLE_CHARS.saturating_sub(1))
            .collect();
        Some(format!("{}…", head.trim_end()))
    } else {
        Some(prefix)
    }
}

fn group_windows_by_pid(raw_windows: Vec<RawWindow>) -> HashMap<i32, Vec<OpenWindow>> {
    let mut windows_by_pid: HashMap<i32, Vec<OpenWindow>> = HashMap::new();
    let mut seen_win_ids: HashMap<i32, HashSet<u64>> = HashMap::new();
    let mut seen_titles: HashMap<i32, HashSet<String>> = HashMap::new();

    for w in raw_windows {
        if w.layer != 0 || w.owner_pid <= 0 || w.window_id == 0 {
            continue;
        }
        let Some(title) = w.title.as_deref().and_then(normalize_title) else {
            continue;
        };
        let list = windows_by_pid.entry(w.owner_pid).or_default();
        if list.len() >= MAX_WINDOWS_PER_APP {
            continue;
        }
        if !seen_win_ids
            .entry(w.owner_pid)
            .or_default()
            .insert(w.window_id)
        {
            continue;
        }
        if !seen_titles
            .entry(w.owner_pid)
            .or_default()
            .insert(title.clone())
        {
            continue;
        }
        list.push(OpenWindow {
            window_id: w.window_id,
            title,
        });
    }
    windows_by_pid
}

/// Filters, groups, deduplicates, caps, and deterministically sorts raw apps and windows.
pub(crate) fn build_open_apps(
    raw_apps: Vec<RawApp>,
    raw_windows: Vec<RawWindow>,
    self_pid: i32,
) -> Vec<OpenApp> {
    let mut windows_by_pid = group_windows_by_pid(raw_windows);

    let mut seen_pids = HashSet::new();
    let mut merged_idx: HashMap<String, usize> = HashMap::new();
    let mut merged_win_ids: Vec<HashSet<u64>> = Vec::new();
    let mut merged_titles: Vec<HashSet<String>> = Vec::new();
    let mut candidates: Vec<(bool, OpenApp)> = Vec::new();

    for app in raw_apps {
        if is_denied_app(&app.bundle_id, &app.name, app.pid, self_pid) || !seen_pids.insert(app.pid)
        {
            continue;
        }
        let name = app.name.trim().to_string();
        let bundle_id = if app.bundle_id.trim().is_empty() {
            format!("pid.{}", app.pid)
        } else {
            app.bundle_id.trim().to_string()
        };
        let canonical = bundle_id.to_ascii_lowercase();
        let windows = windows_by_pid.remove(&app.pid).unwrap_or_default();

        if let Some(&idx) = merged_idx.get(&canonical) {
            candidates[idx].0 |= app.is_active;
            let entry = &mut candidates[idx].1;
            if entry.icon_data_url.is_none() && app.icon_data_url.is_some() {
                entry.icon_data_url = app.icon_data_url;
            }
            for win in windows {
                if entry.windows.len() >= MAX_WINDOWS_PER_APP {
                    break;
                }
                if merged_win_ids[idx].insert(win.window_id)
                    && merged_titles[idx].insert(win.title.clone())
                {
                    entry.windows.push(win);
                }
            }
        } else {
            let idx = candidates.len();
            merged_idx.insert(canonical, idx);
            merged_win_ids.push(windows.iter().map(|w| w.window_id).collect());
            merged_titles.push(windows.iter().map(|w| w.title.clone()).collect());
            candidates.push((
                app.is_active,
                OpenApp {
                    bundle_id,
                    name,
                    icon_data_url: app.icon_data_url,
                    windows,
                },
            ));
        }
    }

    // Active/frontmost app first, then alphabetical by case-insensitive app name, bundle id.
    candidates.sort_by(|(a_act, a), (b_act, b)| {
        b_act
            .cmp(a_act)
            .then_with(|| {
                a.name
                    .to_ascii_lowercase()
                    .cmp(&b.name.to_ascii_lowercase())
            })
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.bundle_id.cmp(&b.bundle_id))
    });

    candidates
        .into_iter()
        .take(MAX_APPS)
        .map(|(_, app)| app)
        .collect()
}

/// Lists open regular GUI applications and their visible titled windows (main window only, read-only).
#[tauri::command]
pub async fn list_open_apps<R: tauri::Runtime>(
    webview: tauri::Webview<R>,
) -> Result<OpenAppsReply, String> {
    crate::cli_install::main_only(&webview)?;
    tauri::async_runtime::spawn_blocking(|| OpenAppsReply {
        apps: enumerate_platform_apps(),
    })
    .await
    .map_err(|e| e.to_string())
}

#[cfg(not(target_os = "macos"))]
fn enumerate_platform_apps() -> Vec<OpenApp> {
    Vec::new()
}

#[cfg(target_os = "macos")]
fn enumerate_platform_apps() -> Vec<OpenApp> {
    let self_pid = std::process::id() as i32;
    macos::enumerate(self_pid)
}

#[cfg(target_os = "macos")]
mod macos {
    use super::{
        ICON_CACHE_MAX, ICON_SIDE, Mutex, OpenApp, RawApp, RawWindow, build_open_apps,
        is_denied_app,
    };
    use base64::Engine as _;
    use objc2::{
        Encode, Encoding, RefEncode, class, msg_send,
        rc::autoreleasepool,
        runtime::{AnyObject, Bool},
    };
    use std::{
        collections::{HashMap, VecDeque},
        ffi::{CStr, c_char, c_void},
        ptr,
        sync::OnceLock,
    };

    const ACTIVATION_POLICY_REGULAR: isize = 0;
    const WINDOW_LIST_OPTION_ON_SCREEN_ONLY: u32 = 1 << 0;
    const WINDOW_LIST_EXCLUDE_DESKTOP_ELEMENTS: u32 = 1 << 4;
    const NULL_WINDOW_ID: u32 = 0;
    const CF_NUMBER_SINT32_TYPE: isize = 3;
    const CF_NUMBER_SINT64_TYPE: isize = 4;
    const CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
    const CG_IMAGE_ALPHA_PREMULTIPLIED_LAST: u32 = 1;
    const CG_BITMAP_BYTE_ORDER_32_BIG: u32 = 4 << 12;
    const CG_INTERPOLATION_HIGH: i32 = 3;
    const NS_BITMAP_FILE_TYPE_PNG: usize = 4;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGPoint {
        x: f64,
        y: f64,
    }
    unsafe impl Encode for CGPoint {
        const ENCODING: Encoding = Encoding::Struct("CGPoint", &[f64::ENCODING, f64::ENCODING]);
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGSize {
        width: f64,
        height: f64,
    }
    unsafe impl Encode for CGSize {
        const ENCODING: Encoding = Encoding::Struct("CGSize", &[f64::ENCODING, f64::ENCODING]);
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGRect {
        origin: CGPoint,
        size: CGSize,
    }
    unsafe impl Encode for CGRect {
        const ENCODING: Encoding =
            Encoding::Struct("CGRect", &[CGPoint::ENCODING, CGSize::ENCODING]);
    }
    unsafe impl RefEncode for CGRect {
        const ENCODING_REF: Encoding = Encoding::Pointer(&Self::ENCODING);
    }

    #[repr(C)]
    struct CGImage {
        _private: [u8; 0],
    }
    unsafe impl RefEncode for CGImage {
        const ENCODING_REF: Encoding = Encoding::Pointer(&Encoding::Struct("CGImage", &[]));
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFRelease(cf: *const c_void);
        fn CFGetTypeID(cf: *const c_void) -> usize;
        fn CFArrayGetCount(array: *const c_void) -> isize;
        fn CFArrayGetValueAtIndex(array: *const c_void, idx: isize) -> *const c_void;
        fn CFDictionaryGetTypeID() -> usize;
        fn CFDictionaryGetValue(dict: *const c_void, key: *const c_void) -> *const c_void;
        fn CFNumberGetTypeID() -> usize;
        fn CFNumberGetValue(number: *const c_void, kind: isize, out: *mut c_void) -> bool;
        fn CFStringGetTypeID() -> usize;
        fn CFStringGetLength(s: *const c_void) -> isize;
        fn CFStringGetMaximumSizeForEncoding(len: isize, encoding: u32) -> isize;
        fn CFStringGetCString(
            s: *const c_void,
            buf: *mut c_char,
            buf_size: isize,
            encoding: u32,
        ) -> bool;
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        static kCGWindowOwnerPID: *const c_void;
        static kCGWindowLayer: *const c_void;
        static kCGWindowName: *const c_void;
        static kCGWindowNumber: *const c_void;

        fn CGWindowListCopyWindowInfo(option: u32, relative_to: u32) -> *const c_void;
        fn CGColorSpaceCreateDeviceRGB() -> *mut c_void;
        fn CGColorSpaceRelease(space: *mut c_void);
        fn CGBitmapContextCreate(
            data: *mut c_void,
            width: usize,
            height: usize,
            bits_per_component: usize,
            bytes_per_row: usize,
            space: *mut c_void,
            bitmap_info: u32,
        ) -> *mut c_void;
        fn CGContextSetInterpolationQuality(ctx: *mut c_void, quality: i32);
        fn CGContextDrawImage(ctx: *mut c_void, rect: CGRect, image: *const CGImage);
        fn CGBitmapContextCreateImage(ctx: *mut c_void) -> *mut CGImage;
        fn CGContextRelease(ctx: *mut c_void);
        fn CGImageRelease(image: *mut CGImage);
    }

    struct IconCache {
        entries: HashMap<String, String>,
        order: VecDeque<String>,
    }

    fn icon_cache() -> &'static Mutex<IconCache> {
        static CACHE: OnceLock<Mutex<IconCache>> = OnceLock::new();
        CACHE.get_or_init(|| {
            Mutex::new(IconCache {
                entries: HashMap::new(),
                order: VecDeque::new(),
            })
        })
    }

    pub(super) fn enumerate(self_pid: i32) -> Vec<OpenApp> {
        autoreleasepool(|_| {
            let (raw_apps, icon_sources) = collect_apps(self_pid);
            let raw_windows = collect_windows();
            let mut apps = build_open_apps(raw_apps, raw_windows, self_pid);
            // Encode icons only for the surviving <= MAX_APPS entries (after filtering, merging, and capping).
            for app in &mut apps {
                let canonical = app.bundle_id.to_ascii_lowercase();
                if let Some((cache_key, ns_app)) = icon_sources.get(&canonical) {
                    app.icon_data_url = cached_icon(cache_key, || encode_app_icon(*ns_app));
                }
            }
            apps
        })
    }

    fn ns_string_to_rust(obj: *mut AnyObject) -> Option<String> {
        if obj.is_null() {
            return None;
        }
        // SAFETY: `obj` is a non-null NSString; `UTF8String` returns a NUL-terminated UTF-8 buffer
        // valid for the enclosing autoreleasepool.
        let ptr: *const c_char = unsafe { msg_send![obj, UTF8String] };
        if ptr.is_null() {
            return None;
        }
        // SAFETY: `ptr` is a non-null NUL-terminated C string from NSString.
        Some(
            unsafe { CStr::from_ptr(ptr) }
                .to_string_lossy()
                .into_owned(),
        )
    }

    fn collect_apps(self_pid: i32) -> (Vec<RawApp>, HashMap<String, (String, *mut AnyObject)>) {
        let mut out = Vec::new();
        let mut icon_sources: HashMap<String, (String, *mut AnyObject)> = HashMap::new();
        // SAFETY: NSWorkspace.sharedWorkspace.runningApplications is thread-safe and requires no TCC.
        let apps: *mut AnyObject = unsafe {
            let ws: *mut AnyObject = msg_send![class!(NSWorkspace), sharedWorkspace];
            if ws.is_null() {
                return (out, icon_sources);
            }
            msg_send![ws, runningApplications]
        };
        if apps.is_null() {
            return (out, icon_sources);
        }
        let count: usize = unsafe { msg_send![apps, count] };
        for i in 0..count {
            let app: *mut AnyObject = unsafe { msg_send![apps, objectAtIndex: i] };
            if app.is_null() {
                continue;
            }
            let terminated: Bool = unsafe { msg_send![app, isTerminated] };
            if terminated.as_bool() {
                continue;
            }
            let policy: isize = unsafe { msg_send![app, activationPolicy] };
            if policy != ACTIVATION_POLICY_REGULAR {
                continue;
            }
            let pid: i32 = unsafe { msg_send![app, processIdentifier] };
            let bundle_id =
                ns_string_to_rust(unsafe { msg_send![app, bundleIdentifier] }).unwrap_or_default();
            let name =
                ns_string_to_rust(unsafe { msg_send![app, localizedName] }).unwrap_or_default();
            if is_denied_app(&bundle_id, &name, pid, self_pid) {
                continue;
            }
            let is_active: Bool = unsafe { msg_send![app, isActive] };
            let canonical = if bundle_id.trim().is_empty() {
                format!("pid.{pid}")
            } else {
                bundle_id.trim().to_ascii_lowercase()
            };
            icon_sources.entry(canonical).or_insert_with(|| {
                let bundle_url: *mut AnyObject = unsafe { msg_send![app, bundleURL] };
                let bundle_path = if bundle_url.is_null() {
                    None
                } else {
                    ns_string_to_rust(unsafe { msg_send![bundle_url, path] })
                };
                let cache_key = if !bundle_id.trim().is_empty() {
                    bundle_id.trim().to_string()
                } else if let Some(path) = bundle_path {
                    path
                } else {
                    format!("pid:{pid}")
                };
                (cache_key, app)
            });
            out.push(RawApp {
                bundle_id,
                name,
                pid,
                is_active: is_active.as_bool(),
                icon_data_url: None,
            });
        }
        (out, icon_sources)
    }

    fn cached_icon(key: &str, load: impl FnOnce() -> Option<String>) -> Option<String> {
        {
            let guard = icon_cache()
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(hit) = guard.entries.get(key) {
                return Some(hit.clone());
            }
        }
        let encoded = load()?;
        let mut guard = icon_cache()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !guard.entries.contains_key(key) {
            while guard.entries.len() >= ICON_CACHE_MAX {
                if let Some(oldest) = guard.order.pop_front() {
                    guard.entries.remove(&oldest);
                } else {
                    break;
                }
            }
            guard.order.push_back(key.to_string());
        }
        guard.entries.insert(key.to_string(), encoded.clone());
        Some(encoded)
    }

    /// Renders `NSRunningApplication.icon` into a 32x32 PNG data URL via CoreGraphics + NSBitmapImageRep.
    fn encode_app_icon(app: *mut AnyObject) -> Option<String> {
        unsafe {
            let ns_image: *mut AnyObject = msg_send![app, icon];
            if ns_image.is_null() {
                return None;
            }
            let mut proposed = CGRect {
                origin: CGPoint { x: 0.0, y: 0.0 },
                size: CGSize {
                    width: ICON_SIDE as f64,
                    height: ICON_SIDE as f64,
                },
            };
            let src_cg: *const CGImage = msg_send![
                ns_image,
                CGImageForProposedRect: &mut proposed as *mut CGRect,
                context: ptr::null_mut::<AnyObject>(),
                hints: ptr::null_mut::<AnyObject>()
            ];
            if src_cg.is_null() {
                return None;
            }
            let space = CGColorSpaceCreateDeviceRGB();
            if space.is_null() {
                return None;
            }
            let ctx = CGBitmapContextCreate(
                ptr::null_mut(),
                ICON_SIDE,
                ICON_SIDE,
                8,
                ICON_SIDE * 4,
                space,
                CG_IMAGE_ALPHA_PREMULTIPLIED_LAST | CG_BITMAP_BYTE_ORDER_32_BIG,
            );
            CGColorSpaceRelease(space);
            if ctx.is_null() {
                return None;
            }
            CGContextSetInterpolationQuality(ctx, CG_INTERPOLATION_HIGH);
            let target = CGRect {
                origin: CGPoint { x: 0.0, y: 0.0 },
                size: CGSize {
                    width: ICON_SIDE as f64,
                    height: ICON_SIDE as f64,
                },
            };
            CGContextDrawImage(ctx, target, src_cg);
            let scaled = CGBitmapContextCreateImage(ctx);
            CGContextRelease(ctx);
            if scaled.is_null() {
                return None;
            }
            let png = cg_image_to_png(scaled);
            CGImageRelease(scaled);
            png.filter(|b| !b.is_empty()).map(|bytes| {
                format!(
                    "data:image/png;base64,{}",
                    base64::engine::general_purpose::STANDARD.encode(bytes)
                )
            })
        }
    }

    unsafe fn cg_image_to_png(image: *const CGImage) -> Option<Vec<u8>> {
        unsafe {
            let alloc: *mut AnyObject = msg_send![class!(NSBitmapImageRep), alloc];
            if alloc.is_null() {
                return None;
            }
            let rep: *mut AnyObject = msg_send![alloc, initWithCGImage: image];
            if rep.is_null() {
                return None;
            }
            let props: *mut AnyObject = msg_send![class!(NSDictionary), dictionary];
            let data: *mut AnyObject = msg_send![
                rep,
                representationUsingType: NS_BITMAP_FILE_TYPE_PNG,
                properties: props
            ];
            let out = if data.is_null() {
                None
            } else {
                let len: usize = msg_send![data, length];
                let bytes: *const c_void = msg_send![data, bytes];
                if bytes.is_null() || len == 0 {
                    None
                } else {
                    Some(std::slice::from_raw_parts(bytes.cast::<u8>(), len).to_vec())
                }
            };
            let _: () = msg_send![rep, release];
            out
        }
    }

    fn collect_windows() -> Vec<RawWindow> {
        let mut out = Vec::new();
        // SAFETY: `CGWindowListCopyWindowInfo` with OnScreenOnly | ExcludeDesktopElements requires
        // zero TCC and never prompts. Caller owns the returned CFArray and releases it below.
        let list = unsafe {
            CGWindowListCopyWindowInfo(
                WINDOW_LIST_OPTION_ON_SCREEN_ONLY | WINDOW_LIST_EXCLUDE_DESKTOP_ELEMENTS,
                NULL_WINDOW_ID,
            )
        };
        if list.is_null() {
            return out;
        }
        unsafe {
            let dict_ty = CFDictionaryGetTypeID();
            let count = CFArrayGetCount(list);
            for i in 0..count {
                let entry = CFArrayGetValueAtIndex(list, i);
                if entry.is_null() || CFGetTypeID(entry) != dict_ty {
                    continue;
                }
                let Some(owner_pid) = cf_dict_i32(entry, kCGWindowOwnerPID) else {
                    continue;
                };
                let layer = cf_dict_i32(entry, kCGWindowLayer).unwrap_or(-1);
                let window_id = cf_dict_i64(entry, kCGWindowNumber)
                    .and_then(|n| u64::try_from(n).ok())
                    .unwrap_or(0);
                let title = cf_dict_string(entry, kCGWindowName);
                out.push(RawWindow {
                    owner_pid,
                    window_id,
                    layer,
                    title,
                });
            }
            CFRelease(list);
        }
        out
    }

    unsafe fn cf_dict_i32(dict: *const c_void, key: *const c_void) -> Option<i32> {
        unsafe {
            let val = CFDictionaryGetValue(dict, key);
            if val.is_null() || CFGetTypeID(val) != CFNumberGetTypeID() {
                return None;
            }
            let mut out = 0i32;
            CFNumberGetValue(val, CF_NUMBER_SINT32_TYPE, (&mut out as *mut i32).cast())
                .then_some(out)
        }
    }

    unsafe fn cf_dict_i64(dict: *const c_void, key: *const c_void) -> Option<i64> {
        unsafe {
            let val = CFDictionaryGetValue(dict, key);
            if val.is_null() || CFGetTypeID(val) != CFNumberGetTypeID() {
                return None;
            }
            let mut out = 0i64;
            CFNumberGetValue(val, CF_NUMBER_SINT64_TYPE, (&mut out as *mut i64).cast())
                .then_some(out)
        }
    }

    unsafe fn cf_dict_string(dict: *const c_void, key: *const c_void) -> Option<String> {
        unsafe {
            let val = CFDictionaryGetValue(dict, key);
            if val.is_null() || CFGetTypeID(val) != CFStringGetTypeID() {
                return None;
            }
            let len = CFStringGetLength(val);
            if len <= 0 {
                return None;
            }
            let max = CFStringGetMaximumSizeForEncoding(len, CF_STRING_ENCODING_UTF8) + 1;
            if max <= 1 {
                return None;
            }
            let mut buf = vec![0u8; max as usize];
            if !CFStringGetCString(
                val,
                buf.as_mut_ptr().cast::<c_char>(),
                max,
                CF_STRING_ENCODING_UTF8,
            ) {
                return None;
            }
            CStr::from_ptr(buf.as_ptr().cast::<c_char>())
                .to_str()
                .ok()
                .map(str::to_owned)
        }
    }
}

#[cfg(test)]
#[path = "open_apps_tests.rs"]
mod tests;
