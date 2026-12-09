//! The bars' alignment rule (AL1; the owner, d-2026-12-09-1): a bar's
//! padding is one spacing token, equal above and below; rows inside it are a
//! spacing token apart; every control is centred in its row; and texts that
//! read as one line (a value line, a label line) share one baseline.
//!
//! Each bar describes itself as a [`Bar`]: its box, its rows of items (the
//! laid-out boxes, or what its draw code places on a canvas, from the same
//! functions the drawing uses) and its shared lines. [`Bar::failures`] checks
//! the rule; `tests/alignment.rs` lays the real app out at 100 % and 150 %
//! and runs it on every bar.

use crate::theme::tokens::{SP_1, SP_2, SP_3, SP_4, SP_5};

/// How far apart two numbers that should be equal may be (logical px).
pub const TOL: f32 = 0.5;

/// Room for the fonts' metrics in floating point (a capital height of
/// 7.997 px for 8): not a tolerance on what is drawn.
const EPS: f32 = 0.01;

/// The spacing tokens a padding or a row gap may be.
pub const SPACING: [f32; 5] = [SP_1, SP_2, SP_3, SP_4, SP_5];

/// One thing in a row: its name and its vertical extent (logical px).
/// A text's extent is its line box (a label) or its cap height (drawn text).
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub name: String,
    pub top: f32,
    pub bottom: f32,
    /// A control (a key, a well, a field): the row's padding is measured from
    /// the controls, and it must be a spacing token. Text alone only centres.
    pub control: bool,
}

impl Item {
    pub fn control(name: impl Into<String>, top: f32, bottom: f32) -> Self {
        Self { name: name.into(), top, bottom, control: true }
    }

    pub fn text(name: impl Into<String>, top: f32, bottom: f32) -> Self {
        Self { name: name.into(), top, bottom, control: false }
    }

    fn centre(&self) -> f32 {
        (self.top + self.bottom) * 0.5
    }
}

/// A bar: its box (top and bottom, logical px), its rows top to bottom, and
/// the lines whose texts share a baseline.
#[derive(Clone, Debug, Default)]
pub struct Bar {
    pub name: String,
    pub top: f32,
    pub bottom: f32,
    pub rows: Vec<Vec<Item>>,
    /// (line name, [(text name, baseline)]).
    pub lines: Vec<(String, Vec<(String, f32)>)>,
    /// Not a padded bar (a line inside a panel): no margin rule.
    pub no_margins: bool,
    /// Rows with other content between them (a dialog's title and button
    /// rows): no row-gap rule.
    pub no_gaps: bool,
}

/// The band a row's items cover: the controls' if it has any, else all.
fn band(row: &[Item]) -> Option<(f32, f32)> {
    let controls: Vec<&Item> = row.iter().filter(|i| i.control).collect();
    let pick: Vec<&Item> = if controls.is_empty() { row.iter().collect() } else { controls };
    let top = pick.iter().map(|i| i.top).fold(f32::INFINITY, f32::min);
    let bottom = pick.iter().map(|i| i.bottom).fold(f32::NEG_INFINITY, f32::max);
    top.is_finite().then_some((top, bottom))
}

fn is_token(v: f32) -> bool {
    SPACING.iter().any(|t| (v - t).abs() <= TOL)
}

impl Bar {
    pub fn new(name: impl Into<String>, top: f32, bottom: f32) -> Self {
        Self { name: name.into(), top, bottom, ..Default::default() }
    }

    pub fn row(mut self, items: Vec<Item>) -> Self {
        self.rows.push(items);
        self
    }

    pub fn line(mut self, name: impl Into<String>, texts: Vec<(String, f32)>) -> Self {
        self.lines.push((name.into(), texts));
        self
    }

