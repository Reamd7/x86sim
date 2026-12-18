//! Views and controls: UIView's own keys, then each class's
use super::{gen_refuse, Val, G, R, YES};
use crate::dev::xmltree::El;

pub const CONTENT_MODES: [(&str, i64); 14] = [
    ("scaleToFill", 0),
    ("scaleAspectFit", 1),
    ("scaleAspectFill", 2),
    ("redraw", 3),
    ("center", 4),
    ("top", 5),
    ("bottom", 6),
    ("left", 7),
    ("right", 8),
    ("topLeft", 9),
    ("topRight", 10),
    ("bottomLeft", 11),
    ("bottomRight", 12),
    // very old documents' spelling
    ("TopLeft", 9),
];
const RESIZE: [(&str, i64); 6] = [("flexibleMinX", 1), ("widthSizable", 2), ("flexibleMaxX", 4), ("flexibleMinY", 8), ("heightSizable", 16), ("flexibleMaxY", 32)];
const TEXT_ALIGN: [(&str, i64); 5] = [("left", 0), ("center", 1), ("right", 2), ("justified", 3), ("natural", 4)];
const LINE_BREAK: [(&str, i64); 6] = [("wordWrap", 0), ("characterWrap", 1), ("clip", 2), ("headTruncation", 3), ("tailTruncation", 4), ("middleTruncation", 5)];
const H_ALIGN: [(&str, i64); 6] = [("center", 0), ("left", 1), ("right", 2), ("fill", 3), ("leading", 4), ("trailing", 5)];
const V_ALIGN: [(&str, i64); 4] = [("center", 0), ("top", 1), ("bottom", 2), ("fill", 3)];

pub fn lookup(t: &[(&str, i64)], k: &str) -> Option<i64> {
    t.iter().find(|(n, _)| *n == k).map(|(_, v)| *v)
}

impl<'a> G<'a> {
    pub fn enum_attr(&self, el: &'a El, attr: &str, t: &[(&str, i64)]) -> R<Option<i64>> {
        match self.a(el, attr) {
            None => Ok(None),
            Some(v) => match lookup(t, v) {
                Some(n) => Ok(Some(n)),
                None => gen_refuse!("{}: <{}> {attr}={v:?} isn't something x86Sim's ibtool compiles yet", self.path, el.tag),
            },
        }
    }

    /// An element's frame without taking it
    pub fn frame_of(&self, el: &El) -> Option<[f64; 4]> {
        let r = el.kids.iter().find(|k| k.tag == "rect" && k.get("key") == Some("frame"))?;
        let n = |k| r.get(k).and_then(crate::dev::py::float).unwrap_or(0.0);
        Some([n("x"), n("y"), n("width"), n("height")])
    }

    /// The frame of an element: (bounds size, center)
    pub fn frame(&self, el: &'a El) -> R<Option<[f64; 4]>> {
        let Some(r) = self.keyed(el, "rect", "frame") else { return Ok(None) };
        let n = |k| self.num(r, k).map(|v| v.unwrap_or(0.0));
        Ok(Some([n("x")?, n("y")?, n("width")?, n("height")?]))
    }
}

/// What a view class adds after UIView's keys
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    View,
    Label,
    Button,
    ImageView,
    Stack,
    Scroll,
    TextField,
    TextView,
    Switch,
    Slider,
    Segmented,
    Activity,
    Progress,
    PageControl,
    Stepper,
    Effect,
    Table,
    Collection,
    TableCell,
    CollectionCell,
    Reusable,
    NavBar,
    TabBar,
    ArScn,
    WebView,
    Container,
    CardView,
    Refresh,
    DatePicker,
    Picker,
}

fn kind_of(tag: &str) -> Option<(&'static str, Kind)> {
    Some(match tag {
        "view" => ("UIView", Kind::View),
        "label" => ("UILabel", Kind::Label),
        "button" => ("UIButton", Kind::Button),
        "imageView" => ("UIImageView", Kind::ImageView),
        "stackView" => ("UIStackView", Kind::Stack),
        "scrollView" => ("UIScrollView", Kind::Scroll),
        "textField" => ("UITextField", Kind::TextField),
        "textView" => ("UITextView", Kind::TextView),
        "switch" => ("UISwitch", Kind::Switch),
        "slider" => ("UISlider", Kind::Slider),
        "segmentedControl" => ("UISegmentedControl", Kind::Segmented),
        "activityIndicatorView" => ("UIActivityIndicatorView", Kind::Activity),
        "progressView" => ("UIProgressView", Kind::Progress),
        "pageControl" => ("UIPageControl", Kind::PageControl),
        "stepper" => ("UIStepper", Kind::Stepper),
        "visualEffectView" => ("UIVisualEffectView", Kind::Effect),
        "tableView" => ("UITableView", Kind::Table),
        "collectionView" => ("UICollectionView", Kind::Collection),
        "tableViewCell" => ("UITableViewCell", Kind::TableCell),
        "collectionViewCell" => ("UICollectionViewCell", Kind::CollectionCell),
        "collectionReusableView" => ("UICollectionReusableView", Kind::Reusable),
        "navigationBar" => ("UINavigationBar", Kind::NavBar),
        "tabBar" => ("UITabBar", Kind::TabBar),
        "arscnView" => ("ARSCNView", Kind::ArScn),
        "wkWebView" => ("WKWebView", Kind::WebView),
        "containerView" => ("UIView", Kind::Container),
        "tvCardView" => ("TVCardView", Kind::CardView),
        "refreshControl" => ("UIRefreshControl", Kind::Refresh),
        "datePicker" => ("UIDatePicker", Kind::DatePicker),
        "pickerView" => ("UIPickerView", Kind::Picker),
        _ => return None,
    })
}

/// A tap or long press gesture recognizer (a scene's extra object): its recognizer and the touch types it allows
fn gesture<'a>(g: &mut G<'a>, el: &'a El) -> R<usize> {
    g.take(el);
    let long = el.tag == "pongPressGestureRecognizer";
    let cls = if long { "UILongPressGestureRecognizer" } else { "UITapGestureRecognizer" };
    let o = g.obj(cls);
    if let Some(id) = el.get("id") {
        g.ids.insert(id.into(), o);
    }
    if g.yes(el, "delaysTouchesBegan") {
        g.flag(o, "UIGestureRecognizer.delaysTouchesBegan", true);
    }
    g.i(o, "UIGestureRecognizer.allowedTouchTypes", 15);
    g.flag(o, "UIGestureRecognizer.requiresExclusiveTouchType", true);
    let imp = g.obj("UITapRecognizer");
    g.r(o, &format!("{cls}._imp"), imp);
    if long {
        // a long press counts no taps; the movement Interface Builder writes is the default
        g.i(imp, "UITapRecognizer.numberOfTapsRequired", 0);
        match g.num(el, "allowableMovement")? {
            None | Some(10.0) => {}
            Some(v) => gen_refuse!("{}: a long press allowableMovement of {v} isn't something x86Sim's ibtool compiles yet", g.path),
        }
        if let Some(d) = g.num(el, "minimumPressDuration")? {
            g.f32(o, "UILongPressGestureRecognizer.minimumPressDuration", d);
        }
    }
    g.connections(el, o);
    // (the recognizer's own object is no entry of the nib's object list)
    g.tree.push((o, vec![]));
    Ok(o)
}

/// A <customObject> (a data source, a delegate, any object of the app's): an instance of its class, which UIKit makes
/// with -init. ibtool 27.3 archives it as a class swapper standing in for UICustomObject (UIKit's NSObject subclass
/// for these), a bare UICustomObject without a class
fn custom_object<'a>(g: &mut G<'a>, el: &'a El) -> usize {
    g.take(el);
    let swap = g.class_of(el, "UICustomObject");
    let o = g.obj(if swap.is_some() { "UIClassSwapper" } else { "UICustomObject" });
    if let Some(id) = el.get("id") {
        g.ids.insert(id.into(), o);
    }
    if let Some(c) = swap {
        g.s(o, "UIClassName", &c);
        g.s(o, "UIOriginalClassName", "UICustomObject");
    }
    g.connections(el, o);
    if el.find("userDefinedRuntimeAttributes").is_some() {
        g.kv.push((o, el));
    }
    g.tree.push((o, vec![]));
    o
}

/// A top-level object of a xib (or a storyboard scene's view)
pub fn object<'a>(g: &mut G<'a>, el: &'a El) -> R<usize> {
    match el.tag.as_str() {
        t if kind_of(t).is_some() => view(g, el, None),
        "tapGestureRecognizer" | "pongPressGestureRecognizer" => gesture(g, el),
        "customObject" => Ok(custom_object(g, el)),
        t => gen_refuse!("{}: <{t}> isn't an object x86Sim's ibtool compiles yet", g.path),
    }
}

/// A view and its subtree. `size` overrides the frame (a storyboard scene's root view takes the device's size).
pub fn view<'a>(g: &mut G<'a>, el: &'a El, size: Option<(f64, f64)>) -> R<usize> {
    let Some((base, kind)) = kind_of(&el.tag) else { gen_refuse!("{}: <{}> isn't a view x86Sim's ibtool compiles yet", g.path, el.tag) };
    view_as(g, el, base, kind, size)
}

/// A view archived as `base` (a cell's or an effect view's content view is its own private class)
pub fn view_as<'a>(g: &mut G<'a>, el: &'a El, base: &'static str, kind: Kind, size: Option<(f64, f64)>) -> R<usize> {
    g.take(el);
    g.a(el, "key");
    // a styled table cell's own labels are UITableViewLabels
    let cell_label = base == "UILabel" && el.get("id").is_some_and(|id| g.doc.iter().into_iter().any(|c| c.tag == "tableViewCell" && (c.get("textLabel") == Some(id) || c.get("detailTextLabel") == Some(id))));
    let base = if cell_label { "UITableViewLabel" } else { base };
    let swap = g.class_of(el, base);
    let o = g.obj(if swap.is_some() { "UIClassSwapper" } else { base });
    if let Some(id) = el.get("id") {
        g.ids.insert(id.into(), o);
    }
    if matches!(kind, Kind::TableCell | Kind::CollectionCell) {
        g.cells.push(o);
    }
    let mut children: Vec<usize> = vec![];
    // the frame (a cell without one: the table's default width and its row height)
    let mut fr = g.frame(el)?;
    if fr.is_none() && kind == Kind::TableCell {
        fr = Some([0.0, 0.0, 320.0, g.num(el, "rowHeight")?.unwrap_or(44.0)]);
    }
    // a wheels date picker takes the wheels' own size at the document's origin, whatever the document's size
    if kind == Kind::DatePicker && el.get("style") == Some("wheels") {
        if let Some(f) = fr.as_mut() {
            f[2] = 320.0;
            f[3] = 216.0;
        }
    }
    if let (Some((w, h)), Some(f)) = (size, fr.as_mut()) {
        f[2] = w;
        f[3] = h;
    }
    if let Some([x, y, w, h]) = fr {
        g.geom(o, "UIBounds", &[0.0, 0.0, w, h]);
        g.geom(o, "UICenter", &[x + w / 2.0, y + h / 2.0]);
    }
    // subviews (a cell's live in its content view, which comes first)
    let mut subs = vec![];
    let content = match kind {
        Kind::TableCell => Some(("tableViewCellContentView", "UITableViewCellContentView")),
        Kind::CollectionCell => Some(("collectionViewCellContentView", "UIView")),
        Kind::Effect => Some(("view", "_UIVisualEffectContentView")),
        Kind::CardView => Some(("tvCardContentView", "_TVCardContentView")),
        _ => None,
    };
    let mut content_obj = None;
    if kind == Kind::CollectionCell && !el.kids.iter().any(|k| k.get("key") == Some("contentView")) {
        // no content view in the document: a plain view the cell's size
        let c = g.obj("UIView");
        let [_, _, w, h] = fr.unwrap_or([0.0; 4]);
        g.geom(c, "UIBounds", &[0.0, 0.0, w, h]);
        g.geom(c, "UICenter", &[w / 2.0, h / 2.0]);
        g.flag(c, "UIDeepDrawRect", true);
        g.flag(c, "UIOpaque", true);
        g.flag(c, "UIAutoresizeSubviews", true);
        g.set(c, "UIViewSemanticContentAttribute", Val::I8(0));
        g.nil(c, "UIViewLargeContentStoredProperties");
        content_obj = Some(c);
        subs.push(c);
    }
    // a table cell with a list content configuration: a UIListContentView in its content view's place
    let list = if kind == Kind::TableCell { g.keyed(el, "listContentConfiguration", "contentConfiguration") } else { None };
    if let Some(conf) = list {
        let cv = el.kids.iter().find(|k| k.tag == "tableViewCellContentView" && k.get("key") == Some("contentView"));
        let Some(cv) = cv else { gen_refuse!("{}: a list content configuration without a content view", g.path) };
        let c = list_content_view(g, cv, conf, fr)?;
        content_obj = Some(c);
        subs.push(c);
    } else if let Some((tag, cls)) = content {
        let cv = el.kids.iter().find(|k| (k.tag == tag || k.tag == "view") && k.get("key") == Some("contentView"));
        if let Some(cv) = cv {
            g.a(cv, "tableViewCell");
            let mut cvsize = None;
            if kind == Kind::TableCell && g.frame_of(cv).is_none() {
                cvsize = fr.map(|f| (f[2], f[3] - 0.5));
            }
            // a collection cell's content view in the old <view key="contentView"> form: Interface Builder archives a
            // plain Auto Layout view pinned to the cell's edges, whatever the element says
            let old = kind == Kind::CollectionCell && cv.tag == "view";
            let c = if old {
                old_content_view(g, cv, el)?
            } else if kind == Kind::CardView {
                card_content(g, cv)?
            } else {
                view_as(g, cv, cls, Kind::View, cvsize)?
            };
            content_obj = Some(c);
            if kind != Kind::Effect {
                subs.push(c);
            }
        }
    }
    let mut table_hf = vec![];
    if kind == Kind::Table {
        for (key, nk) in [("tableHeaderView", "UITableHeaderView"), ("tableFooterView", "UITableFooterView")] {
            if let Some(hv) = el.kids.iter().find(|k| k.get("key") == Some(key)) {
                // at the table's origin; the table places it
                let v = view(g, hv, None)?;
                if let Some([_, _, w, h]) = g.frame_of(hv) {
                    g.b.set(v, "UICenter", super::super::geom(&[w / 2.0, h / 2.0]));
                }
                subs.push(v);
                table_hf.push((nk, v));
            }
        }
    }
    if let Some(sv) = g.kid(el, "subviews") {
        for s in &sv.kids {
            subs.push(view(g, s, None)?);
        }
    }
    for (k, v) in table_hf {
        g.r(o, k, v);
    }
    if kind == Kind::TableCell {
        // Apple synthesizes the separator: a 1 pt view at the cell bottom
        let [_, _, w, h] = fr.unwrap_or([0.0, 0.0, 320.0, 44.0]);
        // (inset 8; a list content configuration's cell: by its text's 16)
        let inset = if list.is_some() { 16.0 } else { 8.0 };
        let sep = g.obj("_UITableViewCellSeparatorView");
        g.geom(sep, "UIBounds", &[0.0, 0.0, w - inset, 1.0]);
        g.geom(sep, "UICenter", &[inset + (w - inset) / 2.0, h - 0.5]);
        g.flag(sep, "UIDeepDrawRect", true);
        g.flag(sep, "UIOpaque", true);
        g.flag(sep, "UIAutoresizeSubviews", true);
        g.set(sep, "UIViewSemanticContentAttribute", Val::I8(0));
        g.nil(sep, "UIViewLargeContentStoredProperties");
        subs.push(sep);
    }
    // a scene root view's legacy top / bottom guides: hidden subviews after the real ones, three constraints each
    let mut legacy_cons = vec![];
    let mut legacy_guides = vec![];
    if size.is_some() || g.legacy.iter().any(|(_, o)| *o == 0) && el.get("key") == Some("view") {
        for i in 0..g.legacy.len() {
            let (gel, _) = g.legacy[i];
            let (gd, cons) = super::layout::legacy_guide(g, gel, o)?;
            g.legacy[i].1 = gd;
            subs.push(gd);
            legacy_guides.push(gd);
            legacy_cons.extend(cons);
        }
    }
    if !subs.is_empty() {
        let a = g.array("NSMutableArray", &subs);
        g.r(o, "UISubviews", a);
    }
    // Interface Builder's default backgrounds: a table view's opaque white (and a plain one's system background) is
    // UIKit's table background color, a collection or text view's opaque white the system background
    let bg = el.kids.iter().find(|k| k.tag == "color" && k.get("key") == Some("backgroundColor"));
    let white = bg.is_some_and(|c| c.get("white") == Some("1") && c.get("alpha") == Some("1") && !c.has("systemColor"));
    let system_bg = bg.is_some_and(|c| c.get("systemColor") == Some("systemBackgroundColor"));
    let plain = el.get("style").is_none_or(|s| s == "plain");
    let default = match kind {
        Kind::Table if white || plain && system_bg => Some("tableBackgroundColor"),
        Kind::Collection | Kind::TextView if white => Some("systemBackgroundColor"),
        _ => None,
    };
    match if let Some(name) = default { Some(g.system_as(bg.unwrap(), name)?) } else { g.color_key(el, "backgroundColor")? } {
        Some(c) => g.r(o, "UIBackgroundColor", c),
        None if kind == Kind::ArScn => {
            let c = g.system("whiteColor")?;
            g.r(o, "UIBackgroundColor", c);
        }
        // a grouped table without a color: the grouped background
        None if kind == Kind::Table && !plain => {
            let c = g.system("systemGroupedBackgroundColor")?;
            g.r(o, "UIBackgroundColor", c);
        }
        None => {}
    }
    view_flags(g, el, o, kind)?;
    // canvas-only: the simulated app context; an empty gesture recognizer list
    g.a(el, "simulatedAppContext");
    if let Some(gr) = el.kids.iter().find(|k| k.tag == "gestureRecognizers" && k.kids.is_empty()) {
        g.take(gr);
    }
    if let Some(c) = g.color_key(el, "tintColor")? {
        g.r(o, if kind == Kind::Segmented { "UISegmentedControlTintColor" } else { "UITintColor" }, c);
    }
    // constraints and layout guides (an old-form collection cell's went to its content view)
    let old_cell = g.old_cells.iter().any(|(c, _)| std::ptr::eq(*c, el));
    let (cons, guides) = if old_cell { (vec![], vec![]) } else { super::layout::view_constraints(g, el, o, &legacy_cons)? };
    // Interface Builder's order: layout guides, constraints, then subviews (a table cell and its content view, a visual
    // effect view's content view, an old-form collection cell: subviews before the constraints)
    let subs_first = matches!(el.tag.as_str(), "tableViewCell" | "tableViewCellContentView") || old_cell || base == "_UIVisualEffectContentView";
    let kids: Vec<usize> = subs.iter().copied().filter(|&x| !matches!(g.b.cls(x), "_UITableViewCellSeparatorView" | "UIListContentView") && !legacy_guides.contains(&x)).collect();
    children.extend(guides);
    if subs_first {
        children.extend(kids.iter().copied());
    }
    children.extend(cons);
    children.extend(legacy_guides.iter().copied());
    if let (Some(c), Kind::Effect) = (content_obj, kind) {
        children.push(c);
    }
    if !subs_first {
        children.extend(kids);
    }
    // an old-form cell's synthesized content view is no document object: its children stand in its place
    if old_cell {
        if let Some(c) = content_obj {
            let inner = g.tree.iter().find(|(o, _)| *o == c).map(|(_, k)| k.clone()).unwrap_or_default();
            // (its subviews before the constraints that pin them, as a table cell's)
            let (cons, rest): (Vec<usize>, Vec<usize>) = inner.into_iter().partition(|&x| g.b.cls(x) == "NSLayoutConstraint");
            let inner: Vec<usize> = rest.into_iter().chain(cons).collect();
            if let Some(i) = children.iter().position(|&x| x == c) {
                children.splice(i..=i, inner);
            }
        }
    }
    g.set(o, "UIViewSemanticContentAttribute", Val::I8(0));
    g.nil(o, "UIViewLargeContentStoredProperties");
    match kind {
        Kind::View | Kind::Container => {}
        Kind::Label => label(g, el, o)?,
        Kind::Button => button(g, el, o)?,
        Kind::ImageView => image_view(g, el, o)?,
        Kind::Stack => stack(g, el, o, &subs)?,
        Kind::Scroll => scroll(g, el, o)?,
        Kind::Switch => switch(g, el, o)?,
        Kind::Slider => slider(g, el, o)?,
        Kind::DatePicker => date_picker(g, el, o)?,
        Kind::Segmented => segmented(g, el, o)?,
        Kind::Activity => activity(g, el, o)?,
        Kind::Progress => progress(g, el, o)?,
        Kind::PageControl => page_control(g, el, o)?,
        Kind::Stepper => stepper(g, el, o)?,
        Kind::TextField => text_field(g, el, o)?,
        Kind::TextView => text_view(g, el, o)?,
        Kind::Table => table(g, el, o)?,
        Kind::Collection => collection(g, el, o)?,
        Kind::TableCell => table_cell(g, el, o, content_obj)?,
        Kind::CollectionCell | Kind::Reusable => collection_cell(g, el, o, content_obj, kind)?,
        Kind::Effect => effect(g, el, o, content_obj)?,
        Kind::WebView => web_view(g, el, o)?,
        Kind::ArScn => ar_scn(g, el, o)?,
        Kind::TabBar => tab_bar(g, el, o)?,
        Kind::CardView => {
            control(g, el, o)?;
            if let Some(c) = content_obj {
                g.r(o, "TVContentView", c);
            }
            g.s(o, "TVFocusSizeIncrease", "{-20, -20, -20, -20}");
        }
        Kind::Refresh => {
            control(g, el, o)?;
            g.i(o, "UIRefreshControlStyle", 2);
        }
        // a picker's rows come from its data source: Apple archives cell selection on
        Kind::Picker => g.flag(o, "UIAllowSelectingCells", true),
        _ => gen_refuse!("{}: <{}> isn't a view x86Sim's ibtool compiles yet", g.path, el.tag),
    }
    if let Some(c) = swap {
        g.s(o, "UIClassName", &c);
        g.s(o, "UIOriginalClassName", base);
    }
    g.connections(el, o);
    if el.find("accessibility").is_some() {
        g.access.push((o, el));
    }
    if el.find("userDefinedRuntimeAttributes").is_some() {
        g.kv.push((o, el));
    }
    for (_, c) in g.appearance_copies.iter().filter(|(v, _)| *v == o) {
        children.push(*c);
    }
    // a collection view's layout is an object of the nib too, its first
    if kind == Kind::Collection {
        if let Some(l) = g.b.objs[o].values.iter().find(|(k, _)| k == "UICollectionLayout").and_then(|(_, v)| if let Val::Ref(r) = v { Some(*r) } else { None }) {
            children.insert(0, l);
        }
    }
    g.tree.push((o, children));
    Ok(o)
}

