//! The layout review (`{"review":true}` on the app's socket:
//! `tsession review`, `olo-screen review`), with the checks of
//! `olo_kit_base::layout_review`. Asked for, each window draws
//! everything once more while the kit's drawing ([`crate::style`],
//! labels, text fields, icons) says what it drew; that goes to the
//! checks and the answer goes back. Otherwise nothing is recorded:
//! drawing costs one check of whether the window is being reviewed.
//!
//! What is in an area on a grid of its own ([`own_grid`]) or centred in
//! a band nothing fills ([`band`]) is marked so.

use crate::app::Frame;
use olo_interface::{Bounds, Painter, Pixels, WindowCx};
use olo_kit_base::{
    commands::WindowReview,
    layout_review::{self as checks, Control, CutText, Fill, Icon, Parts, Text},
};

/// A window the review leaves out (a menu showing: not a window's
/// layout), said as the window is made.
#[derive(Default)]
pub(crate) struct NotReviewed(pub(crate) bool);

/// Closer than this, two things count as lined up (a rounding).
const SAME: f32 = 0.5;

/// Whether what `g` draws is being recorded for a review: not what
/// can't be seen (wholly faded: DeskCalc's line kept, with the keyboard,
/// under why it couldn't be worked out, read as text over text), nor
/// what decorates what is (`unrecorded`).
pub(crate) fn recording(g: &Painter) -> bool {
    g.has_ext() && g.element_opacity() > 0.0 && !DECORATING.get()
}