    /// Every way the bar breaks the rule, one line each with the bar, the
    /// control and the numbers (logical px); empty when it holds.
    pub fn failures(&self) -> Vec<String> {
        let mut out = Vec::new();
        let n = &self.name;
        let rows: Vec<(usize, (f32, f32), bool)> = self
            .rows
            .iter()
            .enumerate()
            .filter_map(|(k, r)| band(r).map(|b| (k, b, r.iter().any(|i| i.control))))
            .collect();
        if let (Some(first), Some(last), false) = (rows.first(), rows.last(), self.no_margins) {
            let above = first.1 .0 - self.top;
            let below = self.bottom - last.1 .1;
            if (above - below).abs() > TOL + EPS {
                out.push(format!("{n}: margins differ: {above:.2} px above (row {}), {below:.2} px below (row {})", first.0 + 1, last.0 + 1));
            }
            if first.2 && !is_token(above) {
                out.push(format!("{n}: the padding above is {above:.2} px, not a spacing token {SPACING:?}"));
            }
            if last.2 && !is_token(below) {
                out.push(format!("{n}: the padding below is {below:.2} px, not a spacing token {SPACING:?}"));
            }
        }
        for w in rows.windows(if self.no_gaps { usize::MAX } else { 2 }) {
            let gap = w[1].1 .0 - w[0].1 .1;
            if w[0].2 && w[1].2 && !is_token(gap) {
                out.push(format!("{n}: rows {} and {} are {gap:.2} px apart, not a spacing token {SPACING:?}", w[0].0 + 1, w[1].0 + 1));
            }
        }
        // Positions in the messages are from the bar's top.
        let y = |v: f32| v - self.top;
        for (k, (lo, hi), _) in &rows {
            let mid = (lo + hi) * 0.5;
            for i in &self.rows[*k] {
                let d = i.centre() - mid;
                if d.abs() > TOL + EPS {
                    out.push(format!(
                        "{n}: {} is not centred in row {}: its centre {:.2}, the row's {:.2} ({:.2}..{:.2}), off by {d:+.2} px (it spans {:.2}..{:.2}; from the bar's top)",
                        i.name,
                        k + 1,
                        y(i.centre()),
                        y(mid),
                        y(*lo),
                        y(*hi),
                        y(i.top),
                        y(i.bottom)
                    ));
                }
            }
        }
        for (line, texts) in &self.lines {
            let Some((first, y0)) = texts.first() else { continue };
            for (t, yv) in &texts[1..] {
                if (yv - y0).abs() > TOL + EPS {
                    out.push(format!("{n}: {t} is not on the {line} line: baseline {:.2}, {first}'s {:.2} (off by {:+.2} px; from the bar's top)", y(*yv), y(*y0), yv - y0));
                }
            }
        }
        out
    }
}

// ───────────────────────── The bars, read from the app ─────────────────────────

use vizia::prelude::*;
use vizia::vg;

use crate::views::{arrangement, device::DeviceView, gfx, mixer, overview, ruler, statusbar::StatusBar, topbar};

/// The ids of the controls inside the view-built bars, for the messages.
const NAMED: [&str; 22] = [
    "preview-key",
    "nes-banner-text",
    "nes-banner-count",
    "nes-banner-show",
    "export-more",
    "export-cancel",
    "export-go",
    "np-from-midi",
    "np-example",
    "np-cancel",
    "np-create",
    "dont-restore-key",
    "restore-key",
    "voice-cancel-key",
    "voice-import-key",
    "fix-apply-all",
    "fix-details",
    "fix-close",
    "display",
    "key-tap",
    "cpu-mem",
    "key-export",
];

/// The laid-out window, read once: every entity with its box (device px).
struct Window<'a> {
    cx: EventContext<'a>,
    all: Vec<Entity>,
    s: f32,
    tree: Tree<Entity>,
}

impl Window<'_> {
    /// (top, bottom) in device px, if laid out (the caller clears every box
    /// before the layout pass it reads).
    /// A view under a hidden one (`display: none`) can keep a box of its
    /// own; it counts as shown only if every view above it has one too.
    fn span(&self, e: Entity) -> Option<(f32, f32)> {
        let laid = |e: Entity| {
            let b = self.cx.cache.get_bounds(e);
            b.w > 0.0 && b.h > 0.0
        };
        let shown = laid(e) && e.parent_iter(&self.tree).skip(1).all(|p| p == Entity::root() || laid(p));
        let b = self.cx.cache.get_bounds(e);
        shown.then_some((b.y, b.y + b.h))
    }

    fn x(&self, e: Entity) -> f32 {
        self.cx.cache.get_bounds(e).x / self.s
    }

    fn id(&self, id: &str) -> Option<Entity> {
        self.cx.resolve_entity_identifier(id)
    }

    fn of<V: View>(&self) -> Vec<Entity> {
        self.all.iter().copied().filter(|e| self.cx.get_view_with::<V>(*e).is_some()).collect()
    }

    fn class(&self, class: &str) -> Vec<Entity> {
        self.cx.get_entities_by_class(class)
    }

    fn name(&self, e: Entity, k: usize) -> String {
        if let Some(id) = NAMED.iter().find(|id| self.id(id) == Some(e)) {
            return (*id).to_string();
        }
        let kind = if self.cx.get_view_with::<Label>(e).is_some() {
            "label"
        } else if self.cx.get_view_with::<Button>(e).is_some() {
            "button"
        } else {
            "view"
        };
        format!("{kind} {} at x {:.0}", k + 1, self.x(e))
    }

    fn item(&self, e: Entity, name: String) -> Item {
        let (t, b) = self.span(e).unwrap_or_default();
        if self.cx.get_view_with::<Label>(e).is_some() {
            Item::text(name, t / self.s, b / self.s)
        } else {
            Item::control(name, t / self.s, b / self.s)
        }
    }

    /// The laid-out children taller than a hairline (spacers and rules out).
    fn children(&self, tree: &Tree<Entity>, e: Entity) -> Vec<Entity> {
        e.child_iter(tree).filter(|c| self.span(*c).is_some_and(|(t, b)| b - t > 1.5 * self.s)).collect()
    }

    /// A view-built row: its children if it is a row of buttons or a bar,
    /// else the view itself (a title, a block of content).
    fn row(&self, tree: &Tree<Entity>, e: Entity, bar: bool) -> Vec<Item> {
        let kids = self.children(tree, e);
        let buttons = self.class("btn");
        let of_buttons = kids.iter().any(|k| buttons.contains(k) || k.child_iter(tree).any(|c| buttons.contains(&c)));
        if kids.is_empty() || self.cx.get_view_with::<Label>(e).is_some() || !(bar || of_buttons) {
            vec![self.item(e, self.name(e, 0))]
        } else {
            kids.into_iter().enumerate().map(|(k, c)| self.item(c, self.name(c, k))).collect()
        }
    }
}