/// UIView's own flags and values
fn view_flags<'a>(g: &mut G<'a>, el: &'a El, o: usize, kind: Kind) -> R<()> {
    g.flag(o, "UIDeepDrawRect", true);
    if !g.no(el, "opaque") {
        g.flag(o, "UIOpaque", true);
    }
    // a hidden activity indicator stays hidden only if it hides when stopped
    if g.yes(el, "hidden") && (kind != Kind::Activity || el.get("hidesWhenStopped") == Some("YES")) {
        g.flag(o, "UIHidden", true);
    }
    if g.yes(el, "multipleTouchEnabled") {
        g.flag(o, "UIMultipleTouchEnabled", true);
    }
    if g.no(el, "userInteractionEnabled") {
        g.flag(o, "UIUserInteractionDisabled", true);
    }
    if let Some(t) = g.int(el, "tag")? {
        g.i(o, "UITag", t);
    }
    if !g.no(el, "autoresizesSubviews") {
        g.flag(o, "UIAutoresizeSubviews", true);
    }
    let mask = match g.keyed(el, "autoresizingMask", "autoresizingMask") {
        Some(m) => {
            let mut v = 0;
            for (k, bit) in RESIZE {
                if g.yes(m, k) {
                    v |= bit;
                }
            }
            v
        }
        None => 36,
    };
    if mask != 0 {
        g.i(o, "UIAutoresizingMask", mask);
    }
    if let Some(cm) = g.enum_attr(el, "contentMode", &CONTENT_MODES)? {
        if cm != 0 {
            g.i(o, "UIContentMode", cm);
        }
    }
    // a text view that doesn't scroll doesn't keep its clipping
    if g.yes(el, "clipsSubviews") && !(kind == Kind::TextView && el.get("scrollEnabled") == Some("NO")) {
        g.flag(o, "UIClipsToBounds", true);
    }
    if g.no(el, "clearsContextBeforeDrawing") {
        g.flag(o, "UIClearsContextBeforeDrawing", false);
    }
    if let Some(a) = g.num(el, "alpha")? {
        g.f32(o, "UIAlpha", a);
    }
    // a fixed frame (Interface Builder's autoresizing layout) translates its mask whatever the attribute says
    // (a fixed frame, or a view Interface Builder gave an autoresizing mask of some flexibility, keeps translating it)
    let masked = el.kids.iter().any(|k| k.tag == "autoresizingMask" && k.get("key") == Some("autoresizingMask") && k.attrs.iter().any(|(n, v)| n != "key" && v == "YES"));
    // (a view no constraint names keeps translating too, unless a stack view arranges it: ibtool 27.3, Fields.storyboard)
    let id = el.get("id");
    let constrained = el.find("constraints").is_some_and(|c| !c.kids.is_empty())
        || g.doc.iter().into_iter().any(|c| match c.tag.as_str() {
            "constraint" => id.is_some() && (c.get("firstItem") == id || c.get("secondItem") == id),
            "stackView" => c.find("subviews").is_some_and(|sv| sv.kids.iter().any(|k| std::ptr::eq(k, el))),
            _ => false,
        });
    if g.no(el, "translatesAutoresizingMaskIntoConstraints") && el.get("fixedFrame") != Some("YES") && !masked && constrained {
        g.flag(o, "UIViewDoesNotTranslateAutoresizingMaskIntoConstraints", true);
    }
    let pri = |g: &G<'a>, h: &str, v: &str, d: f64| -> R<Option<String>> {
        let (hv, vv) = (g.num(el, h)?, g.num(el, v)?);
        let (hv, vv) = (hv.unwrap_or(d), vv.unwrap_or(d));
        if (hv, vv) == (d, d) {
            return Ok(None);
        }
        Ok(Some(format!("{{{}, {}}}", crate::dev::py::fmt_g(hv, 6), crate::dev::py::fmt_g(vv, 6))))
    };
    // Interface Builder's defaults per class: bars, sliders and segmented controls always archive theirs
    let (dh, always) = match kind {
        Kind::Switch | Kind::Activity | Kind::Progress | Kind::Stepper => (750.0, false),
        Kind::Segmented | Kind::Slider | Kind::TabBar | Kind::NavBar | Kind::Picker | Kind::PageControl => (250.0, true),
        _ => (250.0, false),
    };
    match pri(g, "horizontalHuggingPriority", "verticalHuggingPriority", dh)? {
        Some(s) => g.s(o, "UIViewContentHuggingPriority", &s),
        None if always => g.s(o, "UIViewContentHuggingPriority", "{250, 250}"),
        None => {}
    }
    if let Some(s) = pri(g, "horizontalCompressionResistancePriority", "verticalCompressionResistancePriority", 750.0)? {
        g.s(o, "UIViewContentCompressionResistancePriority", &s);
    }
    if let Some(m) = g.keyed(el, "edgeInsets", "layoutMargins") {
        let n = |k| g.num(m, k).map(|v| v.unwrap_or(0.0));
        let ins = [n("top")?, n("left")?, n("bottom")?, n("right")?];
        g.geom(o, "UIViewLayoutMargins", &ins);
    }
    if let Some(m) = g.keyed(el, "directionalEdgeInsets", "directionalLayoutMargins") {
        let n = |k| g.num(m, k).map(|v| v.unwrap_or(0.0));
        let ins = [n("top")?, n("leading")?, n("bottom")?, n("trailing")?];
        g.geom(o, "UIViewLayoutMargins", &ins);
        g.flag(o, "UIViewLayoutMarginsAreDirectional", true);
    }
    if g.yes(el, "preservesSuperviewLayoutMargins") {
        g.flag(o, "UIViewPreservesSuperviewMargins", true);
        g.i(o, "UIViewPreservesSpecificSuperviewMargins", 15);
    }
    if g.no(el, "insetsLayoutMarginsFromSafeArea") {
        g.i(o, "UIViewInsetsLayoutMarginsFromSafeArea", 0);
    }
    if g.yes(el, "layoutMarginsFollowReadableWidth") {
        g.flag(o, "UIViewLayoutMarginsFollowReadableWidth", true);
    }
    let _ = kind;
    Ok(())
}

/// An attributed label's text: a single run's attributes, which the label takes as its own font, color and alignment
struct Attributed {
    string: String,
    text: usize,
    font: Option<usize>,
    color: Option<usize>,
    align: Option<i64>,
}

fn attributed<'a>(g: &mut G<'a>, el: &'a El, line_break: i64) -> R<Attributed> {
    let Some(a) = g.keyed(el, "attributedString", "attributedText") else { gen_refuse!("{}: <label> usesAttributedText without an attributedString", g.path) };
    let frags = g.kids(a, "fragment");
    if frags.len() > 1 {
        gen_refuse!("{}: an attributed string of several runs isn't something x86Sim's ibtool compiles yet", g.path);
    }
    let text: String = frags.iter().map(|f| f.get("content").or(f.find("string").and_then(|s| s.text.as_deref())).unwrap_or("").to_string()).collect();
    let ms = g.obj("NSMutableString");
    g.set(ms, "NS.bytes", Val::Data(text.as_bytes().to_vec()));
    let at = g.obj("NSMutableAttributedString");
    g.r(at, "NSString", ms);
    let mut out = Attributed { string: text, text: at, font: None, color: None, align: None };
    if let Some(f) = frags.first() {
        g.a(f, "content");
        if let Some(attrs) = g.kid(f, "attributes") {
            let mut pairs = vec![];
            for k in &attrs.kids {
                g.take(k);
                let key = g.a(k, "key").unwrap_or("");
                let v = match (k.tag.as_str(), key) {
                    ("color", "NSColor") => {
                        let c = if k.get("catalog") == Some("System") {
                            g.skip(k, &["name", "catalog", "colorSpace"]);
                            match k.get("name") {
                                Some("textColor" | "labelColor" | "controlTextColor") => {
                                    let e: &'static El = Box::leak(Box::new(El { tag: "color".into(), attrs: vec![("red".into(), "0".into()), ("green".into(), "0".into()), ("blue".into(), "0".into()), ("alpha".into(), "1".into()), ("colorSpace".into(), "custom".into()), ("customColorSpace".into(), "sRGB".into())], ..Default::default() }));
                                    g.color(e)?
                                }
                                n => gen_refuse!("{}: the catalog color {n:?} isn't something x86Sim's ibtool compiles yet", g.path),
                            }
                        } else {
                            g.color(k)?
                        };
                        out.color = Some(c);
                        c
                    }
                    ("font", "NSFont") => {
                        let size = g.num(k, "size")?.unwrap_or(17.0);
                        let f = match g.a(k, "metaFont") {
                            Some("system") => g.default_font(size)?,
                            Some(m) => gen_refuse!("{}: the font {m:?} isn't something x86Sim's ibtool compiles yet", g.path),
                            None => match g.a(k, "name") {
                                Some(n) => {
                                    let e: &'static El = Box::leak(Box::new(El { tag: "fontDescription".into(), attrs: vec![("name".into(), n.into()), ("pointSize".into(), crate::dev::py::fmt_g(size, 6))], ..Default::default() }));
                                    g.font(e)?
                                }
                                None => g.default_font(size)?,
                            },
                        };
                        out.font = Some(f);
                        f
                    }
                    ("paragraphStyle", "NSParagraphStyle") => {
                        let p = g.obj("NSMutableParagraphStyle");
                        let al = g.enum_attr(k, "alignment", &[("left", 0), ("center", 1), ("right", 2), ("justified", 3), ("natural", 4)])?;
                        if let Some(al) = al.filter(|a| *a != 0) {
                            g.i(p, "NSAlignment", al);
                        }
                        out.align = al;
                        // the label's own line break mode is the paragraph's
                        g.a(k, "lineBreakMode");
                        g.i(p, "NSLineBreakMode", line_break);
                        if let Some(m) = g.num(k, "lineHeightMultiple")? {
                            if m != 0.0 {
                                g.f64(p, "NSLineHeightMultiple", m);
                            }
                        }
                        for (a, key) in [("lineSpacing", "NSLineSpacing"), ("paragraphSpacing", "NSParagraphSpacing"), ("minimumLineHeight", "NSMinLineHeight"), ("maximumLineHeight", "NSMaxLineHeight")] {
                            if let Some(v) = g.num(k, a)? {
                                if v != 0.0 {
                                    g.f64(p, key, v);
                                }
                            }
                        }
                        g.skip(k, &["baseWritingDirection", "tighteningFactorForTruncation"]);
                        g.nil(p, "NSTabStops");
                        g.set(p, "NSLineBreakStrategy", Val::I32(65535));
                        p
                    }
                    (t, k2) => gen_refuse!("{}: the text attribute <{t} key={k2:?}> isn't something x86Sim's ibtool compiles yet", g.path),
                };
                let ks = g.string(key);
                pairs.push((ks, v));
            }
            if !pairs.is_empty() {
                let d = g.dict("NSDictionary", &pairs);
                g.r(at, "NSAttributes", d);
            }
        }
    }
    Ok(out)
}

