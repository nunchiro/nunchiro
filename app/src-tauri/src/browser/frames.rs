//! The frames inside a browser view's page, as WebKit reports them, for the address the owner reads (`place.rs`). wry's
//! policy handler is told a URL but not which frame it is for, so this stands in front of it. The page is never asked.
use super::{control, place};
use objc2::{
    ffi, msg_send,
    runtime::{AnyClass, AnyObject, Bool, Imp, Sel},
    sel,
};
use objc2_foundation::NSString;
use std::sync::{
    OnceLock,
    atomic::{AtomicBool, Ordering},
};

/// Set when WebKit's frame reports could not be hooked: from then on no address is claimed to be known.
static BLIND: AtomicBool = AtomicBool::new(false);

pub(super) fn are_seen() -> bool {
    !BLIND.load(Ordering::Relaxed)
}

/// A policy method of the navigation delegate: (view, navigation action or response, decision handler).
type Policy = unsafe extern "C-unwind" fn(
    *mut AnyObject,
    Sel,
    *mut AnyObject,
    *mut AnyObject,
    *mut AnyObject,
);
/// wry's own policy methods, which still decide.
static ACTION: OnceLock<Policy> = OnceLock::new();
static RESPONSE: OnceLock<Policy> = OnceLock::new();

/// `WKNavigationTypeBackForward`.
const BACK_FORWARD: isize = 2;

/// `webView:decidePolicyForNavigationAction:decisionHandler:`: what the main frame is asked for.
unsafe extern "C-unwind" fn on_action(
    this: *mut AnyObject,
    sel: Sel,
    wk: *mut AnyObject,
    action: *mut AnyObject,
    decide: *mut AnyObject,
) {
    unsafe {
        let frame: *mut AnyObject = msg_send![action, targetFrame]; // null for a new window
        if !frame.is_null() {
            let main: Bool = msg_send![frame, isMainFrame];
            if main.as_bool() {
                let kind: isize = msg_send![action, navigationType];
                let back = kind == BACK_FORWARD;
                control::on_tab(wk as usize, |label| place::asked(label, back));
            }
        }
        if let Some(wry) = ACTION.get() {
            wry(this, sel, wk, action, decide);
        }
    }
}

/// `webView:decidePolicyForNavigationResponse:decisionHandler:`: a frame got its page, after every redirect. A frame the
/// navigation guard refused never comes here.
unsafe extern "C-unwind" fn on_response(
    this: *mut AnyObject,
    sel: Sel,
    wk: *mut AnyObject,
    response: *mut AnyObject,
    decide: *mut AnyObject,
) {
    unsafe {
        let main: Bool = msg_send![response, isForMainFrame];
        if !main.as_bool() {
            let answer: *mut AnyObject = msg_send![response, response];
            let url: *mut AnyObject = msg_send![answer, URL];
            let url = if url.is_null() {
                String::new()
            } else {
                let url: *mut NSString = msg_send![url, absoluteString];
                url.as_ref().map(|u| u.to_string()).unwrap_or_default()
            };
            control::on_tab(wk as usize, |label| place::framed(label, &url));
        }
        if let Some(wry) = RESPONSE.get() {
            wry(this, sel, wk, response, decide);
        }
    }
}

/// wry's policy handler is told a URL but not which frame it is for, so its two policy methods get ours in front. All
/// views share the delegate's class, so this happens once. When a later wry has no such method, `BLIND` says so.
/// # Safety
/// `wk` is a live WKWebView and this runs on the main thread.
pub(super) unsafe fn report(wk: *mut AnyObject) {
    unsafe fn front(
        class: *const AnyClass,
        sel: Sel,
        wry: &OnceLock<Policy>,
        ours: Policy,
    ) -> bool {
        unsafe {
            if wry.get().is_some() {
                return true;
            }
            let method = ffi::class_getInstanceMethod(class, sel).cast_mut();
            let Some(old) = ffi::method_getImplementation(method) else {
                return false;
            };
            let _ = wry.set(std::mem::transmute::<Imp, Policy>(old));
            ffi::method_setImplementation(method, std::mem::transmute::<Policy, Imp>(ours));
            true
        }
    }
    unsafe {
        let delegate: *mut AnyObject = msg_send![wk, navigationDelegate];
        let seen = !delegate.is_null() && {
            let class = ffi::object_getClass(delegate);
            front(
                class,
                sel!(webView:decidePolicyForNavigationAction:decisionHandler:),
                &ACTION,
                on_action,
            ) && front(
                class,
                sel!(webView:decidePolicyForNavigationResponse:decisionHandler:),
                &RESPONSE,
                on_response,
            )
        };
        if !seen {
            BLIND.store(true, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
#[path = "frames_tests.rs"]
mod tests;