/// A text's capital band from its baseline and capital height.
fn caps(name: impl Into<String>, base: f32, cap: f32) -> Item {
    Item::text(name, base - cap, base)
}

fn cap(face: gfx::Face, px: f32, s: f32) -> f32 {
    gfx::font(face, px * s).metrics().1.cap_height
}

/// Every bar shown in the laid-out window, in logical px (AL1). The boxes
/// must be fresh: clear them, lay out, then call this.
pub fn bars(cx: &mut Context) -> Vec<Bar> {
    let s = cx.scale_factor();
    let tree = cx.tree.clone();
    let lanes: Vec<f32> = cx.data::<crate::AppState>().s.arrangement.with_untracked(|a| a.lanes.iter().map(|l| l.height).collect());
    let all: Vec<Entity> = (&tree).into_iter().collect();
    cx.with_current(Entity::root(), |cx| {
        let w = Window { cx: EventContext::new(cx), all, s, tree: tree.clone() };
        let l = |v: f32| v / s;
        let mut out = Vec::new();

        // The top bar: row 1 (keys, dividers, the display, TAP, CPU / MEMORY,
        // export) and row 2 (the spectrum and the Studio | NES switch).
        let row1 = w.class("topbar").into_iter().find_map(|e| w.span(e));
        let row2 = w.class("topbar-row2").into_iter().find_map(|e| w.span(e));
        if let (Some(r1), Some(r2)) = (row1, row2) {
            let mut bar = Bar::new("top bar", l(r1.0), l(r2.1));
            let mut items = Vec::new();
            let ids = [
                "key-arrangement",
                "key-mixer",
                "key-play",
                "key-stop",
                "key-record",
                "key-loop",
                "key-auto-arm",
                "key-re-enable",
                "key-lock-envelopes",
                "display",
                "key-tap",
                "cpu-mem",
                "key-export",
            ];
            for id in ids {
                if let Some((t, b)) = w.id(id).and_then(|e| w.span(e)) {
                    items.push(Item::control(id, l(t), l(b)));
                }
            }
            for (k, e) in w.class("bar-divider").into_iter().enumerate() {
                if let Some((t, b)) = w.span(e) {
                    items.push(Item::control(format!("divider {}", k + 1), l(t), l(b)));
                }
            }
            bar = bar.row(items);
            let mut items = Vec::new();
            for id in ["spectrum", "side-switch"] {
                if let Some((t, b)) = w.id(id).and_then(|e| w.span(e)) {
                    items.push(Item::control(id, l(t), l(b)));
                }
            }
            bar = bar.row(items);
            // The display's two lines, with the indicators and CPU / MEMORY.
            if let Some((t, _)) = w.id("display").and_then(|e| w.span(e)) {
                let top = t.round();
                let vb = topbar::DisplayWell::value_base(top, s);
                let lb = topbar::DisplayWell::label_base(top, s);
                // An icon is on the value line when its middle is the line's
                // middle (half the value's capital height above the baseline):
                // it counts as the baseline that middle implies.
                let mid = topbar::DisplayWell::icon_top(top, s) + topbar::Icon::Play.size().1 * 0.5 * s;
                let icon_base = mid + topbar::DisplayWell::value_cap(s) * 0.5;
                let mut value = vec![("TIME, POSITION, START, LENGTH, BPM".to_string(), l(vb)), ("play and loop icons (middle)".to_string(), l(icon_base))];
                let mut label = vec![("TIME, POSITION, START, LENGTH, BPM labels".to_string(), l(lb)), ("48k / 24-bit".to_string(), l(lb))];
                if let Some((ct, _)) = w.id("cpu-mem").and_then(|e| w.span(e)) {
                    let [cpu, mem] = topbar::CpuMem::bases(ct.round(), s);
                    value.push(("CPU value".into(), l(cpu.1)));
                    value.push(("MEMORY value".into(), l(mem.1)));
                    label.push(("CPU caption".into(), l(cpu.0)));
                    label.push(("MEMORY caption".into(), l(mem.0)));
                }
                bar = bar.line("display value", value).line("display label", label);
            }
            out.push(bar);
        }

        // The arrangement's header row (TRACKS, OVERVIEW) and the ruler: one
        // text each in its band; TRACKS and the bar numbers share a line.
        let mut header_line = Vec::new();
        for e in w.of::<arrangement::TracksCell>() {
            if let Some((t, b)) = w.span(e) {
                let base = ruler::label_base(t.round(), b.round() - t.round(), s);
                header_line.push(("TRACKS".to_string(), l(base)));
                out.push(Bar::new("arrangement header row (TRACKS)", l(t), l(b)).row(vec![caps("TRACKS", l(base), l(cap(gfx::Face::SemiBold, 11.0, s)))]));
            }
        }
        for e in w.of::<arrangement::OverviewCell>() {
            if let Some((t, b)) = w.span(e) {
                let base = overview::label_base(t.round(), b.round() - t.round(), s);
                out.push(Bar::new("arrangement header row (OVERVIEW)", l(t), l(b)).row(vec![caps("OVERVIEW", l(base), l(cap(gfx::Face::SemiBold, 11.0, s)))]));
            }
        }
        for e in w.of::<ruler::Ruler>() {
            if let Some((t, b)) = w.span(e) {
                let base = ruler::label_base(t.round(), b.round() - t.round(), s);
                header_line.push(("ruler bar numbers".to_string(), l(base)));
                out.push(Bar::new("ruler", l(t), l(b)).row(vec![caps("bar numbers", l(base), l(cap(gfx::Face::Medium, 11.0, s)))]));
            }
        }
        if let Some(bar) = out.iter_mut().find(|b| b.name == "ruler") {
            bar.lines.push(("TRACKS and the bar numbers".into(), header_line));
        }

        // Track header rows: the name line (the name, the M and S keys).
        let name_cap = crate::views::chrome::name_cap(s);
        let all_keys = w.class("key");
        for (i, h) in lanes.iter().enumerate() {
            let Some(row) = w.id(&format!("track-row-{i}")) else { continue };
            let Some((t, _)) = w.span(row) else { continue };
            let base = t.round() + crate::views::chrome::name_base(*h, s);
            let mut items = vec![caps("track name", l(base), l(name_cap))];
            let keys: Vec<Entity> = row.branch_iter(&tree).filter(|e| all_keys.contains(e)).collect();
            for (k, e) in keys.into_iter().enumerate() {
                if let Some((kt, kb)) = w.span(e) {
                    items.push(Item::control(["M key", "S key"].get(k).copied().unwrap_or("key"), l(kt), l(kb)));
                }
            }
            let (bt, bb) = band(&items).unwrap_or_default();
            let mut bar = Bar::new(format!("track header {} ({h} px), name line", i + 1), bt, bb).row(items);
            bar.no_margins = true;
            out.push(bar);
        }

        // Main's header: "Main" on the tracks' name line (y 10..34 under its
        // top line, where a track's M / S keys are).
        for e in w.of::<crate::views::main_track::MainHeader>() {
            if let Some((t, _)) = w.span(e) {
                let top = t.round() + gfx::hairline(s);
                let base = top + crate::views::main_track::name_base(s);
                let line = (l(top) + crate::views::header_layout::row::KEYS_Y, l(top) + crate::views::header_layout::row::KEYS_Y + crate::theme::tokens::KEY_SIZE);
                let mut bar = Bar::new("Main's header, name line", line.0, line.1)
                    .row(vec![Item::control("the tracks' key line", line.0, line.1), caps("Main", l(base), l(crate::views::main_track::name_cap(s)))]);
                bar.no_margins = true;
                out.push(bar);
            }
        }

        // The device header.
        for e in w.of::<DeviceView>() {
            if let Some((t, _)) = w.span(e) {
                let (hh, items) = DeviceView::header_items(s);
                let top = l(t);
                let items = items.into_iter().map(|(n, a, b)| if n == "device name" { Item::text(n, top + a, top + b) } else { Item::control(n, top + a, top + b) }).collect();
                out.push(Bar::new("device header", top, top + hh).row(items));
            }
        }

        // The mixer's channel-budget bar.
        for e in w.of::<mixer::BudgetBar>() {
            if let Some((t, b)) = w.span(e) {
                let r = vg::Rect::from_ltrb(0.0, t.round(), 1.0, b.round());
                let base = mixer::budget_base(r, s);
                out.push(Bar::new("mixer budget bar", l(t), l(b)).row(vec![caps("budget text", l(base), l(mixer::budget_cap(s)))]));
            }
        }

        // The status bar: the check and the text.
        for e in w.of::<StatusBar>() {
            if let Some((t, b)) = w.span(e) {
                let r = vg::Rect::from_ltrb(0.0, t.round(), 1.0, b.round());
                let base = StatusBar::text_base(r, s);
                let (it, ib) = StatusBar::icon_span(r, s);
                out.push(Bar::new("status bar", l(t), l(b)).row(vec![Item::text("check icon", l(it), l(ib)), caps("status text", l(base), l(StatusBar::text_cap(s)))]));
            }
        }

        // Bars built from views: the browser's head, the NES banner, and each
        // dialog's title row and last row (its buttons).
        let flat = |name: &str, e: Entity| -> Option<Bar> {
            let (t, b) = w.span(e)?;
            Some(Bar::new(name, l(t), l(b)).row(w.row(&tree, e, true)))
        };
        for e in w.class("browser-head") {
            out.extend(flat("browser header", e));
        }
        if let Some(e) = w.id("nes-banner") {
            out.extend(flat("NES banner", e));
        }
        for class in ["modal", "export-dialog", "restore-dialog", "voice-dialog", "fix-panel", "report-dialog"] {
            for e in w.class(class) {
                // The restore offer, the voice table and the report reuse the
                // export dialog's frame: each is counted once, by its own class.
                if class == "export-dialog" && ["restore-dialog", "voice-dialog", "report-dialog"].iter().any(|c| w.class(c).contains(&e)) {
                    continue;
                }
                let Some((t, b)) = w.span(e) else { continue };
                let kids = w.children(&tree, e);
                let (Some(first), Some(last)) = (kids.first().copied(), kids.last().copied()) else { continue };
                let mut bar = Bar::new(format!("dialog .{class}, title and button rows"), l(t), l(b)).row(w.row(&tree, first, false));
                if last != first {
                    bar = bar.row(w.row(&tree, last, false));
                }
                bar.no_gaps = true;
                out.push(bar);
            }
        }
        out
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(top: f32, bottom: f32, item: (f32, f32)) -> Bar {
        Bar::new("b", top, bottom).row(vec![Item::control("c", item.0, item.1)])
    }

    #[test]
    fn equal_token_margins_pass() {
        assert!(bar(0.0, 40.0, (8.0, 32.0)).failures().is_empty());
    }

    #[test]
    fn unequal_margins_and_off_token_padding_fail() {
        let f = bar(0.0, 40.0, (10.0, 34.0)).failures();
        assert_eq!(f.len(), 3, "{f:?}");
        assert!(f[0].contains("10.00 px above") && f[0].contains("6.00 px below"), "{f:?}");
    }

    #[test]
    fn an_off_centre_control_and_an_off_line_text_fail() {
        let b = Bar::new("b", 0.0, 40.0)
            .row(vec![Item::control("well", 8.0, 32.0), Item::control("key", 12.0, 30.0)])
            .line("value", vec![("a".into(), 20.0), ("b".into(), 20.4), ("c".into(), 21.0)]);
        let f = b.failures();
        assert_eq!(f.len(), 2, "{f:?}");
        assert!(f.iter().any(|l| l.contains("key is not centred")), "{f:?}");
        assert!(f.iter().any(|l| l.contains("c is not on the value line")), "{f:?}");
    }

    #[test]
    fn text_only_rows_need_only_centring() {
        let b = Bar::new("b", 0.0, 24.0).row(vec![Item::text("t", 5.5, 18.5)]);
        assert!(b.failures().is_empty(), "{:?}", b.failures());
    }
}