fn label<'a>(g: &mut G<'a>, el: &'a El, o: usize) -> R<()> {
    if g.yes(el, "usesAttributedText") {
        let lb = lookup(&LINE_BREAK, el.get("lineBreakMode").unwrap_or("tailTruncation")).unwrap_or(4);
        let at = attributed(g, el, lb)?;
        g.s(o, "UIText", &at.string);
        let f = match at.font {
            Some(f) => f,
            None => g.default_font(17.0)?,
        };
        g.r(o, "UIFont", f);
        if !g.no(el, "adjustsFontSizeToFit") {
            g.flag(o, "UIAdjustsFontSizeToFit", true);
        }
        let c = match at.color {
            Some(c) => c,
            None => g.system("labelColor")?,
        };
        g.r(o, "UITextColor", c);
        g.color_key(el, "highlightedColor")?;
        g.geom(o, "UIShadowOffset", &[0.0, -1.0]);
        if let Some(n) = g.int(el, "numberOfLines")? {
            if n != 1 {
                g.i(o, "UINumberOfLines", n);
            }
        }
        if let Some(m) = g.enum_attr(el, "lineBreakMode", &LINE_BREAK)? {
            if m != 4 {
                g.i(o, "UILineBreakMode", m);
            }
        }
        g.a(el, "baselineAdjustment");
        g.i(o, "UITextAlignment", at.align.unwrap_or(4));
        g.r(o, "UIAttributedText", at.text);
        g.flag(o, "UIDisableUpdateTextColorOnTraitCollectionChange", false);
        return Ok(());
    }
    let text = match g.keyed(el, "string", "text") {
        Some(t) => t.text.as_deref().unwrap_or(""),
        None => g.a(el, "text").unwrap_or(""),
    };
    let t = g.text(text, &format!("{}.text", el.get("id").unwrap_or("")));
    g.r(o, "UIText", t);
    if let Some(fd) = g.keyed(el, "fontDescription", "fontDescription") {
        let f = g.font(fd)?;
        g.r(o, "UIFont", f);
        // size-class fonts: an attribute trait storage, the document's font last
        let vars: Vec<&El> = el.kids.iter().filter(|k| k.tag == "variation").collect();
        if !vars.is_empty() {
            let mut recs = vec![];
            for v in vars {
                g.take(v);
                let tc = super::layout::trait_collection(g, g.a(v, "key").unwrap_or(""))?;
                let Some(vf) = g.keyed(v, "fontDescription", "fontDescription") else { gen_refuse!("{}: a label <variation> without a font isn't something x86Sim's ibtool compiles yet", g.path) };
                let vfo = g.font(vf)?;
                recs.push((tc, vfo));
            }
            let tc = super::layout::trait_collection(g, "default")?;
            recs.push((tc, f));
            g.storages.push(super::layout::Storage::Attr { obj: o, key: "font", recs });
        }
    }
    if g.yes(el, "adjustsFontForContentSizeCategory") {
        g.flag(o, "UIAdjustsFontForContentSizeCategory", true);
    }
    if !g.no(el, "adjustsFontSizeToFit") {
        g.flag(o, "UIAdjustsFontSizeToFit", true);
    }
    // an explicit text color stays when the trait collection changes; the default label color follows it
    let nil_color = el.kids.iter().any(|k| k.tag == "nil" && k.get("key") == Some("textColor"));
    let explicit = match g.color_key(el, "textColor")? {
        Some(c) => {
            g.r(o, "UITextColor", c);
            el.kids.iter().any(|k| k.tag == "color" && k.get("key") == Some("textColor") && k.get("systemColor") != Some("labelColor"))
        }
        None => {
            let c = g.system("labelColor")?;
            g.r(o, "UITextColor", c);
            !nil_color
        }
    };
    if let Some(c) = g.color_key(el, "highlightedColor")? {
        g.r(o, "UIHighlightedColor", c);
    }
    if let Some(c) = g.color_key(el, "shadowColor")? {
        g.r(o, "UIShadowColor", c);
    }
    g.geom(o, "UIShadowOffset", &[0.0, -1.0]);
    if let Some(n) = g.int(el, "numberOfLines")? {
        if n != 1 {
            g.i(o, "UINumberOfLines", n);
        }
    }
    if let Some(m) = g.enum_attr(el, "lineBreakMode", &LINE_BREAK)? {
        if m != 4 {
            g.i(o, "UILineBreakMode", m);
        }
    }
    // the minimum font size and scale factor: either one gives the other through the font's size
    let size = font_size(g, el);
    let (mf, ms) = (g.num(el, "minimumFontSize")?, g.num(el, "minimumScaleFactor")?);
    match if g.no(el, "adjustsFontSizeToFit") { (None, None) } else { (mf, ms) } {
        (Some(m), _) => {
            g.f32(o, "UIMinimumFontSize", m);
            g.f32(o, "UIMinimumScaleFactor", m / size);
        }
        (None, Some(s)) => {
            // in quarter points
            g.f32(o, "UIMinimumFontSize", (s * size * 4.0).round() / 4.0);
            g.f32(o, "UIMinimumScaleFactor", s);
        }
        _ => {}
    }
    if g.yes(el, "adjustsLetterSpacingToFitWidth") {
        g.flag(o, "UIAdjustsLetterSpacingToFit", true);
    }
    let ta = g.enum_attr(el, "textAlignment", &TEXT_ALIGN)?.unwrap_or(0);
    g.i(o, "UITextAlignment", ta);
    match g.a(el, "baselineAdjustment") {
        Some("alignBaselines") => {}
        // older documents leave it out: centers
        None | Some("alignCenters") => g.i(o, "UIBaselineAdjustment", 1),
        Some("none") => g.i(o, "UIBaselineAdjustment", 2),
        Some(v) => gen_refuse!("{}: <label> baselineAdjustment={v:?} isn't something x86Sim's ibtool compiles yet", g.path),
    }
    if g.yes(el, "enabled") || g.no(el, "enabled") {
        if g.no(el, "enabled") {
            g.flag(o, "UIDisabled", true);
        }
    }
    g.flag(o, "UIDisableUpdateTextColorOnTraitCollectionChange", explicit);
    Ok(())
}

/// The point size of an element's font (17 without one)
fn font_size(g: &G, el: &El) -> f64 {
    let Some(fd) = el.kids.iter().find(|k| k.tag == "fontDescription") else { return 17.0 };
    if let Some(st) = fd.get("style") {
        return super::color::text_style_size(st).unwrap_or(17.0);
    }
    let _ = g;
    fd.get("pointSize").and_then(crate::dev::py::float).unwrap_or(17.0)
}

fn control<'a>(g: &mut G<'a>, el: &'a El, o: usize) -> R<()> {
    if let Some(v) = g.enum_attr(el, "contentHorizontalAlignment", &H_ALIGN)? {
        if v != 0 {
            g.i(o, "UIContentHorizontalAlignment", v);
        }
    }
    if let Some(v) = g.enum_attr(el, "contentVerticalAlignment", &V_ALIGN)? {
        if v != 0 {
            g.i(o, "UIContentVerticalAlignment", v);
            g.i(o, "UIContentVerticalAlignment2", v);
        }
    }
    if g.no(el, "enabled") {
        g.flag(o, "UIDisabled", true);
    }
    if g.yes(el, "selected") {
        g.flag(o, "UISelected", true);
    }
    if g.yes(el, "highlighted") {
        g.flag(o, "UIHighlighted", true);
    }
    Ok(())
}

fn button<'a>(g: &mut G<'a>, el: &'a El, o: usize) -> R<()> {
    control(g, el, o)?;
    let bt = match g.a(el, "buttonType") {
        None | Some("custom") => 0,
        Some("system" | "roundedRect") => 1,
        Some("detailDisclosure") => 2,
        Some("infoLight") => 3,
        Some("infoDark") => 4,
        Some("contactAdd") => 5,
        Some("close") => 7,
        Some(v) => gen_refuse!("{}: <button> buttonType={v:?} isn't something x86Sim's ibtool compiles yet", g.path),
    };
    if bt != 0 {
        g.i(o, "UIButtonType", bt);
    }
    if let Some(m) = g.enum_attr(el, "lineBreakMode", &LINE_BREAK)? {
        if m != 5 {
            g.i(o, "UILineBreakMode", m);
        }
    }
    if g.yes(el, "pointerInteraction") {
        g.flag(o, "UIPointerInteractionEnabled", true);
    }
    if g.yes(el, "adjustsImageSizeForAccessibilityContentSizeCategory") {
        g.flag(o, "UIAdjustsImageSizeForAccessibilityContentSizeCategory", true);
    }
    for (key, nk) in [("contentEdgeInsets", "UIContentEdgeInsets"), ("titleEdgeInsets", "UITitleEdgeInsets"), ("imageEdgeInsets", "UIImageEdgeInsets")] {
        if let Some(i) = g.keyed(el, "inset", key) {
            let n = |k| g.num(i, k).map(|v| v.unwrap_or(0.0));
            let v = [n("minY")?, n("minX")?, n("maxY")?, n("maxX")?];
            if v != [0.0; 4] {
                g.geom(o, nk, &v);
            }
        }
    }
    if !g.no(el, "adjustsImageWhenHighlighted") {
        g.flag(o, "UIAdjustsImageWhenHighlighted", true);
    }
    if !g.no(el, "adjustsImageWhenDisabled") {
        g.flag(o, "UIAdjustsImageWhenDisabled", true);
    }
    let configured = el.kids.iter().any(|k| k.tag == "buttonConfiguration");
    match g.keyed(el, "fontDescription", "fontDescription") {
        Some(fd) => {
            let f = g.font(fd)?;
            g.r(o, "UIFont", f);
        }
        // a configured button or a close button has no font of its own
        None if configured || bt == 7 => {}
        None => {
            let f = g.default_font(if bt == 1 { 15.0 } else { 18.0 })?;
            g.r(o, "UIFont", f);
        }
    }
    let mut states = vec![];
    for st in g.kids(el, "state") {
        // a button configuration replaces the stateful content: Interface Builder's placeholder title only
        if configured {
            g.skip(st, &["key", "title", "image", "catalog"]);
            continue;
        }
        let key = g.a(st, "key").unwrap_or("normal");
        let n = match key {
            "normal" => 0,
            "highlighted" => 1,
            "disabled" => 2,
            "selected" => 4,
            _ => gen_refuse!("{}: <button> state {key:?} isn't something x86Sim's ibtool compiles yet", g.path),
        };
        let c = g.obj("UIButtonContent");
        if let Some(t) = g.a(st, "title") {
            let s = g.text(t, &format!("{}.{key}Title", el.get("id").unwrap_or("")));
            g.r(c, "UITitle", s);
        }
        if let Some(i) = g.image_attr(st, "image") {
            g.r(c, "UIImage", i);
        }
        if let Some(col) = g.color_key(st, "titleColor")? {
            g.r(c, "UITitleColor", col);
        }
        if let Some(sc) = g.keyed(st, "preferredSymbolConfiguration", "preferredSymbolConfiguration") {
            let cfg = symbol_configuration(g, sc)?;
            g.r(c, "UIImageSymbolConfiguration", cfg);
        }
        states.push((n, c));
    }
    // a button configuration replaces the stateful content
    if !states.is_empty() && !configured {
        let pairs: Vec<(usize, usize)> = states.iter().map(|&(n, c)| (g.number_i(n), c)).collect();
        let d = g.dict("NSMutableDictionary", &pairs);
        g.r(o, "UIButtonStatefulContent", d);
    }
    match g.keyed(el, "buttonConfiguration", "configuration") {
        Some(c) => {
            let cfg = button_configuration(g, c)?;
            g.r(o, "UIButtonConfiguration", cfg);
        }
        None => g.nil(o, "UIButtonConfiguration"),
    }
    Ok(())
}

/// A plain <buttonConfiguration>: a clear 17 pt-radius background, an image, no title
fn button_configuration<'a>(g: &mut G<'a>, el: &'a El) -> R<usize> {
    if g.a(el, "style").unwrap_or("plain") != "plain" {
        gen_refuse!("{}: a buttonConfiguration style other than plain isn't something x86Sim's ibtool compiles yet", g.path);
    }
    let cfg = g.obj("UIButtonConfiguration");
    g.i(cfg, "UIButtonConfigurationButtonStyle", 0);
    let clear = g.system("clearColor")?;
    let bg = background_configuration(g, 17.0, clear, Some(clear), (0, 0));
    g.r(cfg, "UIButtonConfigurationBackground", bg);
    for k in ["UIButtonConfigurationCornerStyle", "UIButtonConfigurationButtonSize", "UIButtonConfigurationMacIdiomStyle"] {
        g.i(cfg, k, 0);
    }
    g.nil(cfg, "UIButtonConfigurationBaseBackgroundColor");
    match g.color_key(el, "baseForegroundColor")? {
        Some(c) => g.r(cfg, "UIButtonConfigurationBaseForegroundColor", c),
        None => g.nil(cfg, "UIButtonConfigurationBaseForegroundColor"),
    }
    match g.image_attr(el, "image") {
        Some(i) => g.r(cfg, "UIButtonConfigurationImage", i),
        None => g.nil(cfg, "UIButtonConfigurationImage"),
    }
    g.nil(cfg, "UIButtonConfigurationPreferredSymbolConfigurationForImage");
    g.nil(cfg, "UIButtonConfigurationSymbolContentTransition");
    g.flag(cfg, "UIButtonConfigurationShowsActivityIndicator", false);
    let title = g.a(el, "title").unwrap_or("").to_string();
    let e = g.string("");
    for (k, txt) in [("UIButtonConfigurationTitle", title.as_str()), ("UIButtonConfigurationSubtitle", "")] {
        let t = g.obj("NSAttributedString");
        let s = if txt.is_empty() { e } else { g.string(txt) };
        g.r(t, "NSString", s);
        g.r(cfg, k, t);
    }
    g.i(cfg, "UIButtonConfigurationImagePlacement", 2);
    g.f32(cfg, "UIButtonConfigurationImagePadding", 0.0);
    g.f32(cfg, "UIButtonConfigurationTitlePadding", 1.0);
    g.i(cfg, "UIButtonConfigurationTitleAlignment", 0);
    Ok(cfg)
}

