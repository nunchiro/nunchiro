//! Idle CPU with the window in front: WebKit fades a focused text field's caret at the display rate, and each frame
//! repaints, commits a layer tree and wakes the GPU process. That cost about 3% CPU with nobody typing. CSS cannot stop
//! it on this WebKit: it has no `caret-animation`, and a transparent caret, a separate compositing layer or `contain`
//! cost the same. The page asks to park after a quiet spell (web/src/chrome/idlePark.ts). Parking moves first responder
//! from the page view to its window, which keeps key status. This is the state of a window in the background: WebKit
//! stops the caret and keeps the focused element and its selection. The next input event (a key, a modifier, a click, a
//! scroll, a mouse move) gives first responder back before AppKit delivers the event. So the key still reaches the same
//! element through the input method (a Hangul syllable starts as usual), and no key is lost.

use tauri::{Runtime, Webview};

/// The page's ask: park now. Returns true when focus moved off the page view; ignored unless the page view holds
/// first responder in the key window of the active app, VoiceOver is off, no mouse button is down, and no input
/// method composition is open.
#[tauri::command]
pub async fn park_focus<R: Runtime>(webview: Webview<R>) -> Result<bool, String> {
    crate::cli_install::main_only(&webview)?;
    #[cfg(all(target_os = "macos", not(test)))]
    {
        let (tx, rx) = std::sync::mpsc::channel();
        // the mock runtime has no WKWebView behind its handle
        webview
            .with_webview(move |page| {
                let _ = tx.send(mac::park(page.inner(), page.ns_window()));
            })
            .map_err(|e| e.to_string())?;
        Ok(tauri::async_runtime::spawn_blocking(move || rx.recv())
            .await
            .ok()
            .and_then(Result::ok)
            .unwrap_or(false))
    }
    #[cfg(not(all(target_os = "macos", not(test))))]
    Ok(false)
}

/// Gives first responder back, if parked. Returns true when a parked state was cleared.
/// Main thread only (a window event); elsewhere it returns false.
pub fn unpark() -> bool {
    #[cfg(all(target_os = "macos", not(test)))]
    {
        mac::unpark()
    }
    #[cfg(not(all(target_os = "macos", not(test))))]
    {
        false
    }
}

#[cfg(all(target_os = "macos", not(test)))]
mod mac {
    use block2::RcBlock;
    use objc2::rc::{Retained, Weak};
    use objc2::runtime::{AnyObject, NSObjectProtocol};
    use objc2::{msg_send, sel};
    use objc2_app_kit::{
        NSApplication, NSEvent, NSEventMask, NSResponder, NSView, NSWindow, NSWorkspace,
    };
    use objc2_foundation::MainThreadMarker;
    use std::cell::RefCell;
    use std::ffi::c_void;
    use std::ptr::NonNull;

    struct Parked {
        window: Weak<NSWindow>,
        responder: Weak<NSResponder>,
    }

    thread_local! {
        static PARKED: RefCell<Option<Parked>> = const { RefCell::new(None) };
        // The local monitor, added at the first park and kept for the app's life.
        static MONITOR: RefCell<Option<Retained<AnyObject>>> = const { RefCell::new(None) };
    }

    /// Every event a person makes: any of them ends the park before AppKit dispatches it.
    fn input_mask() -> NSEventMask {
        NSEventMask::KeyDown
            | NSEventMask::FlagsChanged
            | NSEventMask::LeftMouseDown
            | NSEventMask::RightMouseDown
            | NSEventMask::OtherMouseDown
            | NSEventMask::LeftMouseDragged
            | NSEventMask::RightMouseDragged
            | NSEventMask::OtherMouseDragged
            | NSEventMask::MouseMoved
            | NSEventMask::ScrollWheel
            | NSEventMask::Magnify
            | NSEventMask::Rotate
            | NSEventMask::Swipe
            | NSEventMask::Gesture
    }

    pub fn park(page: *mut c_void, window: *mut c_void) -> bool {
        let Some(mtm) = MainThreadMarker::new() else {
            return false;
        };
        if page.is_null() || window.is_null() {
            return false;
        }
        // VoiceOver moves its cursor when first responder leaves the web view, so never park while it is on.
        if NSWorkspace::sharedWorkspace().isVoiceOverEnabled() {
            return false;
        }
        // SAFETY: Tauri hands out the live WKWebView and NSWindow of the main page, read here on the main thread.
        let (page, window) = unsafe { (&*(page as *const NSView), &*(window as *const NSWindow)) };
        // The page view, or a view inside it, holds the keyboard: that one gets it back.
        let Some(holder) = window.firstResponder().filter(|r| {
            r.downcast_ref::<NSView>()
                .is_some_and(|v| v.isDescendantOf(page))
        }) else {
            return false;
        };
        // SAFETY: `hasMarkedText` takes no argument and returns BOOL (NSTextInputClient); asked only when answered.
        let marked = page.respondsToSelector(sel!(hasMarkedText))
            && unsafe { msg_send![page, hasMarkedText] };
        if marked
            || !window.isKeyWindow()
            || !NSApplication::sharedApplication(mtm).isActive()
            || NSEvent::pressedMouseButtons() != 0
        {
            return false;
        }
        MONITOR.with(|m| {
            if m.borrow().is_some() {
                return;
            }
            let block = RcBlock::new(|event: NonNull<NSEvent>| -> *mut NSEvent {
                let _ = unpark();
                event.as_ptr()
            });
            // SAFETY: the handler returns the event it was given, a valid pointer.
            *m.borrow_mut() = unsafe {
                NSEvent::addLocalMonitorForEventsMatchingMask_handler(input_mask(), &block)
            };
        });
        PARKED.with(|p| {
            *p.borrow_mut() = Some(Parked {
                window: Weak::new(window),
                responder: Weak::from_retained(&holder),
            })
        });
        if !window.makeFirstResponder(None) {
            PARKED.with(|p| *p.borrow_mut() = None);
            return false;
        }
        true
    }

    pub fn unpark() -> bool {
        if MainThreadMarker::new().is_none() {
            return false;
        }
        let Some(parked) = PARKED.with(|p| p.borrow_mut().take()) else {
            return false;
        };
        let (Some(window), Some(responder)) = (parked.window.load(), parked.responder.load())
        else {
            return true;
        };
        // Only from the parked state: a view that took first responder since (a native control) keeps it.
        let still = window
            .firstResponder()
            .is_none_or(|r| std::ptr::eq(Retained::as_ptr(&r), Retained::as_ptr(&window).cast()));
        if still {
            window.makeFirstResponder(Some(&responder));
        }
        true
    }
}