thread_local! {
    /// Painting what decorates something the review judges
    /// (`unrecorded`).
    static DECORATING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// `paint`, left out of the review: what decorates something it judges
/// and isn't anything of its own (a desktop label's halo, its words drawn
/// again a pixel round them, read as text over text and moved the lines
/// the review judges; the words and their shadow are judged as ever).
pub fn unrecorded<R>(g: &mut Painter, paint: impl FnOnce(&mut Painter) -> R) -> R {
    let was = DECORATING.replace(true);
    let r = paint(g);
    DECORATING.set(was);
    r
}

thread_local! {
    /// How far what's being recorded shows from where it was drawn
    /// (`Painter::scrolled_by`): the review goes by where things show.
    static SHIFT: std::cell::Cell<(f32, f32)> = const { std::cell::Cell::new((0.0, 0.0)) };
}

fn with_parts(g: &mut Painter, f: impl FnOnce(&mut Parts, checks::Rect)) {
    let by = g.scrolled_by();
    SHIFT.set((f32::from(by.x), f32::from(by.y)));
    let clip = kb(g.clip());
    if let Some(parts) = g.ext::<Parts>() {
        f(parts, clip);
    }
    SHIFT.set((0.0, 0.0));
}

/// `b` as the checks take it, where it shows (within [`with_parts`]:
/// moved by what scrolls round it).
fn kb(b: Bounds<Pixels>) -> checks::Rect {
    let (dx, dy) = SHIFT.get();
    let (x, y) = (f32::from(b.origin.x) + dx, f32::from(b.origin.y) + dy);
    checks::Rect::from_min_max(checks::pos2(x, y), checks::pos2(x + f32::from(b.size.width), y + f32::from(b.size.height)))
}

/// A rectangle filled (`style`'s lines, frames and fills).
pub(crate) fn fill(g: &mut Painter, b: Bounds<Pixels>) {
    if !recording(g) {
        return;
    }
    with_parts(g, |parts, clip| {
        let r = kb(b);
        let seen = r.intersect(clip);
        if !seen.is_positive() {
            return;
        }
        let cut = [r.min.y < seen.min.y, r.max.y > seen.max.y, r.min.x < seen.min.x, r.max.x > seen.max.x];
        parts.fills.push(Fill { rect: seen, cut });
        parts.covers.push(seen);
        if seen == r {
            parts.whole_covers.push(seen);
        }
    });
}

/// An opaque gradient filling `b`.
pub(crate) fn gradient(g: &mut Painter, b: Bounds<Pixels>) {
    if !recording(g) {
        return;
    }
    with_parts(g, |parts, clip| {
        let r = kb(b);
        parts.covers.push(r.intersect(clip));
        if clip.contains_rect(r) {
            parts.whole_covers.push(r);
        }
    });
}

/// A line of text: where it was laid out (`rect`, its first glyph's
/// origin at `left`), its baseline, and its size in points.
pub(crate) fn text(g: &mut Painter, rect: Bounds<Pixels>, baseline: Pixels, text: &str, size: f32) {
    if !recording(g) {
        return;
    }
    // (Words an app paints itself, made at run time and never asked for,
    // written down if they're being found: `words::finding_unasked`.)
    crate::words::unasked(text);
    let lineage = g.lineage().to_vec();
    with_parts(g, |parts, clip| {
        let label: String = text.split('\n').next().unwrap_or("").trim().chars().take(28).collect();
        let r = kb(rect);
        if label.is_empty() {
            return;
        }
        // Text a clip cuts: scrolled out of sight, or cut off (the
        // checks tell which by the scroll views).
        if !clip.expand(SAME).contains_rect(r) {
            if r.intersects(clip) {
                parts.cut_texts.push(CutText { rect: r, clip, label, named: false });
            }
            return;
        }
        let baseline = f32::from(baseline) + SHIFT.get().1;
        if !lineage.is_empty() {
            parts.text_lineages.push((parts.texts.len(), lineage));
        }
        parts.texts.push(Text { rect: r, baseline, middle: baseline - size * checks::CAP_HEIGHT / 2.0, left: r.min.x, label, size });
    });
}

/// A name `label` cut short with "…" to fit `rect`, where it must show
/// whole (a tab view's tab: what the page is for): "text-cut". A
/// document's title cut so (a tab strip's) is no fault, so only the
/// widget that knows says so.
pub(crate) fn cut_name(g: &mut Painter, rect: Bounds<Pixels>, label: &str) {
    if !recording(g) {
        return;
    }
    with_parts(g, |parts, _| {
        let r = kb(rect);
        let label: String = label.chars().take(28).collect();
        parts.cut_texts.push(CutText { rect: r, clip: r, label, named: true });
    });
}

/// A picture drawn from a bitmap `texture` pixels in size, all of it.
pub(crate) fn icon(g: &mut Painter, b: Bounds<Pixels>, texture: [usize; 2]) {
    if !recording(g) {
        return;
    }
    with_parts(g, |parts, clip| {
        let r = kb(b);
        // Pictures (thumbnails, previews) are scaled anyway; icons are
        // drawn at their size.
        if r.width() <= 128.0 && r.height() <= 128.0 && r.intersects(clip) {
            // (Part of it cut by what holds it, a row half scrolled out
            // of sight: drawn whole, but not all of it shows.)
            parts.icons.push(Icon { rect: r, texture: Some(texture), whole: clip.expand(SAME).contains_rect(r) });
        }
    });
}

/// The text in `b` is laid out on a grid of its own (a terminal's
/// screen), not the window's: it isn't held level with what's beside
/// it. Call it as it's drawn. What shows of it, as of a container: a
/// screen drawn from its foot in a shorter pane, its first rows cut by
/// the pane, is no grid over what is above the pane.
pub fn own_grid(g: &mut Painter, b: Bounds<Pixels>) {
    with_parts(g, |parts, clip| {
        if let Some(r) = shown(b, clip) {
            parts.grids.push(r);
        }
    });
}

/// `b` is a box or a pane what's in it must fit in (a BBox's frame, a tab
/// view's pane): the review finds what runs out of it.
pub fn container(g: &mut Painter, b: Bounds<Pixels>) {
    with_parts(g, |parts, clip| {
        if let Some(r) = shown(b, clip) {
            parts.containers.push(r);
        }
    });
}

/// `b` is a box drawn by a frame laid over what it holds, the frame and
/// what it holds side by side in one element (a BBox's frame and its
/// rows, a tab view's face and its page): the review finds what runs out
/// of it, and each line of text that element holds is in it, wherever it
/// is laid out (a line under its page, across the panel's foot, starts in
/// no box). Not for a box an element draws round what it paints itself:
/// that is `container`.
pub fn holding_box(g: &mut Painter, b: Bounds<Pixels>) {
    let (frame, holder) = (g.lineage().first().copied(), g.lineage().get(1).copied());
    with_parts(g, |parts, clip| {
        if let Some(r) = shown(b, clip) {
            if let (Some(frame), Some(holder)) = (frame, holder) {
                parts.holders.push((parts.containers.len(), holder, frame));
            }
            parts.containers.push(r);
        }
    });
}

/// What shows of `b` in `clip` (a box half scrolled out of sight is, to
/// the review, the half that shows: what's below isn't in it), if any
/// does.
fn shown(b: Bounds<Pixels>, clip: checks::Rect) -> Option<checks::Rect> {
    let r = kb(b).intersect(clip);
    r.is_positive().then_some(r)
}

/// `b` is a tab view's pane: what's in it must fit, and a window's pages
/// are measured in it (the lint's fit check).
pub fn pane(g: &mut Painter, b: Bounds<Pixels>) {
    holding_box(g, b);
    with_parts(g, |parts, clip| {
        if let Some(r) = shown(b, clip) {
            parts.panes.push(r);
        }
    });
}

/// `b` is a control's frame, round its agent rect (a text field's well):
/// what the eye goes by in a row of controls.
pub fn frame(g: &mut Painter, b: Bounds<Pixels>) {
    with_parts(g, |parts, clip| {
        if let Some(r) = shown(b, clip) {
            parts.frames.push(r);
        }
    });
}

/// `b` is a scroll view's viewport: what it cuts is scrolled out of
/// sight, not cut off. (ScrollView and ColumnListView say it.)
pub fn scroll_area(g: &mut Painter, b: Bounds<Pixels>) {
    with_parts(g, |parts, _| parts.scrolls.push(kb(b)));
}

/// What is in `b` is centred across it, though nothing is painted to
/// show it (a tab hanging in a strip). Call it as it's drawn.
pub fn band(g: &mut Painter, b: Bounds<Pixels>) {
    with_parts(g, |parts, _| parts.bands.push(kb(b)));
}

/// The lines of words the window draws itself (labels, a button's, a field's: what `style`
/// draws, not a paragraph the layout sets), each's first words (28 characters at most), its
/// baseline in points where it shows, and its size: for a test that holds words level with
/// others, which the agent tree can't say (its nodes are boxes). Asked on the window's looper
/// (`WindowHandle::with`), not in a view's update: the view an update holds isn't drawn.
pub fn drawn_lines(cx: &mut WindowCx) -> Vec<(String, f32, f32)> {
    drawn_parts(cx).texts.into_iter().map(|t| (t.label, t.baseline, t.size)).collect()
}

/// All the review records of what the window draws, in points (its words with their
/// baselines, its fills, its boxes): for a test of where something is drawn against what is
/// round it. Asked on the window's looper, as [`drawn_lines`].
pub(crate) fn drawn_parts(cx: &mut WindowCx) -> Parts {
    let before = cx.set_paint_ext(Some(Box::new(Parts::default())));
    cx.refresh();
    cx.flush_now();
    cx.set_paint_ext(before).and_then(|p| p.downcast::<Parts>().ok()).map(|p| *p).unwrap_or_default()
}

/// Reviews a window, on its looper: everything is drawn once more,
/// recorded, and checked. How far its content ran out of its boxes and
/// the empty space at its bottom come too (the lint's fit check).
pub(crate) fn review_window(cx: &mut WindowCx, dark: bool) -> (WindowReview, (f32, f32)) {
    let before = cx.set_paint_ext(Some(Box::new(Parts::default())));
    cx.refresh();
    cx.flush_now();
    let mut parts = cx.set_paint_ext(before).and_then(|p| p.downcast::<Parts>().ok()).map(|p| *p).unwrap_or_default();
    // (What was drawn for the review is as good as any: nothing more
    // to draw.)
    let size = cx.viewport_size();
    let whole = kb(Bounds { origin: Default::default(), size });
    parts.controls = cx
        .agent_nodes()
        .into_iter()
        .map(|n| Control {
            rect: kb(n.bounds),
            clip: n.clip.map_or(whole, kb),
            role: n.role.to_owned(),
            name: n.name.as_ref().map(|s| s.to_string()).unwrap_or_default(),
            clickable: n.clickable,
            element: None,
        })
        .collect();
    // (Where each is in the window's tree: what a tab view or a box holds
    // is in its pane or box, wherever it is laid out.)
    parts.control_lineages = cx.agent_lineages().into_iter().enumerate().filter(|(_, l)| !l.is_empty()).collect();
    // (Room what is hidden keeps, for the empty space at the foot.)
    parts.kept = cx.kept_room().into_iter().map(kb).collect();
    let (w, h) = (f32::from(size.width), f32::from(size.height));
    let scale = cx.scale_factor();
    let mut findings = checks::review(&parts, w, h, scale);
    // Its menus kept current, so an item is on or off as things are
    // when it's chosen or its keys pressed, not as they were when the
    // window last said its body.
    if !crate::menu::bar_is_current(cx) {
        findings.push(olo_kit_base::review::Finding {
            level: olo_kit_base::review::Level::Error,
            kind: "menus".to_owned(),
            text: "its menu bar's menus are only as its body last said them (MenuBar::of asks again when they're used)".to_owned(),
            x: 0.0,
            y: 0.0,
            width: 0.0,
            height: 0.0,
        });
    }
    // Its menus, as every app's are (the Olo Book, "Menus").
    findings.extend(crate::app_menu::review(&crate::menu::bar_menus(cx)).into_iter().map(|(kind, text)| olo_kit_base::review::Finding {
        level: olo_kit_base::review::Level::Error,
        kind,
        text,
        x: 0.0,
        y: 0.0,
        width: 0.0,
        height: 0.0,
    }));
    let fit = (checks::overflow_depth(&parts, scale), checks::bottom_slack(&parts, w, h));
    let resizing = cx.commit_is_held() || (cx.resize_pending() && !cx.held_state().held() && cx.root_view::<Frame>().is_some_and(Frame::awaiting_fit));
    (WindowReview { title: cx.window_title().to_string(), width: w as u32, height: h as u32, scale, dark, layer: None, surface: cx.surface_id(), resizing, menu: false, findings }, fit)
}