/// UIBackgroundConfiguration's keys: a table cell's (no stroke given: clear, customized) or a button's (the stroke
/// given: not customized, 1 pt)
pub fn background_configuration(g: &mut G, radius: f64, bg: usize, stroke: Option<usize>, styles: (i64, i64)) -> usize {
    let cell = stroke.is_none();
    let c = g.obj("UIBackgroundConfiguration");
    let yes = |g: &mut G, k: &str| g.flag(c, &format!("hasCustomized-{k}"), false);
    g.nil(c, "customView");
    yes(g, "customView");
    g.f64(c, "cornerRadius", radius);
    yes(g, "cornerRadius");
    g.i(c, "maskedCorners", 15);
    yes(g, "maskedCorners");
    g.r(c, "backgroundColor", bg);
    yes(g, "backgroundColor");
    g.i(c, "backgroundColorTransformerIdentifier", 0);
    yes(g, "backgroundColorTransformerIdentifier");
    g.nil(c, "visualEffect");
    yes(g, "visualEffect");
    g.nil(c, "visualEffectGroupName");
    yes(g, "visualEffectGroupName");
    g.i(c, "visualEffectblurClippingMode", 0);
    g.nil(c, "image");
    yes(g, "image");
    g.i(c, "imageContentMode", 0);
    yes(g, "imageContentMode");
    g.s(c, "backgroundInsets", "{0, 0, 0, 0}");
    yes(g, "backgroundInsets");
    g.i(c, "edgesAddingLayoutMarginsToBackgroundInsets", 0);
    yes(g, "edgesAddingLayoutMarginsToBackgroundInsets");
    let stroke = match stroke {
        Some(s) => s,
        None => g.system("clearColor").unwrap_or(bg),
    };
    g.r(c, "strokeColor", stroke);
    g.flag(c, "hasCustomized-strokeColor", !cell);
    g.i(c, "strokeColorTransformerIdentifier", 0);
    yes(g, "strokeColorTransformerIdentifier");
    g.f64(c, "strokeWidth", if cell { 0.0 } else { 1.0 });
    g.flag(c, "hasCustomized-strokeWidth", !cell);
    g.f64(c, "strokeOutset", 0.0);
    yes(g, "strokeOutset");
    g.i(c, "strokeLocation", 0);
    g.i(c, "defaultStyle", styles.0);
    g.i(c, "defaultStyle_v2", styles.1);
    c
}

fn image_view<'a>(g: &mut G<'a>, el: &'a El, o: usize) -> R<()> {
    if let Some(i) = g.image_attr(el, "image") {
        g.r(o, "UIImage", i);
    }
    if let Some(r) = g.keyed(el, "imageReference", "image") {
        let i = g.image_reference(r)?;
        g.r(o, "UIImage", i);
    }
    if let Some(i) = g.image_attr(el, "highlightedImage") {
        g.r(o, "UIHighlightedImage", i);
    }
    if g.yes(el, "adjustsImageSizeForAccessibilityContentSizeCategory") {
        g.flag(o, "UIAdjustsImageSizeForAccessibilityContentSizeCategory", true);
    }
    for (key, nk) in [("contentEdgeInsets", "UIContentEdgeInsets"), ("titleEdgeInsets", "UITitleEdgeInsets"), ("imageEdgeInsets", "UIImageEdgeInsets")] {
        if let Some(i) = g.keyed(el, "inset", key) {
            let n = |k| g.num(i, k).map(|v| v.unwrap_or(0.0));
            let v = [n("minY")?, n("minX")?, n("maxY")?, n("maxX")?];
            if v != [0.0; 4] {
                g.geom(o, nk, &v);
            }
        }
    }
    Ok(())
}

fn stack<'a>(g: &mut G<'a>, el: &'a El, o: usize, subs: &[usize]) -> R<()> {
    if !subs.is_empty() {
        let a = g.array("NSArray", subs);
        g.r(o, "UIStackViewArrangedSubviews", a);
    }
    let m = match g.keyed(el, "edgeInsets", "layoutMargins") {
        Some(_) => None,
        None => Some([0.0; 4]),
    };
    if let Some(m) = m {
        g.geom(o, "UIViewLayoutMargins", &m);
    }
    g.i(o, "UIStackViewAxis", if g.a(el, "axis") == Some("vertical") { 1 } else { 0 });
    let dist = match g.a(el, "distribution") {
        None | Some("fill") => 0,
        Some("fillEqually") => 1,
        Some("fillProportionally") => 2,
        Some("equalSpacing") => 3,
        Some("equalCentering") => 4,
        Some(v) => gen_refuse!("{}: <stackView> distribution={v:?} isn't something x86Sim's ibtool compiles yet", g.path),
    };
    g.i(o, "UIStackViewDistribution", dist);
    let al = match g.a(el, "alignment") {
        None | Some("fill") => 0,
        Some("top" | "leading") => 1,
        Some("firstBaseline") => 2,
        Some("center") => 3,
        Some("bottom" | "trailing") => 4,
        Some("lastBaseline") => 5,
        Some(v) => gen_refuse!("{}: <stackView> alignment={v:?} isn't something x86Sim's ibtool compiles yet", g.path),
    };
    g.i(o, "UIStackViewAlignment", al);
    let sp = g.num(el, "spacing")?.unwrap_or(0.0);
    g.f64(o, "UIStackViewSpacing", sp);
    g.flag(o, "UIStackViewBaselineRelative", g.yes(el, "baselineRelativeArrangement"));
    let margins = el.kids.iter().any(|k| k.tag == "edgeInsets" && k.get("key") == Some("layoutMargins"));
    g.flag(o, "UIStackViewLayoutMarginsRelative", g.yes(el, "layoutMarginsRelativeArrangement") || margins);
    Ok(())
}

pub fn scroll_keys<'a>(g: &mut G<'a>, el: &'a El, o: usize) -> R<()> {
    g.i(o, "UIScrollViewIndicatorInsetAdjustmentBehavior", 1);
    if let Some(m) = g.enum_attr(el, "keyboardDismissMode", &[("none", 0), ("onDrag", 1), ("interactive", 2)])? {
        if m != 0 {
            g.i(o, "UIKeyboardDismissMode", m);
        }
    }
    if g.no(el, "showsHorizontalScrollIndicator") {
        g.flag(o, "UIShowsHorizontalScrollIndicator", false);
    }
    // a table view doesn't archive its vertical indicator
    if g.no(el, "showsVerticalScrollIndicator") && el.tag != "tableView" {
        g.flag(o, "UIShowsVerticalScrollIndicator", false);
    }
    if !g.no(el, "bouncesZoom") {
        g.flag(o, "UIBouncesZoom", true);
    }
    if g.yes(el, "directionalLockEnabled") {
        g.flag(o, "UIDirectionalLockEnabled", true);
    }
    if g.yes(el, "pagingEnabled") {
        g.flag(o, "UIPagingEnabled", true);
    }
    if g.no(el, "scrollEnabled") {
        g.flag(o, "UIScrollDisabled", true);
    }
    if g.no(el, "bounces") {
        g.flag(o, "UIBounceEnabled", false);
    }
    if g.yes(el, "alwaysBounceVertical") {
        g.flag(o, "UIAlwaysBounceVertical", true);
    }
    if g.yes(el, "alwaysBounceHorizontal") {
        g.flag(o, "UIAlwaysBounceHorizontal", true);
    }
    if g.no(el, "canCancelContentTouches") {
        g.flag(o, "UICanCancelContentTouches", false);
    }
    if g.no(el, "delaysContentTouches") {
        g.flag(o, "UIDelaysContentTouches", false);
    }
    let adj = match g.a(el, "contentInsetAdjustmentBehavior") {
        None | Some("automatic") => 0,
        Some("scrollableAxes") => 1,
        Some("never") => 2,
        Some("always") => 3,
        Some(v) => gen_refuse!("{}: contentInsetAdjustmentBehavior={v:?} isn't something x86Sim's ibtool compiles yet", g.path),
    };
    g.i(o, "UIScrollViewContentInsetAdjustmentBehavior", adj);
    if let Some(v) = g.num(el, "minimumZoomScale")? {
        g.f32(o, "UIMinimumZoomScale", v);
    }
    if let Some(v) = g.num(el, "maximumZoomScale")? {
        g.f32(o, "UIMaximumZoomScale", v);
    }
    if let Some(s) = g.a(el, "indicatorStyle") {
        let v = match s {
            "black" => 1,
            "white" => 2,
            _ => 0,
        };
        g.i(o, "UIIndicatorStyle", v);
    }
    Ok(())
}

fn scroll<'a>(g: &mut G<'a>, el: &'a El, o: usize) -> R<()> {
    scroll_keys(g, el, o)
}

fn switch<'a>(g: &mut G<'a>, el: &'a El, o: usize) -> R<()> {
    control(g, el, o)?;
    // a switch sizes itself: its document frame comes back as a key-value pair
    if let Some(f) = g.frame_of(el) {
        g.frames.push((o, f));
    }
    g.flag(o, "UISwitchEnabled", true);
    g.flag(o, "UISwitchOn", g.yes(el, "on"));
    if let Some(c) = g.color_key(el, "onTintColor")? {
        g.r(o, "UISwitchOnTintColor", c);
    }
    Ok(())
}

/// A <datePicker> as ibtool 27.2 archives it (probed: each style, alignment and mode): the vertical alignment first, then
/// the horizontal one, where a compact picker's "center" is trailing (5); the style (wheels 1, compact 2, inline 3,
/// automatic none), the mode (time 0; dateAndTime is UIKit's default, none) and a minute interval other than 1.
/// A wheels picker is 320 x 216 at its document origin (view_as; ibtool 27.3, Paging.storyboard), known in the
/// dateAndTime mode only; the date, count-down and year-and-month modes archive more (a count-down duration, ...):
/// those are refused
fn date_picker<'a>(g: &mut G<'a>, el: &'a El, o: usize) -> R<()> {
    let style = match g.a(el, "style") {
        None | Some("automatic") => None,
        Some("wheels") if matches!(el.get("datePickerMode"), None | Some("dateAndTime")) => Some(1),
        Some("compact") => Some(2),
        Some("inline") => Some(3),
        Some(v) => gen_refuse!("{}: <datePicker> style={v:?} isn't something x86Sim's ibtool compiles yet", g.path),
    };
    let mode = match g.a(el, "datePickerMode") {
        None | Some("dateAndTime") => None,
        Some("time") => Some(0),
        Some(v) => gen_refuse!("{}: <datePicker> datePickerMode={v:?} isn't something x86Sim's ibtool compiles yet", g.path),
    };
    if let Some(v) = g.enum_attr(el, "contentVerticalAlignment", &V_ALIGN)? {
        if v != 0 {
            g.i(o, "UIContentVerticalAlignment", v);
            g.i(o, "UIContentVerticalAlignment2", v);
        }
    }
    let h = g.enum_attr(el, "contentHorizontalAlignment", &H_ALIGN)?.unwrap_or(0);
    let h = if h == 0 && style == Some(2) { 5 } else { h };
    if h != 0 {
        g.i(o, "UIContentHorizontalAlignment", h);
    }
    if g.no(el, "enabled") || g.yes(el, "selected") || g.yes(el, "highlighted") || el.get("date").is_some() || el.get("minimumDate").is_some() || el.get("maximumDate").is_some() || el.get("locale").is_some() {
        gen_refuse!("{}: a <datePicker> with a state, date or locale of its own isn't something x86Sim's ibtool compiles yet", g.path);
    }
    if let Some(s) = style {
        g.i(o, "UIPickerStyle", s);
    }
    if let Some(m) = mode {
        g.i(o, "UIDatePickerMode", m);
    }
    match g.num(el, "minuteInterval")? {
        None => {}
        Some(v) if v == 1.0 => {}
        Some(v) => g.i(o, "UIMinuteInterval", v as i64),
    }
    Ok(())
}

fn slider<'a>(g: &mut G<'a>, el: &'a El, o: usize) -> R<()> {
    control(g, el, o)?;
    let v = g.num(el, "value")?.unwrap_or(0.5);
    g.f32(o, "UIValue", v);
    // bounds other than UISlider's 0...1
    if let Some(v) = g.num(el, "minValue")?.filter(|v| *v != 0.0) {
        g.f32(o, "UIMinValue", v);
    }
    if let Some(v) = g.num(el, "maxValue")?.filter(|v| *v != 1.0) {
        g.f32(o, "UIMaxValue", v);
    }
    for (a, k) in [("minimumValueImage", "UIMinimumValueImage"), ("maximumValueImage", "UIMaximumValueImage")] {
        if let Some(im) = g.image_attr(el, a) {
            g.r(o, k, im);
        }
    }
    g.i(o, "UIBehavioralStyle", 0);
    Ok(())
}

fn segmented<'a>(g: &mut G<'a>, el: &'a El, o: usize) -> R<()> {
    control(g, el, o)?;
    g.flag(o, "UIPointerInteractionEnabled", true);
    if g.yes(el, "momentary") {
        g.flag(o, "UIMomentary", true);
    }
    // segments are Interface Builder's 32 pt tall whatever the control's frame
    let h = 32.0;
    g.a(el, "segmentControlStyle");
    let sel = g.int(el, "selectedSegmentIndex")?.unwrap_or(-1);
    g.i(o, "UISelectedSegmentIndex", sel);
    if g.yes(el, "apportionsSegmentWidthsByContent") {
        g.flag(o, "UIUseProportionalWidthSegments", true);
    }
    let mut segs = vec![];
    if let Some(ss) = g.kid(el, "segments") {
        for (i, s) in g.kids(ss, "segment").into_iter().enumerate() {
            let so = g.obj("UISegment");
            if let Some(t) = g.a(s, "title") {
                let st = g.text(t, &format!("{}.segmentTitles[{i}]", el.get("id").unwrap_or("")));
                g.r(so, "UISegmentInfo", st);
            }
            if let Some(im) = g.image_attr(s, "image") {
                g.r(so, "UISegmentInfo", im);
            }
            // a fixed width (0, Interface Builder's automatic, is none), as a float
            if let Some(w) = g.num(s, "width")?.filter(|w| *w > 0.0) {
                g.f32(so, "UISegmentWidth", w);
            }
            g.i(so, "UISegmentStyle", 5);
            // Apple's positions, whatever the count: the first none, the second 3, the rest 1
            match i {
                0 => {}
                1 => g.i(so, "UISegmentPosition", 3),
                _ => g.i(so, "UISegmentPosition", 1),
            }
            g.geom(so, "UIBounds", &[0.0, 0.0, 0.0, h]);
            g.geom(so, "UICenter", &[0.0, h / 2.0]);
            g.flag(so, "UIDeepDrawRect", true);
            g.flag(so, "UIAutoresizeSubviews", true);
            g.set(so, "UIViewSemanticContentAttribute", Val::I8(0));
            g.nil(so, "UIViewLargeContentStoredProperties");
            segs.push(so);
        }
    }
    let a = g.array("NSMutableArray", &segs);
    g.r(o, "UISegments", a);
    if let Some(c) = g.color_key(el, "selectedSegmentTintColor")? {
        g.r(o, "UISegmentedControlSelectedSegmentTintColor", c);
    }
    // the segments are the control's subviews too, in order but the selected one last (on top)
    let mut sub = segs.clone();
    if let Some(s) = usize::try_from(sel).ok().filter(|&s| s < sub.len()) {
        let x = sub.remove(s);
        sub.push(x);
    }
    let sv = g.array("NSMutableArray", &sub);
    g.r(o, "UISubviews", sv);
    Ok(())
}

fn activity<'a>(g: &mut G<'a>, el: &'a El, o: usize) -> R<()> {
    // (modern style, legacy style); the modern ones tint with the secondary label color by default. No style is
    // whiteLarge (the attribute's default); tvOS has its own two sizes (probed with Apple's ibtool 27.2)
    let (modern, legacy) = match (g.tv(), g.a(el, "style")) {
        (true, None | Some("whiteLarge" | "large")) => (20, 20),
        (true, Some("white" | "medium")) => (19, 19),
        (false, Some("medium")) => (100, 1),
        (false, Some("large")) => (101, 0),
        (false, Some("white")) => (1, 1),
        (false, None | Some("whiteLarge")) => (0, 0),
        (false, Some("gray")) => (2, 2),
        (_, Some(v)) => gen_refuse!("{}: <activityIndicatorView> style={v:?} isn't something x86Sim's ibtool compiles yet", g.path),
    };
    g.i(o, "UIActivityIndicatorViewStyle-Modern", modern);
    g.i(o, "UIActivityIndicatorViewStyle", legacy);
    if !g.yes(el, "hidesWhenStopped") {
        g.flag(o, "UIHidesWhenStopped", false);
    }
    if g.yes(el, "animating") {
        g.flag(o, "UIAnimating", true);
    }
    // an explicit color is the tint too, kept across trait changes
    match g.color_key(el, "color")? {
        Some(c) => {
            g.r(o, "UIColor", c);
            if !el.kids.iter().any(|k| k.tag == "color" && k.get("key") == Some("tintColor")) {
                g.r(o, "UITintColor", c);
            }
            g.flag(o, "UIDisableUpdateColorOnTraitCollectionChange", true);
            return Ok(());
        }
        None => g.nil(o, "UIColor"),
    }
    if modern >= 100 && !el.kids.iter().any(|k| k.tag == "color" && k.get("key") == Some("tintColor")) {
        let t = g.system("secondaryLabelColor")?;
        g.r(o, "UITintColor", t);
    }
    Ok(())
}

