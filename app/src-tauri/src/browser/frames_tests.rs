use super::*;
use crate::browser::agent;
use objc2::{
    class,
    rc::{Retained, autoreleasepool},
    runtime::ClassBuilder,
};
use serde_json::{Value, json};
use std::sync::atomic::AtomicUsize;

fn shown(space: &str) -> Value {
    let mut state = json!({});
    place::add_to(&mut state, space);
    state["place"].take()
}

/// The hook on wry's policy methods, with stand-ins for the WebKit objects: a frame's answer and the main frame's Back
/// reach the tab's address, and wry still decides both.
#[test]
fn frame_reports_reach_the_tab_and_wry_still_decides() {
    type Obj = *mut AnyObject;
    static DELEGATE: AtomicUsize = AtomicUsize::new(0);
    static DECIDED: AtomicUsize = AtomicUsize::new(0);
    extern "C-unwind" fn delegate(_: Obj, _: Sel) -> Obj {
        DELEGATE.load(Ordering::Relaxed) as Obj
    }
    extern "C-unwind" fn decide(_: Obj, _: Sel, _: Obj, _: Obj, _: Obj) {
        DECIDED.fetch_add(1, Ordering::Relaxed);
    }
    extern "C-unwind" fn itself(this: Obj, _: Sel) -> Obj {
        this
    }
    extern "C-unwind" fn yes(_: Obj, _: Sel) -> Bool {
        Bool::YES
    }
    extern "C-unwind" fn no(_: Obj, _: Sel) -> Bool {
        Bool::NO
    }
    extern "C-unwind" fn back_forward(_: Obj, _: Sel) -> isize {
        2
    }
    extern "C-unwind" fn url(_: Obj, _: Sel) -> Obj {
        let at = NSString::from_str("https://evil.example/form");
        unsafe { msg_send![class!(NSURL), URLWithString: &*at] }
    }
    let new = |name: &std::ffi::CStr, add: &dyn Fn(&mut ClassBuilder)| -> Retained<AnyObject> {
        let mut class = ClassBuilder::new(name, class!(NSObject)).unwrap();
        add(&mut class);
        unsafe { msg_send![class.register(), new] }
    };
    autoreleasepool(|_| unsafe {
        let wry = new(c"NunchiroTestDelegate", &|c| {
            for sel in [
                sel!(webView:decidePolicyForNavigationAction:decisionHandler:),
                sel!(webView:decidePolicyForNavigationResponse:decisionHandler:),
            ] {
                c.add_method(sel, decide as extern "C-unwind" fn(_, _, _, _, _));
            }
        });
        let view = new(c"NunchiroTestView", &|c| {
            c.add_method(
                sel!(navigationDelegate),
                delegate as extern "C-unwind" fn(_, _) -> _,
            );
        });
        let action = new(c"NunchiroTestAction", &|c| {
            c.add_method(sel!(targetFrame), itself as extern "C-unwind" fn(_, _) -> _);
            c.add_method(sel!(isMainFrame), yes as extern "C-unwind" fn(_, _) -> _);
            c.add_method(
                sel!(navigationType),
                back_forward as extern "C-unwind" fn(_, _) -> _,
            );
        });
        let response = new(c"NunchiroTestResponse", &|c| {
            c.add_method(sel!(isForMainFrame), no as extern "C-unwind" fn(_, _) -> _);
            c.add_method(sel!(response), itself as extern "C-unwind" fn(_, _) -> _);
            c.add_method(sel!(URL), url as extern "C-unwind" fn(_, _) -> _);
        });
        DELEGATE.store(Retained::as_ptr(&wry) as usize, Ordering::Relaxed);
        let wk = Retained::as_ptr(&view) as Obj;
        let space = "t-frame-hook";
        let label = agent::current_label(space);
        control::views().push((wk as usize, space.into(), label.clone()));
        place::note(space, &label, "https://shop.example".into());
        control::held_by_owner(space);

        report(wk);
        report(wk); // every view asks; the methods are replaced once
        assert!(are_seen());
        let none = std::ptr::null_mut::<AnyObject>();
        let _: () = msg_send![&*wry, webView: wk, decidePolicyForNavigationResponse: &*response, decisionHandler: none];
        assert_eq!(shown(space)["state"], "frame_origin_mismatch");
        assert_eq!(shown(space)["site"]["domain"], "evil.example");
        assert_eq!(DECIDED.load(Ordering::Relaxed), 1);

        let _: () = msg_send![&*wry, webView: wk, decidePolicyForNavigationAction: &*action, decisionHandler: none];
        assert_eq!(DECIDED.load(Ordering::Relaxed), 2);
        place::note(space, &label, "https://shop.example".into());
        assert_eq!(
            shown(space)["state"],
            "frame_origin_mismatch",
            "Back to the page that had the frame"
        );
        control::unwatch(space);
    });
}
