//! A device in a window of its own, as Apple's Simulator gives each device one: `#/float/<id>` (route.rs Float) is the
//! device's screen, frame and buttons without the hub around them, opened by the device toolbar's Detach window and the
//! More menus' Open in own window. Meanwhile the device's page in the hub's windows is a placeholder (phone::Floated)
//! that streams nothing.
//!
//! The hub's windows in this browser talk over a BroadcastChannel (same origin only), in messages `"<what> <device>"`: a
//! device's window says `here` when it loads and whenever a hub window asks `who` (every 2 s while it shows a
//! placeholder), `gone` when it closes; `dock` (either side's Reattach) sends the device back. A device window that
//! stops answering (closed before it loaded, its renderer gone) gives the page its screen back.
use crate::api::{self, Phone};
use crate::hub;
use crate::ui::toast_err;
use dioxus::prelude::*;
use std::cell::RefCell;
use std::collections::HashMap;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};

thread_local! {
    static CHAN: Option<web_sys::BroadcastChannel> = web_sys::BroadcastChannel::new("x86sim-float").ok();
    /// when each device's window last answered (ms); a new one has a few seconds to load
    static SEEN: RefCell<HashMap<String, f64>> = RefCell::new(HashMap::new());
    /// the device whose window this is (route.rs Float)
    static ME: RefCell<Option<String>> = const { RefCell::new(None) };
    /// the device whose next Reattach (placeholder) or Detach window (toolbar) takes the focus: the one just clicked
    /// went with the view it was in
    static FOCUS: RefCell<Option<String>> = const { RefCell::new(None) };
    /// the device windows this page opened: Reattach closes one still loading (it hears no `dock` yet)
    static OPENED: RefCell<HashMap<String, web_sys::Window>> = RefCell::new(HashMap::new());
}

fn post(what: &str, id: &str) {
    CHAN.with(|c| c.as_ref().map(|c| c.post_message(&JsValue::from_str(&format!("{what} {id}")))));
}

fn now() -> f64 {
    js_sys::Date::now()
}

/// A device floats or no longer does. Back from its window with the focus in its placeholder (phone::Floated): the
/// focus goes on to Detach window
fn set_floating(mut f: Signal<Vec<String>>, id: &str, on: bool) {
    if f.peek().iter().any(|x| x == id) != on {
        let held = api::window().document().and_then(|d| d.active_element()).and_then(|e| e.closest("[data-floated]").ok().flatten());
        if !on && held.is_some_and(|e| e.get_attribute("data-floated").as_deref() == Some(id)) {
            focus_next(id);
        }
        if on {
            f.write().push(id.to_string());
        } else {
            f.write().retain(|x| x != id);
        }
    }
}

/// The channel (Root, once): which devices float, as their windows say; a device's window answers and goes back
pub fn listen(floating: Signal<Vec<String>>) {
    let on = Closure::<dyn Fn(web_sys::MessageEvent)>::new(move |e: web_sys::MessageEvent| {
        let m = e.data().as_string().unwrap_or_default();
        let (what, id) = m.split_once(' ').unwrap_or((&m, ""));
        let me = ME.with(|m| m.borrow().clone());
        match what {
            "who" => me.into_iter().for_each(|me| post("here", &me)),
            "here" => {
                SEEN.with(|s| s.borrow_mut().insert(id.to_string(), now()));
                set_floating(floating, id, true);
            }
            "gone" => set_floating(floating, id, false),
            "dock" => {
                set_floating(floating, id, false);
                if me.as_deref() == Some(id) {
                    leave(id);
                }
            }
            _ => {}
        }
    });
    let gone = Closure::<dyn Fn()>::new(|| ME.with(|m| m.borrow().iter().for_each(|me| post("gone", me))));
    let _ = api::window().add_event_listener_with_callback("pagehide", gone.as_ref().unchecked_ref());
    CHAN.with(|c| c.as_ref().map(|c| c.set_onmessage(Some(on.as_ref().unchecked_ref()))));
    // for the page's lifetime
    on.forget();
    gone.forget();
    post("who", "");
    // while a placeholder shows: ask, and give the screen back to a window that stopped answering
    spawn(async move {
        loop {
            gloo_timers::future::TimeoutFuture::new(2000).await;
            let f = floating.peek().clone();
            if f.is_empty() {
                continue;
            }
            post("who", "");
            let late: Vec<String> = SEEN.with(|s| f.into_iter().filter(|id| s.borrow().get(id).is_none_or(|t| now() - t > 5000.0)).collect());
            late.iter().for_each(|id| set_floating(floating, id, false));
        }
    });
}

/// The hub window's name (Shell): a device's window brings back the window that opened it by it. One per tab, kept
/// over reloads
pub fn name_main() {
    let w = api::window();
    if !w.name().unwrap_or_default().starts_with("x86sim-hub-") {
        let _ = w.set_name(&format!("x86sim-hub-{:x}", (js_sys::Math::random() * 2f64.powi(52)) as u64));
    }
}

/// Whether this browser can give a device a window of its own: not on a phone or tablet, whose browser has no
/// windows beside each other
pub fn can_detach() -> bool {
    !api::window().match_media("(pointer: coarse)").ok().flatten().is_some_and(|m| m.matches())
}

/// Whether a device (by id or name) is in a window of its own now
pub fn floats(id: &str) -> bool {
    let h = hub();
    let id = h.phone(id).map(|p| p.id).unwrap_or(id.to_string());
    let on = h.floating.read().contains(&id);
    on
}