fn progress<'a>(g: &mut G<'a>, el: &'a El, o: usize) -> R<()> {
    if let Some(p) = g.num(el, "progress")? {
        g.f32(o, "UIProgress", p);
    }
    Ok(())
}

/// A <pageControl> as ibtool 27.3 archives it (tests/dev/fixtures/ibtool/gen/src/Paging.storyboard): UIControl's keys,
/// the page count and the current page (always, 0 too), the two flags when set, the indicator colors
fn page_control<'a>(g: &mut G<'a>, el: &'a El, o: usize) -> R<()> {
    control(g, el, o)?;
    if let Some(n) = g.int(el, "numberOfPages")?.filter(|n| *n != 0) {
        g.i(o, "UINumberOfPages", n);
    }
    let page = g.int(el, "currentPage")?.unwrap_or(0);
    g.i(o, "UICurrentPage", page);
    if g.yes(el, "hidesForSinglePage") {
        g.flag(o, "UIHideForSinglePage", true);
    }
    if g.yes(el, "defersCurrentPageDisplay") {
        g.flag(o, "UIDefersCurrentPageDisplay", true);
    }
    for (a, k) in [("pageIndicatorTintColor", "UIPageIndicatorTintColor"), ("currentPageIndicatorTintColor", "UICurrentPageIndicatorTintColor")] {
        if let Some(c) = g.color_key(el, a)? {
            g.r(o, k, c);
        }
    }
    Ok(())
}

/// A <stepper> as ibtool 27.3 archives it (tests/dev/fixtures/ibtool/gen/src/Steppers.storyboard): UIControl's keys, then
/// each value that isn't Interface Builder's default (0, 0 ... 100, a step of 1) as a double, and the flags that are
/// (continuous, autorepeat: NO; wraps: YES)
fn stepper<'a>(g: &mut G<'a>, el: &'a El, o: usize) -> R<()> {
    control(g, el, o)?;
    for (a, k, d) in [("value", "UIValue", 0.0), ("minimumValue", "UIMinimumValue", 0.0), ("maximumValue", "UIMaximumValue", 100.0), ("stepValue", "UIStepValue", 1.0)] {
        if let Some(v) = g.num(el, a)?.filter(|v| *v != d) {
            g.f64(o, k, v);
        }
    }
    for (a, k) in [("continuous", "UIContinuous"), ("autorepeat", "UIAutorepeat")] {
        if g.no(el, a) {
            g.flag(o, k, false);
        }
    }
    if g.yes(el, "wraps") {
        g.flag(o, "UIWraps", true);
    }
    Ok(())
}

fn text_field<'a>(g: &mut G<'a>, el: &'a El, o: usize) -> R<()> {
    control(g, el, o)?;
    if let Some(t) = g.a(el, "text") {
        g.s(o, "UIText", t);
    }
    if let Some(t) = g.a(el, "placeholder") {
        let s = g.text(t, &format!("{}.placeholder", el.get("id").unwrap_or("")));
        g.r(o, "UIPlaceholder", s);
    }
    if let Some(fd) = g.keyed(el, "fontDescription", "fontDescription") {
        let f = g.font(fd)?;
        g.r(o, "UIFont", f);
    }
    if g.yes(el, "adjustsFontForContentSizeCategory") {
        g.flag(o, "UIAdjustsFontForContentSizeCategory", true);
    }
    if !g.no(el, "adjustsFontSizeToFit") {
        g.flag(o, "UIAdjustsFontSizeToFit", true);
    }
    match g.color_key(el, "textColor")? {
        Some(c) => g.r(o, "UITextColor", c),
        None => {
            let c = g.system("labelColor")?;
            g.r(o, "UITextColor", c);
        }
    }
    let ta = g.enum_attr(el, "textAlignment", &TEXT_ALIGN)?.unwrap_or(0);
    g.i(o, "UITextAlignment", ta);
    let m = g.num(el, "minimumFontSize")?.unwrap_or(17.0);
    g.f32(o, "UIMinimumFontSize", m);
    g.geom(o, "UIClearButtonOffset", &[3.0, 1.0]);
    match g.a(el, "borderStyle") {
        None | Some("none") => {}
        Some("line") => g.i(o, "UIBorderStyle", 1),
        Some("bezel") => g.i(o, "UIBorderStyle", 2),
        Some("roundedRect") => g.i(o, "UIBorderStyle", 3),
        Some(v) => gen_refuse!("{}: <textField> borderStyle={v:?} isn't something x86Sim's ibtool compiles yet", g.path),
    }
    if g.yes(el, "clearsOnBeginEditing") {
        g.flag(o, "UIClearsOnBeginEditing", true);
    }
    if let Some(cm) = g.a(el, "clearButtonMode") {
        let v = match cm {
            "never" => 0,
            "whileEditing" => 1,
            "unlessEditing" => 2,
            "always" => 3,
            _ => gen_refuse!("{}: clearButtonMode={cm:?} isn't something x86Sim's ibtool compiles yet", g.path),
        };
        g.i(o, "UIClearButtonMode", v);
    }
    if let Some(t) = g.keyed(el, "textInputTraits", "textInputTraits") {
        text_traits(g, t, o)?;
    }
    g.flag(o, "UIDisableTextColorUpdateOnTraitCollectionChange", true);
    if el.get("borderStyle") == Some("roundedRect") {
        g.f64(o, "UIRoundedRectBackgroundCornerRadius", 0.0);
    }
    Ok(())
}

pub fn text_traits<'a>(g: &mut G<'a>, t: &'a El, o: usize) -> R<()> {
    let e = |g: &G<'a>, a: &str, tab: &[(&str, i64)]| g.enum_attr(t, a, tab);
    // sentences is the default
    if let Some(v) = e(g, "autocapitalizationType", &[("none", 0), ("words", 1), ("sentences", 2), ("allCharacters", 3)])?.filter(|v| *v != 2) {
        g.i(o, "UIAutocapitalizationType", v);
    }
    if let Some(v) = e(g, "autocorrectionType", &[("default", 0), ("no", 1), ("yes", 2)])? {
        g.i(o, "UIAutocorrectionType", v);
    }
    if let Some(v) = e(g, "spellCheckingType", &[("default", 0), ("no", 1), ("yes", 2)])? {
        g.i(o, "UISpellCheckingType", v);
    }
    for (a, k) in [("smartInsertDeleteType", "UITextSmartInsertDeleteType"), ("smartQuotesType", "UITextSmartQuotesType"), ("smartDashesType", "UITextSmartDashesType")] {
        if let Some(v) = e(g, a, &[("default", 0), ("no", 1), ("yes", 2)])? {
            g.i(o, k, v);
        }
    }
    if let Some(v) = e(g, "keyboardType", &[("default", 0), ("alphabet", 1), ("numbersAndPunctuation", 2), ("URL", 3), ("numberPad", 4), ("phonePad", 5), ("namePhonePad", 6), ("emailAddress", 7), ("decimalPad", 8), ("twitter", 9), ("webSearch", 10), ("asciiCapableNumberPad", 11)])? {
        g.i(o, "UIKeyboardType", v);
    }
    if let Some(v) = e(g, "returnKeyType", &[("default", 0), ("go", 1), ("google", 2), ("join", 3), ("next", 4), ("route", 5), ("search", 6), ("send", 7), ("yahoo", 8), ("done", 9), ("emergencyCall", 10), ("continue", 11)])? {
        g.i(o, "UIReturnKeyType", v);
    }
    if g.yes(t, "enablesReturnKeyAutomatically") {
        g.flag(o, "UIEnablesReturnKeyAutomatically", true);
    }
    if g.yes(t, "secureTextEntry") {
        g.flag(o, "UISecureTextEntry", true);
        // secure entry turns autocorrection and inline predictions off
        if !t.has("autocorrectionType") {
            g.i(o, "UIAutocorrectionType", 1);
        }
        g.i(o, "UITextInlinePredictionType", 1);
    }
    if let Some(v) = g.a(t, "textContentType") {
        g.s(o, "UITextContentType", v);
    }
    Ok(())
}

impl<'a> G<'a> {
    /// A system color standing for a document's color element
    pub fn system_as(&mut self, el: &'a El, name: &str) -> R<usize> {
        self.take(el);
        self.skip(el, &el.attrs.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>());
        self.system(name)
    }

    /// A system color by name, pooled
    pub fn system(&mut self, name: &str) -> R<usize> {
        let key = format!("sys|{name}");
        if let Some(&o) = self.colors.get(&key) {
            return Ok(o);
        }
        let el: &'static El = Box::leak(Box::new(El { tag: "color".into(), attrs: vec![("systemColor".into(), name.into())], ..Default::default() }));
        self.color(el)
    }
}

/// UINibAccessibilityConfigurationsKey's entries
pub fn accessibility(g: &mut G) -> R<Vec<usize>> {
    let mut out = vec![];
    for (o, el) in std::mem::take(&mut g.access) {
        let Some(acc) = el.kids.iter().find(|k| k.tag == "accessibility") else { continue };
        g.take(acc);
        g.a(acc, "key");
        let c = g.obj("UIRuntimeAccessibilityConfiguration");
        g.r(c, "UIAccessibileObject", o);
        if let Some(l) = g.a(acc, "label") {
            g.s(c, "UIAccessibilityLabel", l);
        }
        if let Some(h) = g.a(acc, "hint") {
            g.s(c, "UIAccessibilityHint", h);
        }
        if let Some(i) = g.a(acc, "identifier") {
            g.s(c, "UIAccessibilityIdentifier", i);
        }
        if let Some(t) = acc.kids.iter().find(|k| k.tag == "accessibilityTraits") {
            g.take(t);
            g.a(t, "key");
            const TRAITS: [(&str, i64); 17] = [
                ("none", 0),
                ("button", 1),
                ("link", 2),
                ("image", 4),
                ("selected", 8),
                ("playsSound", 16),
                ("keyboardKey", 32),
                ("staticText", 64),
                ("summaryElement", 128),
                ("notEnabled", 256),
                ("updatesFrequently", 512),
                ("searchField", 1024),
                ("startsMediaSession", 2048),
                ("adjustable", 4096),
                ("allowsDirectInteraction", 8192),
                ("causesPageTurn", 16384),
                ("header", 65536),
            ];
            let mut v = 0;
            for (n, bit) in TRAITS {
                if g.yes(t, n) {
                    v |= bit;
                }
            }
            let n = g.number_i(v);
            g.r(c, "UIAccessibilityTraits", n);
        }
        if let Some(b) = acc.kids.iter().find(|k| k.tag == "bool" && k.get("key") == Some("isElement")) {
            g.take(b);
            g.a(b, "key");
            let v = g.yes(b, "value");
            let n = g.number_i(v as i64);
            g.r(c, "UIIsAccessibilityElement", n);
        }
        out.push(c);
    }
    Ok(out)
}

/// UINibKeyValuePairsKey's entries: userDefinedRuntimeAttributes
pub fn runtime_attributes(g: &mut G) -> R<Vec<usize>> {
    let mut out = std::mem::take(&mut g.made_kv);
    for (o, [x, y, w, h]) in std::mem::take(&mut g.frames) {
        let v = g.obj("NSValue");
        g.i(v, "NS.special", 3);
        let f = |n: f64| crate::dev::py::fmt_g(n, 17);
        g.s(v, "NS.rectval", &format!("{{{{{}, {}}}, {{{}, {}}}}}", f(x), f(y), f(w), f(h)));
        let p = g.obj("UINibKeyValuePair");
        g.r(p, "UIObject", o);
        g.r(p, "UIValue", v);
        g.s(p, "UIKeyPath", "frame");
        out.push(p);
    }
    for (o, el) in std::mem::take(&mut g.kv) {
        let Some(u) = g.kid(el, "userDefinedRuntimeAttributes") else { continue };
        for a in g.kids(u, "userDefinedRuntimeAttribute") {
            let kp = g.a(a, "keyPath").unwrap_or("");
            let ty = g.a(a, "type").unwrap_or("");
            let v = match ty {
                "boolean" => {
                    let b = g.yes(a, "value");
                    g.number_i(b as i64)
                }
                "string" | "localizedString" => {
                    let s = g.a(a, "value").unwrap_or("");
                    g.string(s)
                }
                "number" => {
                    if let Some(i) = a.kids.iter().find(|k| k.tag == "integer") {
                        g.take(i);
                        g.a(i, "key");
                        let v = g.int(i, "value")?.unwrap_or(0);
                        g.number_i(v)
                    } else if let Some(r) = a.kids.iter().find(|k| k.tag == "real") {
                        g.take(r);
                        g.a(r, "key");
                        let v = g.num(r, "value")?.unwrap_or(0.0);
                        g.number_f(v)
                    } else {
                        gen_refuse!("{}: runtime attribute {kp} has no number", g.path)
                    }
                }
                "color" => {
                    let Some(c) = a.kids.iter().find(|k| k.tag == "color") else { gen_refuse!("{}: runtime attribute {kp} has no color", g.path) };
                    g.color(c)?
                }
                "image" => match g.image_attr(a, "value") {
                    Some(i) => i,
                    None => gen_refuse!("{}: runtime attribute {kp} has no image", g.path),
                },
                "point" | "size" | "rect" => {
                    let Some(p) = a.kids.iter().find(|k| matches!(k.tag.as_str(), "point" | "size" | "rect")) else { gen_refuse!("{}: runtime attribute {kp} has no value", g.path) };
                    g.take(p);
                    g.a(p, "key");
                    let n = |k| g.num(p, k).map(|v| v.unwrap_or(0.0));
                    let (x, y, w, h) = (n("x")?, n("y")?, n("width")?, n("height")?);
                    let v = g.obj("NSValue");
                    let f = |n: f64| crate::dev::py::fmt_g(n, 17);
                    match ty {
                        "point" => {
                            g.i(v, "NS.special", 1);
                            g.s(v, "NS.pointval", &format!("{{{}, {}}}", f(x), f(y)));
                        }
                        "size" => {
                            g.i(v, "NS.special", 2);
                            g.s(v, "NS.sizeval", &format!("{{{}, {}}}", f(w), f(h)));
                        }
                        _ => {
                            g.i(v, "NS.special", 3);
                            g.s(v, "NS.rectval", &format!("{{{{{}, {}}}, {{{}, {}}}}}", f(x), f(y), f(w), f(h)));
                        }
                    }
                    v
                }
                "nil" => {
                    let p = g.obj("UINibKeyValuePair");
                    g.r(p, "UIObject", o);
                    g.nil(p, "UIValue");
                    g.s(p, "UIKeyPath", kp);
                    out.push(p);
                    continue;
                }
                _ => gen_refuse!("{}: runtime attribute type {ty:?} isn't something x86Sim's ibtool compiles yet", g.path),
            };
            let p = g.obj("UINibKeyValuePair");
            g.r(p, "UIObject", o);
            g.r(p, "UIValue", v);
            g.s(p, "UIKeyPath", kp);
            out.push(p);
        }
    }
    let _ = YES;
    Ok(out)
}

const SEPARATOR: [(&str, i64); 3] = [("none", 0), ("default", 1), ("singleLineEtched", 2)];

fn table<'a>(g: &mut G<'a>, el: &'a El, o: usize) -> R<()> {
    scroll_keys(g, el, o)?;
    let style = match g.a(el, "style") {
        None | Some("plain") => 0,
        Some("grouped") => 1,
        Some("insetGrouped") => 2,
        Some(v) => gen_refuse!("{}: <tableView> style={v:?} isn't something x86Sim's ibtool compiles yet", g.path),
    };
    g.i(o, "UITableViewStyle", style);
    // (an inset grouped table is a grouped one to the older key)
    g.i(o, "UIStyle", style.min(1));
    let sep = g.enum_attr(el, "separatorStyle", &SEPARATOR)?.unwrap_or(1);
    match sep {
        0 => g.i(o, "UISeparatorStyleIOS9AndLater", 0),
        1 => {
            g.i(o, "UISeparatorStyle", 1);
            g.i(o, "UISeparatorStyleIOS5AndLater", 1);
        }
        _ => {
            g.i(o, "UISeparatorStyle", 2);
            g.i(o, "UISeparatorStyleIOS5AndLater", 2);
            g.i(o, "UISeparatorStyleIOS9AndLater", 2);
        }
    }
    g.flag(o, "UIPrefetchingEnabled", true);
    let n = |g: &G<'a>, k: &str, d: f64| g.num(el, k).map(|v| v.unwrap_or(d));
    let rh = n(g, "rowHeight", 44.0)?;
    g.f32(o, "UIRowHeight", rh);
    let sh = n(g, "sectionHeaderHeight", 28.0)?;
    g.f32(o, "UISectionHeaderHeight", sh);
    let sf = n(g, "sectionFooterHeight", 28.0)?;
    g.f32(o, "UISectionFooterHeight", sf);
    let er = n(g, "estimatedRowHeight", 0.0)?;
    g.f32(o, "UIEstimatedRowHeight", er);
    let eh = n(g, "estimatedSectionHeaderHeight", 0.0)?;
    g.f32(o, "UIEstimatedSectionHeaderHeight", eh);
    let ef = n(g, "estimatedSectionFooterHeight", 0.0)?;
    g.f32(o, "UIEstimatedSectionFooterHeight", ef);
    g.f64(o, "UIFillerRowHeight", 0.0);
    g.f64(o, "UISectionHeaderTopPadding", -1.0);
    if g.no(el, "allowsSelection") {
        g.flag(o, "UIAllowsSelection", false);
    }
    if g.yes(el, "allowsMultipleSelection") {
        g.flag(o, "UIAllowsMultipleSelection", true);
    }
    if g.yes(el, "allowsSelectionDuringEditing") {
        g.flag(o, "UIAllowsSelectionDuringEditing", true);
    }
    if g.yes(el, "allowsMultipleSelectionDuringEditing") {
        g.flag(o, "UIAllowsMultipleSelectionDuringEditing", true);
    }
    g.flag(o, "UIInsetsContentViewsToSafeArea", true);
    if let Some(c) = g.color_key(el, "separatorColor")? {
        g.r(o, "UISeparatorColor", c);
    }
    if let Some(i) = el.kids.iter().find(|k| k.tag == "inset" && k.get("key") == Some("separatorInset")) {
        g.take(i);
        g.a(i, "key");
        let n = |k| g.num(i, k).map(|v| v.unwrap_or(0.0));
        let v = [n("minY")?, n("minX")?, n("maxY")?, n("maxX")?];
        g.geom(o, "UISeparatorInset", &v);
    }
    g.i(o, "UISeparatorInsetReference", 0);
    if g.a(el, "dataMode") == Some("static") {
        static_sections(g, el)?;
    } else if let Some(s) = el.kids.iter().find(|k| k.tag == "sections" && k.kids.is_empty()) {
        // (a prototype table's empty section list)
        g.take(s);
    }
    if let Some(p) = g.kid(el, "prototypes") {
        let cells: Vec<&El> = p.kids.iter().collect();
        prototypes(g, o, &cells, "UITableViewCellPrototypeNibs", "UITableViewCellPrototypeNibExternalObjects")?;
    }
    Ok(())
}

/// A cell's <listContentConfiguration> (UIListContentConfiguration.cellConfiguration with a text, an image's symbol
/// scale and an image-to-text padding) in a UIListContentView the size of the cell, in place of the content view. Apple
/// archives the configuration's image as nil: only its symbol configuration remains.
fn list_content_view<'a>(g: &mut G<'a>, cv: &'a El, conf: &'a El, cell: Option<[f64; 4]>) -> R<usize> {
    g.take(cv);
    g.a(cv, "key");
    g.skip(cv, &["opaque", "clipsSubviews", "multipleTouchEnabled", "contentMode", "preservesSuperviewLayoutMargins", "tableViewCell"]);
    if let Some(m) = g.keyed(cv, "autoresizingMask", "autoresizingMask") {
        g.skip(m, &[]);
    }
    // (the cell's size: an accessory doesn't narrow it)
    g.frame(cv)?;
    let Some([_, _, w, h]) = cell else { gen_refuse!("{}: a list content configuration's cell without a frame", g.path) };
    let o = g.obj("UIListContentView");
    if let Some(id) = cv.get("id") {
        g.ids.insert(id.into(), o);
    }
    g.geom(o, "UIBounds", &[0.0, 0.0, w, h]);
    g.geom(o, "UICenter", &[w / 2.0, h / 2.0]);
    g.flag(o, "UIDeepDrawRect", true);
    g.flag(o, "UIOpaque", true);
    g.flag(o, "UIAutoresizeSubviews", true);
    g.geom(o, "UIViewLayoutMargins", &[11.0, 16.0, 11.0, 8.0]);
    g.flag(o, "UIViewPreservesSuperviewMargins", true);
    g.i(o, "UIViewPreservesSpecificSuperviewMargins", 10);
    g.flag(o, "UIViewLayoutMarginsAreDirectional", true);
    g.set(o, "UIViewSemanticContentAttribute", Val::I8(0));
    g.nil(o, "UIViewLargeContentStoredProperties");
    // the configuration
    let Some(pad) = g.num(conf, "imageToTextPadding")? else { gen_refuse!("{}: a list content configuration without an image-to-text padding isn't something x86Sim's ibtool compiles yet", g.path) };
    let Some(img) = g.keyed(conf, "imageReference", "image") else { gen_refuse!("{}: a list content configuration without an image isn't something x86Sim's ibtool compiles yet", g.path) };
    g.skip(img, &["image", "catalog"]);
    let scale = match g.a(img, "symbolScale") {
        Some("small") => 1,
        Some("medium") => 2,
        Some("large") => 3,
        v => gen_refuse!("{}: a list content image's symbol scale {v:?} isn't something x86Sim's ibtool compiles yet", g.path),
    };
    let clear = g.system("clearColor")?;
    let label = g.system("labelColor")?;
    let c = g.obj("UIListContentConfiguration");
    let ip = g.obj("UIListContentImageProperties");
    g.nil(ip, "image");
    let sc = g.obj("UIImageSymbolConfiguration");
    g.i(sc, "UISymbolScale", scale);
    g.s(sc, "UITextStyle", "UICTFontTextStyleBody");
    g.r(ip, "preferredSymbolConfiguration", sc);
    g.flag(ip, "hasCustomized-preferredSymbolConfiguration", false);
    g.nil(ip, "tintColor");
    for k in ["tintColor", "tintColorTransformerIdentifier", "cornerRadius", "reservedLayoutSize", "maximumSize", "accessibilityIgnoresInvertColors", "strokeColor", "strokeColorTransformerIdentifier", "strokeWidth"] {
        g.flag(ip, &format!("hasCustomized-{k}"), false);
    }
    g.i(ip, "tintColorTransformerIdentifier", 0);
    g.f64(ip, "cornerRadius", 0.0);
    g.geom(ip, "reservedLayoutSize", &[0.0, 0.0]);
    g.geom(ip, "maximumSize", &[0.0, 0.0]);
    g.flag(ip, "accessibilityIgnoresInvertColors", false);
    g.r(ip, "strokeColor", clear);
    g.i(ip, "strokeColorTransformerIdentifier", 0);
    g.f64(ip, "strokeWidth", 0.0);
    g.r(c, "imageProperties", ip);
    let text = g.a(conf, "text");
    for (key, style, t) in [("textProperties", "UICTFontTextStyleBody", text), ("secondaryTextProperties", "UICTFontTextStyleCaption1", None)] {
        let tp = g.obj("UIListContentTextProperties");
        match t {
            Some(t) => {
                let s = g.string(t);
                g.r(tp, "text", s);
            }
            None => g.nil(tp, "text"),
        }
        let f = g.resolved_style_font(style)?;
        g.r(tp, "font", f);
        g.r(tp, "color", label);
        for k in ["font", "color", "colorTransformerIdentifier", "alignment", "lineBreakMode", "numberOfLines", "adjustsFontSizeToFitWidth", "minimumScaleFactor", "allowsDefaultTighteningForTruncation", "adjustsFontForContentSizeCategory", "showsExpansionTextWhenTruncated", "transform", "marqueeWhenAncestorFocused"] {
            g.flag(tp, &format!("hasCustomized-{k}"), false);
        }
        g.i(tp, "colorTransformerIdentifier", 0);
        g.i(tp, "alignment", 0);
        g.i(tp, "lineBreakMode", 4);
        g.nil(tp, "attributedText");
        g.i(tp, "numberOfLines", 0);
        g.flag(tp, "adjustsFontSizeToFitWidth", false);
        g.f64(tp, "minimumScaleFactor", 0.0);
        g.flag(tp, "allowsDefaultTighteningForTruncation", false);
        g.flag(tp, "adjustsFontForContentSizeCategory", true);
        g.flag(tp, "showsExpansionTextWhenTruncated", true);
        g.i(tp, "transform", 0);
        g.flag(tp, "marqueeWhenAncestorFocused", false);
        g.r(c, key, tp);
    }
    g.i(c, "axesPreservingSuperviewLayoutMargins", 1);
    g.s(c, "directionalLayoutMargins", "{11, 16, 11, 8}");
    g.flag(c, "prefersSideBySideTextAndSecondaryText", false);
    g.f64(c, "imageToTextPadding", pad);
    g.f64(c, "textToSecondaryTextHorizontalPadding", 0.0);
    g.f64(c, "textToSecondaryTextVerticalPadding", 0.0);
    g.flag(c, "enforcesMinimumHeight", true);
    for (k, v) in [("axesPreservingSuperviewLayoutMargins", false), ("directionalLayoutMargins", false), ("prefersSideBySideTextAndSecondaryText", true), ("imageToTextPadding", true), ("textToSecondaryTextHorizontalPadding", true), ("textToSecondaryTextVerticalPadding", true), ("enforcesMinimumHeight", false)] {
        g.flag(c, &format!("hasCustomized-{k}"), v);
    }
    g.f64(c, "alpha", 1.0);
    g.i(c, "defaultStyle", 0);
    g.i(c, "defaultStyle_v2", 0);
    g.flag(c, "isSidebarStyle", false);
    g.r(o, "configuration", c);
    Ok(o)
}

/// A static table's sections: a UITableViewDataSource of sections of rows, each row a cell (the cells are no
/// subviews of the table). The view nib lists the sections, the cells, each cell's content view and views, then
/// their constraints.
fn static_sections<'a>(g: &mut G<'a>, el: &'a El) -> R<()> {
    let Some(secs) = g.kid(el, "sections") else { return Ok(()) };
    let ds = g.obj("UITableViewDataSource");
    let mut sections = vec![];
    let mut cells = vec![];
    for s in g.kids(secs, "tableViewSection") {
        let sec = g.obj("UITableViewSection");
        let id = s.get("id").unwrap_or("");
        g.a(s, "userLabel");
        if let Some(t) = g.a(s, "headerTitle") {
            let t = g.text(t, &format!("{id}.headerTitle"));
            g.r(sec, "UITableSectionHeaderTitle", t);
        }
        // (a title with line breaks is a <string> element)
        let footer = match g.keyed(s, "string", "footerTitle") {
            Some(e) => Some(e.text.as_deref().unwrap_or("")),
            None => g.a(s, "footerTitle"),
        };
        if let Some(t) = footer {
            let t = g.text(t, &format!("{id}.footerTitle"));
            g.r(sec, "UITableSectionFooterTitle", t);
        }
        let mut rows = vec![];
        if let Some(cs) = g.kid(s, "cells") {
            for c in g.kids(cs, "tableViewCell") {
                let cell = view(g, c, None)?;
                let row = g.obj("UITableViewRow");
                g.r(row, "UITableRowCell", cell);
                let h = g.num(c, "rowHeight")?.unwrap_or(-1.0);
                g.f32(row, "UITableRowHeight", h);
                rows.push(row);
                cells.push((c, cell));
            }
        }
        let r = g.array("NSArray", &rows);
        g.r(sec, "UITableSectionRows", r);
        sections.push(sec);
    }
    let a = g.array("NSArray", &sections);
    g.r(ds, "UITableSections", a);
    // the object list's order, under the data source
    let mut list = sections.clone();
    list.extend(cells.iter().map(|(_, c)| *c));
    let mut cons = vec![];
    for (el, c) in &cells {
        let mut sub: Vec<usize> = g.object_list(&[*c]).into_iter().skip(1).filter(|&o| g.b.cls(o) != "_UITableViewCellSeparatorView").collect();
        // a styled cell's labels: the detail label first
        let label = |k: &str| el.get(k).and_then(|id| g.ids.get(id)).copied();
        if let (Some(t), Some(d)) = (label("textLabel"), label("detailTextLabel")) {
            if let (Some(ti), Some(di)) = (sub.iter().position(|&o| o == t), sub.iter().position(|&o| o == d)) {
                if ti < di {
                    sub.remove(di);
                    sub.insert(ti, d);
                }
            }
        }
        let (c2, v): (Vec<usize>, Vec<usize>) = sub.into_iter().partition(|&o| g.b.cls(o).contains("Constraint"));
        list.extend(v);
        cons.extend(c2);
    }
    list.extend(cons);
    g.tree.push((ds, list));
    g.static_ds = Some(ds);
    Ok(())
}