/// Takes the focus mark for this device (see FOCUS)
pub fn take_focus(id: &str) -> bool {
    FOCUS.with(|f| {
        let mine = f.borrow().as_deref() == Some(id);
        mine && f.borrow_mut().take().is_some()
    })
}

pub fn focus_next(id: &str) {
    FOCUS.with(|f| *f.borrow_mut() = Some(id.to_string()));
}

/// Opens (or shows again) a device's own window, sized for its screen (fit sets it exactly); this window's page for it
/// becomes a placeholder. False: the browser blocked it
pub fn pop_out(p: &Phone) -> bool {
    let (sw, sh) = match p.screen.as_slice() {
        [w, h, ..] if *w > 0.0 && *h > 0.0 => (*w, *h),
        _ => (1206.0, 2622.0),
    };
    // the screen in a box 820 high (upright) or 960 wide, the tools and a pair beside it, the header above
    let (bw, bh) = if sw < sh { (820.0 * sw / sh, 820.0) } else { (960.0, 960.0 * sh / sw) };
    let pair = if p.pair.as_ref().is_some_and(|x| x.peer.is_some()) { 240.0 } else { 0.0 };
    let features = format!("popup,width={},height={}", (bw + 160.0 + pair) as i32, (bh + 72.0) as i32);
    match api::window().open_with_url_and_target_and_features(&format!("#/float/{}", api::enc(&p.id)), &format!("x86sim-{}", p.id), &features) {
        Ok(Some(w)) => {
            OPENED.with(|o| o.borrow_mut().insert(p.id.clone(), w));
            SEEN.with(|s| s.borrow_mut().insert(p.id.clone(), now() + 5000.0));
            set_floating(hub().floating, &p.id, true);
            true
        }
        _ => {
            toast_err("The browser blocked the window · allow pop-ups for this page");
            false
        }
    }
}

/// Back into this window (the placeholder's Reattach): the device's window closes
pub fn dock(id: &str) {
    post("dock", id);
    OPENED.with(|o| o.borrow_mut().remove(id).map(|w| w.close()));
    set_floating(hub().floating, id, false);
}

/// Leaves the device's window: closed, or (a window a script can't close) the device's page
fn leave(id: &str) {
    let w = api::window();
    let _ = w.close();
    let _ = w.location().set_hash(&format!("/phone/{}", api::enc(id)));
}

/// Back into the hub's window (the device window's Reattach): the window that opened this one (or a new tab when it
/// is gone) comes to the front on the device's page, and this one closes. A device window opened by hand (not by
/// pop_out, which names it) becomes the device's page itself
pub fn reattach(id: &str) {
    post("dock", id);
    let w = api::window();
    let page = format!("/phone/{}", api::enc(id));
    if w.name().ok() != Some(format!("x86sim-{id}")) {
        let _ = w.location().set_hash(&page);
        return;
    }
    let main = w.opener().ok().filter(|o| !o.is_null()).and_then(|o| o.unchecked_into::<web_sys::Window>().name().ok()).filter(|n| n.starts_with("x86sim-hub-"));
    // an empty address only finds the window (a move to the page it shows would take its focus away)
    let Ok(Some(m)) = w.open_with_url_and_target("", main.as_deref().unwrap_or("_blank")) else { return leave(id) };
    let (l, loc) = (m.location(), w.location());
    if l.href().is_ok_and(|h| h == "about:blank") {
        let _ = l.set_href(&format!("{}{}{}#{page}", loc.origin().unwrap_or_default(), loc.pathname().unwrap_or_default(), loc.search().unwrap_or_default()));
    } else if l.hash().unwrap_or_default() != format!("#{page}") {
        let _ = l.set_hash(&page);
    }
    // after the focus has gone over (a Wayland desktop activates the other window with this one's surface)
    dioxus::dioxus_core::spawn_forever(async { gloo_timers::future::TimeoutFuture::new(300).await; let _ = api::window().close(); });
}

/// The device's own window (route.rs Float): says so to the hub's windows while it shows the device
pub fn use_window(id: String) {
    use_hook(|| {
        ME.with(|m| *m.borrow_mut() = Some(id.clone()));
        post("here", &id);
    });
    use_drop(move || {
        ME.with(|m| m.borrow_mut().take());
        post("gone", &id);
    });
}

/// A device's own window fitted to what its stage shows (the screen in its frame, the pair, the tools), keeping a
/// margin for the frame's ring
pub fn fit(stage: &web_sys::HtmlElement) {
    const MARGIN: f64 = 14.0;
    let (mut l, mut t, mut r, mut b) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    let mut k = stage.first_element_child();
    while let Some(e) = k {
        let rc = e.get_bounding_client_rect();
        // not sr-only text (a pixel)
        if rc.width() > 2.0 && rc.height() > 2.0 {
            (l, t, r, b) = (l.min(rc.left()), t.min(rc.top()), r.max(rc.right()), b.max(rc.bottom()));
        }
        k = e.next_element_sibling();
    }
    if r <= l || b <= t {
        return;
    }
    let dx = (r - l + 2.0 * MARGIN - stage.client_width() as f64).round() as i32;
    let dy = (b - t + 2.0 * MARGIN - stage.client_height() as f64).round() as i32;
    if dx.abs() > 4 || dy.abs() > 4 {
        let _ = api::window().resize_by(dx, dy);
    }
}