/// Storyboard prototype cells: each its own nib ([files owner, first responder, upstream placeholders, cell]) embedded
/// by reuse identifier, with the objects outside the cell it connects to as external objects
fn prototypes<'a>(g: &mut G<'a>, o: usize, cells: &[&'a El], nibs_key: &str, ext_key: &str) -> R<()> {
    let keyed: Vec<(&'a El, String)> = cells.iter().map(|c| (*c, c.get("reuseIdentifier").unwrap_or("").to_string())).collect();
    prototypes_keyed(g, o, keyed, nibs_key, ext_key)
}

/// prototypes(), each nib by the key given (a collection's supplementary views: "<element kind>/<reuse identifier>")
fn prototypes_keyed<'a>(g: &mut G<'a>, o: usize, cells: Vec<(&'a El, String)>, nibs_key: &str, ext_key: &str) -> R<()> {
    let mut nibs = vec![];
    let mut exts = vec![];
    // by key, as Apple's dictionaries are
    let mut cells = cells;
    cells.sort_by(|a, b| a.1.cmp(&b.1));
    for (cell, key) in cells {
        let mut c = G::new(&g.ctx, &g.path, g.doc);
        c.constant_copies = 4;
        let root = c.obj("NSObject");
        debug_assert_eq!(root, 0);
        let fo = c.proxy("IBFilesOwner");
        let fr = c.proxy("IBFirstResponder");
        let mut top = vec![fo, fr];
        let cobj = view(&mut c, cell, None)?;
        // destinations outside the cell come through upstream placeholders
        let mut ups: Vec<(String, String)> = vec![];
        // (a segue's: the template, by the segue's id)
        let dests: Vec<String> = c.conns.iter().filter_map(|cn| match cn {
            super::Conn::Outlet { el, .. } | super::Conn::Action { el, .. } | super::Conn::Collection { el, .. } => el.get("destination").map(String::from),
            super::Conn::Segue { el, .. } => el.get("id").map(String::from),
            _ => None,
        }).collect();
        for d in dests {
            if !c.ids.contains_key(&d) {
                let name = format!("UpstreamPlaceholder-{}", ups.len() + 1);
                let p = c.proxy(&name);
                top.push(p);
                c.ids.insert(d.clone(), p);
                ups.push((name, d));
            }
        }
        top.push(cobj);
        c.resolve_items()?;
        // the cell's own outlets first, then its views' connections
        let (own, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut c.conns).into_iter().partition(|cn| matches!(cn, super::Conn::Outlet { src, .. } | super::Conn::Collection { src, .. } if *src == cobj));
        c.conns = own.into_iter().chain(rest).collect();
        let conns = c.resolve_connections()?;
        let objects = c.object_list(&top);
        let access = accessibility(&mut c)?;
        let kv = runtime_attributes(&mut c)?;
        let traits = super::layout::trait_storage(&mut c)?;
        c.root(&top, objects, conns, access, traits, kv)?;
        let bytes = c.finish_keep()?;
        g.absorb(&c);
        let k = g.string(&key);
        let nib = g.obj("UINib");
        g.flag(nib, "captureEnclosingNIBBundleOnDecode", true);
        let data = g.obj("NSData");
        g.set(data, "NS.bytes", Val::Data(bytes));
        g.r(nib, "archiveData", data);
        nibs.push((k, nib));
        let ext = g.dict("NSMutableDictionary", &[]);
        g.proto_ext.push((ext, ups));
        exts.push((k, ext));
    }
    let d = g.dict("NSMutableDictionary", &exts);
    g.r(o, ext_key, d);
    let d = g.dict("NSMutableDictionary", &nibs);
    g.r(o, nibs_key, d);
    Ok(())
}

const ACCESSORIES: [(&str, i64); 5] = [("none", 0), ("disclosureIndicator", 1), ("detailDisclosureButton", 2), ("checkmark", 3), ("detailButton", 4)];
const CELL_STYLES: [(&str, i64); 4] = [("IBUITableViewCellStyleDefault", 0), ("IBUITableViewCellStyleValue1", 1), ("IBUITableViewCellStyleValue2", 2), ("IBUITableViewCellStyleSubtitle", 3)];

fn table_cell<'a>(g: &mut G<'a>, el: &'a El, o: usize, content: Option<usize>) -> R<()> {
    let Some(cv) = content else { gen_refuse!("{}: <tableViewCell> without a content view", g.path) };
    if let Some(i) = g.keyed(el, "inset", "separatorInset") {
        let n = |k| g.num(i, k).map(|v| v.unwrap_or(0.0));
        let v = [n("minY")?, n("minX")?, n("maxY")?, n("maxX")?];
        g.geom(o, "UISeparatorInset", &v);
    }
    g.a(el, "rowHeight");
    // not archived
    g.a(el, "shouldIndentWhileEditing");
    if let Some(r) = g.a(el, "reuseIdentifier") {
        g.s(o, "UIReuseIdentifier", r);
    }
    if let Some(s) = g.enum_attr(el, "style", &CELL_STYLES)? {
        if s != 0 {
            g.i(o, "UITableViewCellStyle", s);
        }
    }
    if let Some(a) = g.enum_attr(el, "accessoryType", &ACCESSORIES)? {
        if a != 0 {
            g.i(o, "UIAccessoryType", a);
        }
    }
    match g.a(el, "selectionStyle") {
        // (Interface Builder writes no attribute for blue, its default; "default" is UIKit's)
        Some("default") => {}
        Some("none") => g.i(o, "UISelectionStyle", 0),
        None | Some("blue") => g.i(o, "UISelectionStyle", 1),
        Some("gray") => g.i(o, "UISelectionStyle", 2),
        Some(v) => gen_refuse!("{}: <tableViewCell> selectionStyle={v:?} isn't something x86Sim's ibtool compiles yet", g.path),
    }
    let iw = g.num(el, "indentationWidth")?.unwrap_or(10.0);
    g.f32(o, "UIIndentationWidth", iw);
    if let Some(l) = g.int(el, "indentationLevel")? {
        if l != 0 {
            g.i(o, "UIIndentationLevel", l);
        }
    }
    g.a(el, "hidesAccessoryWhenEditing");
    g.a(el, "showsReorderControl");
    g.a(el, "focusStyle");
    // a cell without a background color whose selection style isn't the default (or a prototype custom cell that is
    // no subclass, without a content configuration) gets the system background
    let own_bg = el.kids.iter().any(|k| k.tag == "color" && k.get("key") == Some("backgroundColor"));
    let list = g.b.cls(cv) == "UIListContentView";
    let id = el.get("id");
    let in_static = id.is_some() && g.doc.iter().into_iter().any(|s| s.tag == "tableViewSection" && s.iter().iter().any(|c| c.tag == "tableViewCell" && c.get("id") == id));
    if !own_bg && (el.get("selectionStyle") != Some("default") || !in_static && !list && !el.has("customClass") && !el.has("style")) {
        let [_, _, w, h] = g.frame_of(el).unwrap_or([0.0, 0.0, 320.0, g.num(el, "rowHeight")?.unwrap_or(44.0)]);
        let plain = g.system("tableCellPlainBackgroundColor")?;
        let v = g.obj("_UISystemBackgroundView");
        g.geom(v, "UIBounds", &[0.0, 0.0, w, h.ceil()]);
        g.geom(v, "UICenter", &[w / 2.0, h.ceil() / 2.0]);
        g.flag(v, "UIDeepDrawRect", true);
        g.flag(v, "UIOpaque", true);
        g.flag(v, "UIAutoresizeSubviews", true);
        g.set(v, "UIViewSemanticContentAttribute", Val::I8(0));
        g.nil(v, "UIViewLargeContentStoredProperties");
        let cfg = background_configuration(g, 0.0, plain, None, (1, 11));
        g.r(v, "configurationAPI", cfg);
        g.r(o, "UISystemBackgroundView", v);
        g.r(o, "UIBackgroundColor", plain);
        g.flag(o, "UIDidEncodeCompatibilityBackgroundColor", true);
    } else {
        if own_bg {
            g.flag(o, "UITableCellBackgroundColorSet", true);
        }
        g.nil(o, "UISystemBackgroundView");
    }
    if list {
        g.s(o, "UIContentConfigurationIdentifier", "UIListContentConfiguration");
        g.r(o, "UIContentConfigurationView", cv);
    } else {
        g.nil(o, "UIContentConfigurationView");
    }
    g.r(o, "UIContentView", cv);
    for (key, attr) in [("UITextLabel", "textLabel"), ("UIDetailTextLabel", "detailTextLabel"), ("UIImageView", "imageView")] {
        match g.a(el, attr).and_then(|id| g.ids.get(id).copied()) {
            Some(t) => g.r(o, key, t),
            None => g.nil(o, key),
        }
    }
    Ok(())
}

fn collection<'a>(g: &mut G<'a>, el: &'a El, o: usize) -> R<()> {
    scroll_keys(g, el, o)?;
    if let Some(c) = g.kid(el, "cells") {
        let cells: Vec<&El> = c.kids.iter().collect();
        if !cells.is_empty() {
            prototypes(g, o, &cells, "UICollectionViewCellNibDict", "UICollectionViewCellPrototypeNibExternalObjects")?;
        }
    }
    // section header and footer prototypes
    let mut sup = vec![];
    for (key, kind) in [("sectionHeaderView", "UICollectionElementKindSectionHeader"), ("sectionFooterView", "UICollectionElementKindSectionFooter")] {
        if let Some(v) = el.kids.iter().find(|k| k.tag == "collectionReusableView" && k.get("key") == Some(key)) {
            g.take(v);
            g.a(v, "key");
            sup.push((v, format!("{kind}/{}", v.get("reuseIdentifier").unwrap_or(""))));
        }
    }
    if !sup.is_empty() {
        prototypes_keyed(g, o, sup, "UICollectionViewSupplementaryViewNibDict", "UICollectionViewSupplementaryViewPrototypeNibExternalObjects")?;
    }
    if g.a(el, "dataMode") == Some("prototypes") {
        g.nil(o, "UIDelegate");
    }
    let layout = match el.kids.iter().find(|k| k.get("key") == Some("collectionViewLayout")) {
        Some(l) if l.tag == "collectionViewFlowLayout" => {
            g.take(l);
            g.a(l, "key");
            let swap = g.class_of(l, "UICollectionViewFlowLayout");
            let f = g.obj(if swap.is_some() { "UIClassSwapper" } else { "UICollectionViewFlowLayout" });
            // spacings other than the default 10
            for (a, k) in [("minimumInteritemSpacing", "UIInteritemSpacing"), ("minimumLineSpacing", "UILineSpacing")] {
                if let Some(v) = g.num(l, a)?.filter(|v| *v != 10.0) {
                    g.f32(f, k, v);
                }
            }
            if let Some(sz) = g.keyed(l, "size", "itemSize") {
                // (50 x 50 is the layout's default: not archived)
                let (w, h) = (g.num(sz, "width")?.unwrap_or(50.0), g.num(sz, "height")?.unwrap_or(50.0));
                if (w, h) != (50.0, 50.0) {
                    g.geom(f, "UIItemSize", &[w, h]);
                }
            }
            for (key, nk) in [("headerReferenceSize", "UIHeaderReferenceSize"), ("footerReferenceSize", "UIFooterReferenceSize"), ("estimatedItemSize", "UIEstimatedItemSize")] {
                if let Some(sz) = g.keyed(l, "size", key) {
                    let (w, h) = (g.num(sz, "width")?.unwrap_or(0.0), g.num(sz, "height")?.unwrap_or(0.0));
                    if (w, h) != (0.0, 0.0) {
                        g.geom(f, nk, &[w, h]);
                    }
                }
            }
            let ins = match g.keyed(l, "inset", "sectionInset") {
                Some(i) => {
                    let n = |k| g.num(i, k).map(|v| v.unwrap_or(0.0));
                    [n("minY")?, n("minX")?, n("maxY")?, n("maxX")?]
                }
                None => [0.0; 4],
            };
            if ins != [0.0; 4] {
                g.geom(f, "UISectionInset", &ins);
            }
            if g.a(l, "scrollDirection") == Some("horizontal") {
                g.i(f, "UIScrollDirection", 1);
            }
            // items that size themselves: a key-value pair sets estimatedItemSize to UICollectionViewFlowLayout-
            // AutomaticSize (the largest size)
            if g.yes(l, "automaticEstimatedItemSize") {
                let v = g.obj("NSValue");
                g.i(v, "NS.special", 2);
                let m = crate::dev::py::fmt_g(f64::MAX, 17);
                g.s(v, "NS.sizeval", &format!("{{{m}, {m}}}"));
                let p = g.obj("UINibKeyValuePair");
                g.r(p, "UIObject", f);
                g.r(p, "UIValue", v);
                g.s(p, "UIKeyPath", "estimatedItemSize");
                g.made_kv.push(p);
            }
            if let Some(c) = swap {
                g.s(f, "UIClassName", &c);
                g.s(f, "UIOriginalClassName", "UICollectionViewFlowLayout");
            }
            if let Some(id) = l.get("id") {
                g.ids.insert(id.into(), f);
            }
            f
        }
        Some(l) if l.tag == "collectionViewLayout" => {
            g.take(l);
            g.a(l, "key");
            let swap = g.class_of(l, "UICollectionViewLayout");
            let f = g.obj(if swap.is_some() { "UIClassSwapper" } else { "UICollectionViewLayout" });
            if let Some(c) = swap {
                g.s(f, "UIClassName", &c);
                g.s(f, "UIOriginalClassName", "UICollectionViewLayout");
            }
            if let Some(id) = l.get("id") {
                g.ids.insert(id.into(), f);
            }
            f
        }
        _ => gen_refuse!("{}: <collectionView> without a layout", g.path),
    };
    g.r(o, "UICollectionLayout", layout);
    g.flag(o, "UIAllowsUserInitiatedMultipleSelection", true);
    g.flag(o, "UICollectionViewPrefetchingEnabled", !g.no(el, "prefetchingEnabled"));
    Ok(())
}

/// An old-form cell's content view is pinned to the cell's edges by Auto Layout when the cell has constraints; without
/// any it is a plain view that keeps the cell's size by its (empty) autoresizing mask
fn pinned(cell: &El) -> bool {
    cell.find("constraints").is_some_and(|c| !c.kids.is_empty())
}

fn collection_cell<'a>(g: &mut G<'a>, el: &'a El, o: usize, content: Option<usize>, kind: Kind) -> R<()> {
    let old = g.old_cells.iter().position(|(c, _)| std::ptr::eq(*c, el)).map(|i| g.old_cells.remove(i).1);
    if let Some(cv) = old.filter(|_| pinned(el)) {
        let ident = g.string("UIIBSystemGenerated");
        let mut cons = vec![];
        for a in [5, 6, 3, 4] {
            let c = g.obj("NSLayoutConstraint");
            g.r(c, "NSFirstItem", o);
            g.i(c, "NSFirstAttributeV2", a);
            g.i(c, "NSFirstAttribute", a);
            g.r(c, "NSSecondItem", cv);
            g.i(c, "NSSecondAttributeV2", a);
            g.i(c, "NSSecondAttribute", a);
            g.set(c, "NSShouldBeArchived", YES);
            g.r(c, "NSLayoutIdentifier", ident);
            cons.push(c);
        }
        let existing = g.b.objs[o].values.iter().find(|(k, _)| k == "UIViewAutolayoutConstraints").map(|(_, v)| v.clone());
        match existing {
            Some(Val::Ref(arr)) => cons.iter().for_each(|&c| g.b.push(arr, c)),
            _ => {
                let a = g.array("NSMutableArray", &cons);
                g.r(o, "UIViewAutolayoutConstraints", a);
            }
        }
    }
    if let Some(r) = g.a(el, "reuseIdentifier") {
        g.s(o, "UIReuseIdentifier", r);
    }
    if kind == Kind::CollectionCell {
        g.nil(o, "UISystemBackgroundView");
        g.nil(o, "UIContentConfigurationView");
        if let Some(c) = content {
            g.r(o, "UIContentView", c);
        }
    }
    Ok(())
}

fn effect<'a>(g: &mut G<'a>, el: &'a El, o: usize, content: Option<usize>) -> R<()> {
    let Some(cv) = content else { gen_refuse!("{}: <visualEffectView> without a content view", g.path) };
    g.flag(o, "UIShouldNotAdaptToMaterials", true);
    g.flag(cv, "UIShouldNotAdaptToMaterials", true);
    let e = match g.kid(el, "blurEffect") {
        Some(b) => {
            let e = g.obj("UIBlurEffect");
            match g.a(b, "style") {
                Some("extraLight") => g.i(e, "UIBlurEffectStyle", 0),
                Some("light") => g.i(e, "UIBlurEffectStyle", 1),
                Some("dark") => g.i(e, "UIBlurEffectStyle", 2),
                Some("regular") => {
                    g.i(e, "UIBlurEffectAutomaticStyle", 4);
                    g.i(e, "UIBlurEffectStyle", 1);
                }
                Some("prominent") => {
                    g.i(e, "UIBlurEffectAutomaticStyle", 5);
                    g.i(e, "UIBlurEffectStyle", 1);
                }
                Some(v) => gen_refuse!("{}: blur style {v:?} isn't something x86Sim's ibtool compiles yet", g.path),
                None => gen_refuse!("{}: <blurEffect> without a style", g.path),
            }
            e
        }
        None => match g.kid(el, "vibrancyEffect") {
            // vibrancy over a blur: the blur's style, and a white tint on the content view
            Some(v) => {
                let Some(b) = g.kid(v, "blurEffect") else { gen_refuse!("{}: <vibrancyEffect> without a blur effect", g.path) };
                let e = g.obj("UIVibrancyEffect");
                match g.a(b, "style") {
                    Some("extraLight") => g.i(e, "UIVibrancyEffectBlurStyle", 0),
                    Some("light") => g.i(e, "UIVibrancyEffectBlurStyle", 1),
                    Some("dark") => g.i(e, "UIVibrancyEffectBlurStyle", 2),
                    v => gen_refuse!("{}: vibrancy blur style {v:?} isn't something x86Sim's ibtool compiles yet", g.path),
                }
                let white = g.system("whiteColor")?;
                g.r(cv, "UITintColor", white);
                e
            }
            None => gen_refuse!("{}: <visualEffectView> without a blur effect", g.path),
        },
    };
    g.r(o, "UIVisualEffectViewEffect", e);
    g.nil(o, "UIVisualEffectViewGroupName");
    g.r(o, "UIVisualEffectViewContentView", cv);
    Ok(())
}

fn web_view<'a>(g: &mut G<'a>, el: &'a El, o: usize) -> R<()> {
    let Some(c) = g.keyed(el, "wkWebViewConfiguration", "configuration") else { gen_refuse!("{}: <wkWebView> without a configuration", g.path) };
    let cfg = g.obj("WKWebViewConfiguration");
    let pp = g.obj("WKProcessPool");
    g.r(cfg, "processPool", pp);
    let prefs = g.obj("WKPreferences");
    if let Some(p) = g.keyed(c, "wkPreferences", "preferences") {
        let m = g.num(p, "minimumFontSize")?.unwrap_or(0.0);
        g.f64(prefs, "minimumFontSize", m);
        g.flag(prefs, "javaScriptCanOpenWindowsAutomatically", g.yes(p, "javaScriptCanOpenWindowsAutomatically"));
        g.flag(prefs, "javaScriptEnabled", !g.no(p, "javaScriptEnabled"));
    } else {
        g.f64(prefs, "minimumFontSize", 0.0);
        g.flag(prefs, "javaScriptCanOpenWindowsAutomatically", false);
        g.flag(prefs, "javaScriptEnabled", true);
    }
    g.flag(prefs, "textInteractionEnabled", true);
    g.flag(prefs, "shouldPrintBackgrounds", false);
    g.r(cfg, "preferences", prefs);
    let ucc = g.obj("WKUserContentController");
    g.r(cfg, "userContentController", ucc);
    let ds = g.obj("WKWebsiteDataStore");
    g.flag(ds, "isDefaultDataStore", true);
    g.r(cfg, "websiteDataStore", ds);
    g.flag(cfg, "suppressesIncrementalRendering", g.yes(c, "suppressesIncrementalRendering"));
    let ua = g.a(c, "applicationNameForUserAgent").unwrap_or("");
    g.s(cfg, "applicationNameForUserAgent", ua);
    g.flag(cfg, "allowsAirPlayForMediaPlayback", !g.no(c, "allowsAirPlayForMediaPlayback"));
    g.flag(cfg, "drawsBackground", true);
    let dd = match g.keyed(c, "dataDetectorTypes", "dataDetectorTypes") {
        Some(d) => {
            let mut v = 0;
            for (k, bit) in [("phoneNumber", 1), ("link", 2), ("address", 4), ("calendarEvent", 8), ("trackingNumber", 16), ("flightNumber", 32), ("lookupSuggestion", 64)] {
                if g.yes(d, k) {
                    v |= bit;
                }
            }
            g.a(d, "none");
            v
        }
        None => 0,
    };
    g.i(cfg, "dataDetectorTypes", dd);
    g.flag(cfg, "allowsInlineMediaPlayback", g.yes(c, "allowsInlineMediaPlayback"));
    g.flag(cfg, "allowsInlineMediaPlaybackAfterFullscreen", g.yes(c, "allowsInlineMediaPlaybackAfterFullscreen"));
    let media = match g.keyed(c, "audiovisualMediaTypes", "mediaTypesRequiringUserActionForPlayback") {
        Some(m) => !g.yes(m, "none"),
        None => true,
    };
    g.flag(cfg, "mediaTypesRequiringUserActionForPlayback", media);
    g.i(cfg, "selectionGranularity", 0);
    g.flag(cfg, "allowsPictureInPictureMediaPlayback", !g.no(c, "allowsPictureInPictureMediaPlayback"));
    g.flag(cfg, "ignoresViewportScaleLimits", g.yes(c, "ignoresViewportScaleLimits"));
    g.i(cfg, "dragLiftDelay", 0);
    g.flag(cfg, "textInteractionGesturesEnabled", true);
    g.flag(cfg, "longPressActionsEnabled", true);
    g.flag(cfg, "systemPreviewEnabled", false);
    g.flag(cfg, "shouldDecidePolicyBeforeLoadingQuickLookPreview", true);
    g.flag(cfg, "scrollToTextFragmentMarkingEnabled", true);
    g.flag(cfg, "multiRepresentationHEICInsertionEnabled", false);
    g.flag(cfg, "scrollToTextFragmentIndicatorEnabled", true);
    g.r(o, "configuration", cfg);
    g.flag(o, "allowsBackForwardNavigationGestures", g.yes(el, "allowsBackForwardNavigationGestures"));
    let ua = g.a(el, "customUserAgent").unwrap_or("");
    g.s(o, "customUserAgent", ua);
    g.flag(o, "allowsLinkPreview", !g.no(el, "allowsLinkPreview"));
    g.flag(o, "findInteractionEnabled", g.yes(el, "findInteractionEnabled"));
    Ok(())
}

fn ar_scn<'a>(g: &mut G<'a>, el: &'a El, o: usize) -> R<()> {
    let _ = el;
    // SCNView's archived state: Interface Builder's defaults for an ARSCNView
    g.flag(o, "loops", true);
    for k in ["playing", "autoenablesDefaultLighting", "jitteringEnabled", "temporalAntialiasingEnabled", "allowsCameraControl"] {
        g.flag(o, k, false);
    }
    g.nil(o, "backgroundColor");
    g.nil(o, "ibSceneName");
    g.flag(o, "ibWantsMultisampling", false);
    g.i(o, "ibPreferredRenderingAPI", 0);
    Ok(())
}

fn tab_bar<'a>(g: &mut G<'a>, el: &'a El, o: usize) -> R<()> {
    let mut items = vec![];
    if let Some(it) = g.kid(el, "items") {
        for i in g.kids(it, "tabBarItem") {
            items.push(super::controller::bar_item(g, i)?);
        }
    }
    let a = g.array("NSArray", &items);
    g.r(o, "UIItems", a);
    if let Some(c) = g.color_key(el, "barTintColor")? {
        g.r(o, "UIBarTintColor", c);
    }
    g.i(o, "UIBarTranslucence", if g.no(el, "translucent") { 2 } else { 1 });
    for (key, nk) in [("standardAppearance", "UITabBarStandardAppearance"), ("scrollEdgeAppearance", "UITabBarScrollEdgeAppearance"), ("compactAppearance", "UITabBarCompactAppearance")] {
        if let Some(ap) = g.keyed(el, "tabBarAppearance", key) {
            if !ap.kids.is_empty() {
                gen_refuse!("{}: a customized <tabBarAppearance> isn't something x86Sim's ibtool compiles yet", g.path);
            }
            // a default appearance: the phone idiom, the default background, three item layouts
            let a = g.obj("UITabBarAppearance");
            g.i(a, "Idiom", 1);
            g.i(a, "Background.Style", 1);
            for (i, k) in ["Stacked", "Inline", "CompactInline"].into_iter().enumerate() {
                let ia = g.obj("UITabBarItemAppearance");
                g.i(ia, "DefaultStyle", i as i64);
                g.r(a, k, ia);
            }
            g.r(o, nk, a);
            // the object list holds a copy of each appearance
            let copy = g.obj("UITabBarAppearance");
            g.i(copy, "Idiom", 1);
            g.i(copy, "Background.Style", 1);
            for (i, k) in ["Stacked", "Inline", "CompactInline"].into_iter().enumerate() {
                let ia = g.obj("UITabBarItemAppearance");
                g.i(ia, "DefaultStyle", i as i64);
                g.r(copy, k, ia);
            }
            g.appearance_copies.push((o, copy));
        }
    }
    Ok(())
}

/// An old-form collection cell content view: frame, subviews and constraints only, opaque, not translating its mask
fn old_content_view<'a>(g: &mut G<'a>, cv: &'a El, cell: &'a El) -> R<usize> {
    g.take(cv);
    g.skip(cv, &["key", "opaque", "clipsSubviews", "multipleTouchEnabled", "contentMode", "insetsLayoutMarginsFromSafeArea"]);
    // (pinned or not, the content view's mask is Interface Builder's, not the element's)
    if let Some(m) = g.keyed(cv, "autoresizingMask", "autoresizingMask") {
        g.skip(m, &RESIZE.map(|r| r.0));
    }
    let o = g.obj("UIView");
    if let Some(id) = cv.get("id") {
        g.ids.insert(id.into(), o);
    }
    if let Some([x, y, w, h]) = g.frame(cv)? {
        g.geom(o, "UIBounds", &[0.0, 0.0, w, h]);
        g.geom(o, "UICenter", &[x + w / 2.0, y + h / 2.0]);
    }
    let mut subs = vec![];
    if let Some(sv) = g.kid(cv, "subviews") {
        for s in &sv.kids {
            subs.push(view(g, s, None)?);
        }
    }
    if !subs.is_empty() {
        let a = g.array("NSMutableArray", &subs);
        g.r(o, "UISubviews", a);
    }
    if let Some(c) = g.color_key(cv, "backgroundColor")? {
        g.r(o, "UIBackgroundColor", c);
    }
    g.flag(o, "UIDeepDrawRect", true);
    g.flag(o, "UIOpaque", true);
    g.flag(o, "UIAutoresizeSubviews", true);
    if pinned(cell) {
        // the document's mask (none when it is empty)
        let mask = g.keyed(cv, "autoresizingMask", "autoresizingMask").map_or(36, |m| RESIZE.iter().filter(|(k, _)| g.yes(m, k)).fold(0, |v, (_, bit)| v | bit));
        if mask != 0 {
            g.i(o, "UIAutoresizingMask", mask);
        }
        g.flag(o, "UIViewDoesNotTranslateAutoresizingMaskIntoConstraints", true);
    }
    // the cell's own constraints and guides belong to the content view, which stands in for the cell in them
    if let Some(id) = cell.get("id") {
        g.alias.insert(id.into(), o);
    }
    let (mut cons, mut guides) = super::layout::view_constraints(g, cv, o, &[])?;
    g.keep_guides = true;
    let (c2, g2) = super::layout::view_constraints(g, cell, o, &[])?;
    g.keep_guides = false;
    cons.extend(c2);
    guides.extend(g2);
    g.set(o, "UIViewSemanticContentAttribute", Val::I8(0));
    g.nil(o, "UIViewLargeContentStoredProperties");
    let mut children = cons;
    children.extend(guides);
    children.extend(subs);
    g.tree.push((o, children));
    g.old_cells.push((cell, o));
    Ok(o)
}

/// A <preferredSymbolConfiguration>: a text style's (font) or a point size's, with its scale
fn symbol_configuration<'a>(g: &mut G<'a>, el: &'a El) -> R<usize> {
    let c = g.obj("UIImageSymbolConfiguration");
    // a weight alone (no configurationType: openHAB's buttons): its weight only, no scale key (ibtool 27.2)
    if g.a(el, "configurationType").is_none() && g.a(el, "scale").is_none() {
        let w = match g.a(el, "weight") {
            Some("ultraLight") => 1,
            Some("thin") => 2,
            Some("light") => 3,
            Some("regular") => 4,
            Some("medium") => 5,
            Some("semibold") => 6,
            Some("bold") => 7,
            Some("heavy") => 8,
            Some("black") => 9,
            v => gen_refuse!("{}: a symbol configuration of weight {v:?} isn't something x86Sim's ibtool compiles yet", g.path),
        };
        g.i(c, "UISymbolWeight", w);
        return Ok(c);
    }
    let scale = match g.a(el, "scale") {
        None | Some("default") => -1,
        Some("unspecified") => 0,
        Some("small") => 1,
        Some("medium") => 2,
        Some("large") => 3,
        Some(v) => gen_refuse!("{}: symbol scale {v:?} isn't something x86Sim's ibtool compiles yet", g.path),
    };
    g.i(c, "UISymbolScale", scale);
    match g.a(el, "configurationType") {
        Some("font") => {
            let Some(fd) = g.keyed(el, "fontDescription", "fontDescription") else { gen_refuse!("{}: a font symbol configuration without a font", g.path) };
            match g.a(fd, "style") {
                Some(st) => {
                    g.i(c, "UISymbolWeight", 4);
                    g.s(c, "UITextStyle", st);
                }
                None => gen_refuse!("{}: a symbol configuration's point-size font isn't something x86Sim's ibtool compiles yet", g.path),
            }
        }
        Some("pointSize") => {
            let ps = g.num(el, "pointSize")?.unwrap_or(17.0);
            g.f64(c, "UIPointSize", ps);
            g.a(el, "weight");
        }
        v => gen_refuse!("{}: symbol configurationType {v:?} isn't something x86Sim's ibtool compiles yet", g.path),
    }
    Ok(c)
}

fn text_view<'a>(g: &mut G<'a>, el: &'a El, o: usize) -> R<()> {
    scroll_keys(g, el, o)?;
    let font = match g.keyed(el, "fontDescription", "fontDescription") {
        Some(fd) => Some(g.font(fd)?),
        None => None,
    };
    let color = g.color_key(el, "textColor")?;
    // (without an alignment: UIKit's left, and the paragraph style's own natural alignment)
    let align = g.enum_attr(el, "textAlignment", &TEXT_ALIGN)?;
    let ta = align.unwrap_or(0);
    // the text as an attributed string with the view's font, color and alignment
    let element = g.keyed(el, "string", "text");
    let text = match element {
        Some(t) => Some(t.text.as_deref().unwrap_or("")),
        None => g.a(el, "text"),
    };
    if let Some(t) = text {
        // (a storyboard's text written as a <string> element: a mutable string, and another for the attributed text)
        let mutable = |g: &mut G<'a>| {
            let m = g.obj("NSMutableString");
            g.set(m, "NS.bytes", Val::Data(t.as_bytes().to_vec()));
            m
        };
        let storyboard = g.doc.get("type").is_some_and(|t| t.contains("Storyboard"));
        let two = element.is_some() && storyboard && !g.ctx.localize;
        let s = if two { mutable(g) } else { g.text(t, &format!("{}.text", el.get("id").unwrap_or(""))) };
        g.r(o, "UIText", s);
        let at = g.obj("NSAttributedString");
        let s2 = if two { mutable(g) } else { s };
        g.r(at, "NSString", s2);
        let mut pairs = vec![];
        if let Some(c) = color {
            let k = g.string("NSColor");
            pairs.push((k, c));
        }
        if let Some(f) = font {
            let k = g.string("NSFont");
            pairs.push((k, f));
        }
        let p = g.obj("NSMutableParagraphStyle");
        if let Some(a) = align {
            g.i(p, "NSAlignment", a);
        }
        g.nil(p, "NSTabStops");
        let k = g.string("NSParagraphStyle");
        pairs.push((k, p));
        let d = g.dict("NSDictionary", &pairs);
        g.r(at, "NSAttributes", d);
        g.r(o, "UIAttributedText", at);
    }
    if let Some(f) = font {
        g.r(o, "UIFont", f);
    }
    if let Some(c) = color {
        g.r(o, "UITextColor", c);
    }
    g.i(o, "UITextAlignment", ta);
    if g.no(el, "editable") {
        g.flag(o, "UIEditable", false);
    }
    if g.no(el, "selectable") {
        g.flag(o, "UISelectable", false);
    }
    if let Some(d) = g.keyed(el, "dataDetectorType", "dataDetectorTypes") {
        let mut v = 0;
        for (k, bit) in [("phoneNumber", 1), ("link", 2), ("address", 4), ("calendarEvent", 8), ("shipmentTrackingNumber", 16), ("flightNumber", 32), ("lookupSuggestion", 64)] {
            if g.yes(d, k) {
                v |= bit;
            }
        }
        if v != 0 {
            g.i(o, "UIDataDetectorTypes", v);
        }
    }
    // the link highlight: system blue on the secondary fill
    let (kc, vc) = (g.string("NSColor"), g.system("systemBlueColor")?);
    let (ko, vo) = (g.string("NSTextHighlightOutlineColor"), g.system("secondarySystemFillColor")?);
    let d = g.dict("NSDictionary", &[(kc, vc), (ko, vo)]);
    g.r(o, "UITextHighlightAttributes", d);
    if let Some(t) = g.keyed(el, "textInputTraits", "textInputTraits") {
        text_traits(g, t, o)?;
    }
    g.flag(o, "UITextAllowsNumberPadPopover", true);
    Ok(())
}

/// A tvOS card's content view: Apple's wrapper (rounded, clipped) around the document's content view
fn card_content<'a>(g: &mut G<'a>, cv: &'a El) -> R<usize> {
    let inner = view_as(g, cv, "UIView", Kind::View, None)?;
    let w = g.obj("_TVCardContentView");
    g.flag(w, "UIDeepDrawRect", true);
    g.flag(w, "UIOpaque", true);
    g.flag(w, "UIAutoresizeSubviews", true);
    g.flag(w, "UIViewDoesNotTranslateAutoresizingMaskIntoConstraints", true);
    g.s(w, "UIViewContentHuggingPriority", "{1000, 1000}");
    g.set(w, "UIViewSemanticContentAttribute", Val::I8(0));
    g.r(w, "TVCustomSubviewContainerView", inner);
    for (k, v) in [("layer.masksToBounds", 1), ("layer.cornerRadius", 12)] {
        let n = g.number_i(v);
        let p = g.obj("UINibKeyValuePair");
        g.r(p, "UIObject", w);
        g.r(p, "UIValue", n);
        g.s(p, "UIKeyPath", k);
        g.made_kv.push(p);
    }
    g.tree.push((w, vec![inner]));
    Ok(w)
}
