//! The in-window menu bar (Linux; owner decision d-2026-12-06-12).
//!
//! Windows and macOS keep their native bars (muda, `menus::NativeMenus`).
//! On Linux the app draws its own bar along the window's top, above the
//! control bar, from the same structure (`menus::spec(false)`) and the same
//! state (`menus::MenuState`), and sends the same `AppEvent::MenuCmd`s.
//!
//! This module is the plain part, tested everywhere: the rows a menu shows,
//! the navigation (mouse and keys, as a desktop menu bar behaves) and the
//! geometry. `views::menubar` draws it and forwards input here.

use crate::menus::{self, dark_layout::mnemonic, Cmd, Entry, MenuState};

/// Whether this build draws the in-window bar: the standalone app (feature
/// `menus`) on a system without a native bar of ours.
pub const SHOWN: bool = cfg!(all(feature = "menus", not(any(windows, target_os = "macos"))));

/// Geometry (logical px, on the 4 px grid). Rows and text as the context
/// menus (`views::chrome`): 28 px rows, 8 px separators, 4 px padding,
/// 12 px text inset.
pub const BAR_H: f32 = 28.0;
/// The bar's left padding, and each title's padding on either side.
pub const BAR_PAD_X: f32 = 8.0;
pub const TITLE_PAD_X: f32 = 8.0;
/// A title's highlight is inset this much from the bar's top and bottom.
pub const TITLE_INSET_Y: f32 = 4.0;
pub const ROW_H: f32 = 28.0;
pub const SEP_H: f32 = 8.0;
pub const PAD: f32 = 4.0;
pub const TEXT_X: f32 = 12.0;
pub const TEXT_PX: f32 = 12.0;
/// The column for the check mark, before every label of a menu that has one.
pub const CHECK_W: f32 = 16.0;
/// The least gap between a label and its shortcut text.
pub const ACCEL_GAP: f32 = 32.0;
/// Room for a submenu's arrow at a row's right end.
pub const ARROW_W: f32 = 16.0;
/// The narrowest dropdown.
pub const MIN_W: f32 = 200.0;
/// The space kept between a dropdown and the window's edge.
pub const EDGE: f32 = 4.0;

/// The height the bar takes from the window (0 where the system draws the bar).
pub fn height() -> f32 {
    if SHOWN {
        BAR_H
    } else {
        0.0
    }
}

/// One row of a dropdown.
#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    /// `cmd` is `None` for an inert line ("No recent projects"); `check`
    /// is `Some(on)` for a checkable item.
    Item { cmd: Option<Cmd>, label: String, shortcut: String, enabled: bool, check: Option<bool> },
    Separator,
    Sub { label: String, rows: Vec<Row> },
}

impl Row {
    fn selectable(&self) -> bool {
        !matches!(self, Row::Separator)
    }

    pub fn height(&self) -> f32 {
        if matches!(self, Row::Separator) {
            SEP_H
        } else {
            ROW_H
        }
    }

    pub fn label(&self) -> &str {
        match self {
            Row::Item { label, .. } | Row::Sub { label, .. } => label,
            Row::Separator => "",
        }
    }

    /// The key that picks the row in an open menu (its first letter), if
    /// it can be picked.
    fn key(&self) -> Option<char> {
        match self {
            Row::Item { enabled: false, .. } | Row::Separator => None,
            r => mnemonic(r.label()),
        }
    }
}

/// One menu of the bar.
#[derive(Clone, Debug, PartialEq)]
pub struct Menu {
    /// The title as the spec writes it ("&File").
    pub title: &'static str,
    pub rows: Vec<Row>,
}

impl Menu {
    /// The title without its '&'.
    pub fn text(&self) -> String {
        self.title.replace('&', "")
    }

    /// The underlined letter: its char index in `text()` and the key.
    pub fn mnemonic(&self) -> Option<(usize, char)> {
        let i = self.title.find('&')?;
        let key = mnemonic(self.title)?;
        Some((self.title[..i].chars().count(), key))
    }
}

/// The bar's menus as they are now: `menus::spec(false)` with the items'
/// enabled and checked state and Open Recent filled in.
pub fn build(state: &MenuState) -> Vec<Menu> {
    fn rows(e: &[Entry], st: &MenuState) -> Vec<Row> {
        e.iter()
            .filter_map(|x| match x {
                Entry::Item(c) => Some(item(*c, st, None)),
                Entry::Check(c) => Some(item(*c, st, Some(st.checked(*c)))),
                Entry::Separator => Some(Row::Separator),
                Entry::Recent => Some(Row::Sub { label: "Open Recent".into(), rows: recent(st) }),
                Entry::Sub(t, v) => Some(Row::Sub { label: (*t).into(), rows: rows(v, st) }),
                // macOS only.
                Entry::MacPredefined(_) => None,
            })
            .collect()
    }
    fn item(c: Cmd, st: &MenuState, check: Option<bool>) -> Row {
        // Checkable items are always enabled (as the native bars build them).
        let enabled = check.is_some() || st.enabled(c);
        Row::Item { cmd: Some(c), label: c.label(), shortcut: c.shortcut(), enabled, check }
    }
    fn recent(st: &MenuState) -> Vec<Row> {
        let mut out: Vec<Row> = if st.recent.is_empty() {
            vec![Row::Item { cmd: None, label: "No recent projects".into(), shortcut: String::new(), enabled: false, check: None }]
        } else {
            st.recent
                .iter()
                .enumerate()
                .map(|(i, t)| {
                    // "name\tfolder": the folder in the shortcut column, as on Windows.
                    let (name, dir) = menus::dark_layout::split_text(t);
                    Row::Item { cmd: Some(Cmd::OpenRecent(i)), label: name.into(), shortcut: dir.into(), enabled: true, check: None }
                })
                .collect()
        };
        out.push(Row::Separator);
        out.push(item(Cmd::ClearRecent, st, None));
        out
    }
    menus::spec(false).into_iter().map(|m| Menu { title: m.title, rows: rows(&m.entries, state) }).collect()
}

/// A key while the bar has the keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    Enter,
    Escape,
    /// F10 or the left Alt alone: leaves the bar.
    Toggle,
    Char(char),
}

/// Where the bar is: which menu is open, the highlighted row, and an open
/// submenu with its highlighted row.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Nav {
    pub menu: Option<usize>,
    pub row: Option<usize>,
    /// The submenu of `row` is open.
    pub sub_open: bool,
    pub sub_row: Option<usize>,
}

fn step(rows: &[Row], from: Option<usize>, down: bool) -> Option<usize> {
    let n = rows.len();
    if n == 0 || !rows.iter().any(Row::selectable) {
        return None;
    }
    let mut i = match (from, down) {
        (Some(i), true) => (i + 1) % n,
        (Some(i), false) => (i + n - 1) % n,
        (None, true) => 0,
        (None, false) => n - 1,
    };
    while !rows[i].selectable() {
        i = if down { (i + 1) % n } else { (i + n - 1) % n };
    }
    Some(i)
}

impl Nav {
    pub fn is_open(&self) -> bool {
        self.menu.is_some()
    }

    pub fn close(&mut self) {
        *self = Nav::default();
    }

    /// Opens menu `i` (wrapping); from the keyboard its first row is highlighted.
    pub fn open(&mut self, menus: &[Menu], i: usize, keyboard: bool) {
        let i = i % menus.len().max(1);
        *self = Nav { menu: Some(i), ..Nav::default() };
        if keyboard {
            self.row = menus.get(i).and_then(|m| step(&m.rows, None, true));
        }
    }

    fn rows<'a>(&self, menus: &'a [Menu]) -> &'a [Row] {
        self.menu.and_then(|m| menus.get(m)).map_or(&[], |m| &m.rows[..])
    }

    fn sub_rows<'a>(&self, menus: &'a [Menu]) -> Option<&'a [Row]> {
        if !self.sub_open {
            return None;
        }
        match self.row.and_then(|r| self.rows(menus).get(r)) {
            Some(Row::Sub { rows, .. }) => Some(rows),
            _ => None,
        }
    }

    /// A press on title `i`: opens it, or closes it if it's the open one.
    pub fn click_title(&mut self, menus: &[Menu], i: usize) {
        if self.menu == Some(i) {
            self.close();
        } else {
            self.open(menus, i, false);
        }
    }

    /// The mouse over title `i`: while a menu is open, that menu opens instead.
    pub fn hover_title(&mut self, menus: &[Menu], i: usize) {
        if self.is_open() && self.menu != Some(i) {
            self.open(menus, i, false);
        }
    }

    /// The mouse over row `r` of the open menu (`None`: off the dropdown).
    /// A submenu row opens its submenu; leaving the dropdown keeps an open
    /// submenu's row highlighted.
    pub fn hover_row(&mut self, menus: &[Menu], r: Option<usize>) {
        match r {
            None => {
                if !self.sub_open {
                    self.row = None;
                }
            }
            Some(r) if self.row == Some(r) => {}
            Some(r) => {
                self.row = Some(r);
                self.sub_open = matches!(self.rows(menus).get(r), Some(Row::Sub { .. }));
                self.sub_row = None;
            }
        }
    }

    /// The mouse over row `r` of the open submenu.
    pub fn hover_sub_row(&mut self, r: Option<usize>) {
        if self.sub_open {
            self.sub_row = r;
        }
    }

    /// The highlighted row runs: an enabled item's command (and the bar
    /// closes), a submenu row opens its submenu, anything else nothing.
    pub fn activate(&mut self, menus: &[Menu]) -> Option<Cmd> {
        let row = match (self.sub_rows(menus), self.sub_row) {
            (Some(rows), Some(r)) => rows.get(r),
            _ => self.row.and_then(|r| self.rows(menus).get(r)),
        };
        match row {
            Some(Row::Item { cmd: Some(c), enabled: true, .. }) => {
                let c = *c;
                self.close();
                Some(c)
            }
            Some(Row::Sub { rows, .. }) if !self.sub_open => {
                self.sub_open = true;
                self.sub_row = step(rows, None, true);
                None
            }
            _ => None,
        }
    }

    /// A key while a menu is open. Returns the command to run, if any.
    pub fn key(&mut self, menus: &[Menu], k: Key) -> Option<Cmd> {
        let m = self.menu?;
        let in_sub = self.sub_open && self.sub_row.is_some();
        match k {
            Key::Escape => {
                if self.sub_open {
                    self.sub_open = false;
                    self.sub_row = None;
                } else {
                    self.close();
                }
            }
            Key::Toggle => self.close(),
            Key::Left => {
                if self.sub_open {
                    self.sub_open = false;
                    self.sub_row = None;
                } else {
                    self.open(menus, m + menus.len() - 1, true);
                }
            }
            Key::Right => {
                let on_sub = matches!(self.row.and_then(|r| self.rows(menus).get(r)), Some(Row::Sub { .. }));
                if on_sub && !in_sub {
                    self.sub_open = false;
                    return self.activate(menus);
                }
                self.open(menus, m + 1, true);
            }
            Key::Up | Key::Down | Key::Home | Key::End => {
                let down = matches!(k, Key::Down | Key::Home);
                let from = |cur: Option<usize>| if matches!(k, Key::Home | Key::End) { None } else { cur };
                if in_sub {
                    let rows = self.sub_rows(menus).unwrap_or(&[]);
                    self.sub_row = step(rows, from(self.sub_row), down);
                } else {
                    let rows = self.rows(menus);
                    self.row = step(rows, from(self.row), down);
                    self.sub_open = false;
                    self.sub_row = None;
                }
            }
            Key::Enter => return self.activate(menus),
            Key::Char(c) => {
                let rows = if in_sub { self.sub_rows(menus).unwrap_or(&[]) } else { self.rows(menus) };
                let keys: Vec<Option<char>> = rows.iter().map(Row::key).collect();
                let hilite = if in_sub { self.sub_row } else { self.row };
                if let Some((r, unique)) = menus::dark_layout::menu_char(&keys, c, hilite) {
                    if in_sub {
                        self.sub_row = Some(r);
                    } else {
                        self.row = Some(r);
                        self.sub_open = false;
                        self.sub_row = None;
                    }
                    if unique {
                        return self.activate(menus);
                    }
                }
            }
        }
        None
    }
}

/// The menu whose underlined letter is `c` (Alt+letter).
pub fn menu_for_letter(menus: &[Menu], c: char) -> Option<usize> {
    let c = c.to_lowercase().next()?;
    menus.iter().position(|m| m.mnemonic().is_some_and(|(_, k)| k == c))
}

// ─────────────────────────────── Geometry ───────────────────────────────

/// Rounds up to the 4 px grid.
fn grid(v: f32) -> f32 {
    (v / 4.0).ceil() * 4.0
}

/// Each title's left edge and width (logical px from the window's left);
/// `measure` gives a text's width at `TEXT_PX`.
pub fn titles(menus: &[Menu], measure: &dyn Fn(&str) -> f32) -> Vec<(f32, f32)> {
    let mut x = BAR_PAD_X;
    menus
        .iter()
        .map(|m| {
            let w = grid(measure(&m.text()) + 2.0 * TITLE_PAD_X);
            let r = (x, w);
            x += w;
            r
        })
        .collect()
}

/// The title under `x` (any `y` inside the bar).
pub fn title_at(titles: &[(f32, f32)], x: f32) -> Option<usize> {
    titles.iter().position(|(l, w)| x >= *l && x < l + w)
}

/// A dropdown's size (logical px).
pub fn size(rows: &[Row], measure: &dyn Fn(&str) -> f32) -> (f32, f32) {
    let check = if rows.iter().any(|r| matches!(r, Row::Item { check: Some(_), .. })) { CHECK_W } else { 0.0 };
    let mut label: f32 = 0.0;
    let mut accel: f32 = 0.0;
    for r in rows {
        label = label.max(measure(r.label()));
        match r {
            Row::Item { shortcut, .. } if !shortcut.is_empty() => accel = accel.max(measure(shortcut)),
            Row::Sub { .. } => accel = accel.max(ARROW_W),
            _ => {}
        }
    }
    let gap = if accel > 0.0 { ACCEL_GAP } else { 0.0 };
    let w = grid(2.0 * PAD + 2.0 * TEXT_X + check + label + gap + accel).max(MIN_W);
    let h = 2.0 * PAD + rows.iter().map(Row::height).sum::<f32>();
    (w, h)
}

/// The top of row `i` from the dropdown's top.
pub fn row_top(rows: &[Row], i: usize) -> f32 {
    PAD + rows.iter().take(i).map(Row::height).sum::<f32>()
}

/// The row at `y` (from the dropdown's top); separators count as none.
pub fn row_at(rows: &[Row], y: f32) -> Option<usize> {
    let mut top = PAD;
    for (i, r) in rows.iter().enumerate() {
        let h = r.height();
        if y >= top && y < top + h {
            return r.selectable().then_some(i);
        }
        top += h;
    }
    None
}

/// A dropdown's rectangle: (left, top, width, height) in window logical px.
pub type Rect = (f32, f32, f32, f32);

pub fn contains(r: Rect, x: f32, y: f32) -> bool {
    x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3
}

/// The open menu's dropdown under its title, moved left to stay inside a
/// window `win` wide and tall.
pub fn dropdown(title: (f32, f32), size: (f32, f32), win: (f32, f32)) -> Rect {
    let x = title.0.min(win.0 - EDGE - size.0).max(0.0);
    (x, BAR_H, size.0, size.1)
}

/// A submenu beside row `row_top` (from the parent's top) of `parent`: to the
/// right, or to the left where the window ends; kept inside it vertically.
pub fn submenu(parent: Rect, row_top: f32, size: (f32, f32), win: (f32, f32)) -> Rect {
    let right = parent.0 + parent.2 - PAD;
    let x = if right + size.0 > win.0 - EDGE { (parent.0 + PAD - size.0).max(0.0) } else { right };
    let y = (parent.1 + row_top - PAD).min(win.1 - EDGE - size.1).max(BAR_H);
    (x, y, size.0, size.1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shortcuts::Action;

    fn menus() -> Vec<Menu> {
        build(&MenuState::default())
    }

    fn idx(m: &[Menu], title: &str) -> usize {
        m.iter().position(|x| x.text() == title).unwrap()
    }

    fn row_of(m: &Menu, c: Cmd) -> usize {
        m.rows.iter().position(|r| matches!(r, Row::Item { cmd: Some(x), .. } if *x == c)).unwrap()
    }

    /// The bar is the Windows bar: the same menus, items and order.
    #[test]
    fn same_menus_as_windows() {
        let m = menus();
        let titles: Vec<String> = m.iter().map(Menu::text).collect();
        assert_eq!(titles, ["File", "Edit", "Create", "View", "Help"]);
        let spec = menus::spec(false);
        for (a, b) in m.iter().zip(&spec) {
            assert_eq!(a.rows.len(), b.entries.len(), "{}", a.title);
        }
        // Every command of the spec is reachable here.
        fn cmds(rows: &[Row], out: &mut Vec<Cmd>) {
            for r in rows {
                match r {
                    Row::Item { cmd: Some(c), .. } if !matches!(c, Cmd::ClearRecent | Cmd::OpenRecent(_)) => out.push(*c),
                    Row::Sub { rows, .. } => cmds(rows, out),
                    _ => {}
                }
            }
        }
        let mut got = Vec::new();
        for x in &m {
            cmds(&x.rows, &mut got);
        }
        assert_eq!(got, menus::commands(&spec));
        // Mnemonics: Alt+F/E/C/V/H.
        for (t, c) in [("File", 'f'), ("Edit", 'e'), ("Create", 'c'), ("View", 'v'), ("Help", 'h')] {
            assert_eq!(menu_for_letter(&m, c), Some(idx(&m, t)));
            assert_eq!(m[idx(&m, t)].mnemonic(), Some((0, c)));
        }
        assert_eq!(menu_for_letter(&m, 'F'), Some(0));
        assert_eq!(menu_for_letter(&m, 'q'), None);
        assert!(SHOWN == cfg!(all(feature = "menus", not(any(windows, target_os = "macos")))));
        assert_eq!(height(), if SHOWN { BAR_H } else { 0.0 });
    }

    /// MN-04, MN-06: greyed and checked items follow the state; shortcuts
    /// are the table's.
    #[test]
    fn rows_follow_the_state() {
        let m = menus();
        let edit = &m[idx(&m, "Edit")];
        let paste = &edit.rows[row_of(edit, Cmd::Action(Action::Paste))];
        assert!(matches!(paste, Row::Item { enabled: false, .. }));
        let undo = &edit.rows[row_of(edit, Cmd::Action(Action::Undo))];
        assert!(matches!(undo, Row::Item { enabled: false, shortcut, .. } if *shortcut == crate::shortcuts::label(Action::Undo)));
        let st = MenuState { can_paste: true, browser: true, recent: vec!["a.cartwave\t/x".into()], ..Default::default() };
        let m2 = build(&st);
        let edit = &m2[idx(&m2, "Edit")];
        assert!(matches!(&edit.rows[row_of(edit, Cmd::Action(Action::Paste))], Row::Item { enabled: true, .. }));
        let view = &m2[idx(&m2, "View")];
        assert!(matches!(&view.rows[row_of(view, Cmd::Action(Action::ToggleBrowser))], Row::Item { check: Some(true), .. }));
        assert!(matches!(&view.rows[row_of(view, Cmd::Action(Action::Follow))], Row::Item { check: Some(false), .. }));
        // Open Recent: empty, then one project and an enabled Clear Menu.
        let recent = |m: &[Menu]| match &m[0].rows[2] {
            Row::Sub { label, rows } if label == "Open Recent" => rows.clone(),
            r => panic!("{r:?}"),
        };
        let empty = recent(&m);
        assert!(matches!(&empty[0], Row::Item { cmd: None, enabled: false, .. }));
        assert!(matches!(empty.last(), Some(Row::Item { cmd: Some(Cmd::ClearRecent), enabled: false, .. })));
        let one = recent(&m2);
        assert_eq!(one[0], Row::Item { cmd: Some(Cmd::OpenRecent(0)), label: "a.cartwave".into(), shortcut: "/x".into(), enabled: true, check: None });
        assert!(matches!(one.last(), Some(Row::Item { cmd: Some(Cmd::ClearRecent), enabled: true, .. })));
    }

    /// The mouse: a press opens and closes, hovering switches, a release on
    /// an item runs it, a disabled item is inert, submenus open on hover.
    #[test]
    fn mouse_navigation() {
        let m = menus();
        let mut n = Nav::default();
        n.hover_title(&m, 1);
        assert!(!n.is_open(), "hovering alone opens nothing");
        n.click_title(&m, 0);
        assert_eq!((n.menu, n.row), (Some(0), None));
        n.hover_title(&m, 3);
        assert_eq!(n.menu, Some(3));
        n.click_title(&m, 3);
        assert!(!n.is_open(), "a second press closes");
        // Edit ▸ Undo is disabled: inert, the menu stays open.
        let e = idx(&m, "Edit");
        n.click_title(&m, e);
        n.hover_row(&m, Some(row_of(&m[e], Cmd::Action(Action::Undo))));
        assert_eq!(n.activate(&m), None);
        assert!(n.is_open());
        // File ▸ New runs and closes.
        n.open(&m, 0, false);
        n.hover_row(&m, Some(0));
        assert_eq!(n.activate(&m), Some(Cmd::Action(Action::New)));
        assert!(!n.is_open());
        // File ▸ Import ▸ opens on hover; its rows run.
        n.open(&m, 0, false);
        let imp = m[0].rows.iter().position(|r| r.label() == "Import").unwrap();
        n.hover_row(&m, Some(imp));
        assert!(n.sub_open);
        n.hover_row(&m, None);
        assert_eq!((n.row, n.sub_open), (Some(imp), true), "leaving for the submenu keeps it");
        n.hover_sub_row(Some(0));
        assert_eq!(n.activate(&m), Some(Cmd::ImportMidi));
        // Hovering another row closes the submenu.
        n.open(&m, 0, false);
        n.hover_row(&m, Some(imp));
        n.hover_row(&m, Some(0));
        assert!(!n.sub_open);
    }

    /// MN-01: the keys, as on Windows.
    #[test]
    fn key_navigation() {
        let m = menus();
        let mut n = Nav::default();
        assert_eq!(n.key(&m, Key::Down), None, "no menu, no keys");
        n.open(&m, menu_for_letter(&m, 'f').unwrap(), true);
        assert_eq!((n.menu, n.row), (Some(0), Some(0)), "Alt+F: File, New highlighted");
        n.key(&m, Key::Down);
        assert_eq!(n.row, Some(1));
        n.key(&m, Key::Up);
        n.key(&m, Key::Up);
        assert_eq!(n.row, Some(m[0].rows.len() - 1), "wraps to Exit");
        assert!(matches!(&m[0].rows[m[0].rows.len() - 1], Row::Item { cmd: Some(Cmd::Action(Action::Quit)), .. }));
        // Down skips separators: Open Recent → Save.
        n.open(&m, 0, true);
        n.key(&m, Key::Down);
        n.key(&m, Key::Down);
        assert_eq!(n.row, Some(2));
        n.key(&m, Key::Down);
        assert!(matches!(&m[0].rows[n.row.unwrap()], Row::Item { cmd: Some(Cmd::Action(Action::Save)), .. }));
        // Right on Open Recent opens it (its first row highlighted), Left closes it.
        n.open(&m, 0, true);
        n.key(&m, Key::Down);
        n.key(&m, Key::Down);
        n.key(&m, Key::Right);
        assert_eq!((n.menu, n.sub_open, n.sub_row), (Some(0), true, Some(0)));
        n.key(&m, Key::Down);
        assert_eq!(n.sub_row, Some(2), "skips the separator to Clear Menu");
        assert_eq!(n.key(&m, Key::Enter), None, "Clear Menu is greyed with no history");
        n.key(&m, Key::Left);
        assert_eq!((n.sub_open, n.row), (false, Some(2)));
        // Right elsewhere: the next menu; Left from the first wraps to Help.
        n.key(&m, Key::Up);
        n.key(&m, Key::Right);
        assert_eq!((n.menu, n.row), (Some(1), Some(0)));
        n.open(&m, 0, true);
        n.key(&m, Key::Left);
        assert_eq!(n.menu, Some(m.len() - 1));
        // Enter runs; Escape closes a submenu first, then the menu.
        n.open(&m, 0, true);
        assert_eq!(n.key(&m, Key::Enter), Some(Cmd::Action(Action::New)));
        assert!(!n.is_open());
        n.open(&m, 0, true);
        n.key(&m, Key::Down);
        n.key(&m, Key::Down);
        n.key(&m, Key::Right);
        n.key(&m, Key::Escape);
        assert!(n.is_open() && !n.sub_open);
        n.key(&m, Key::Escape);
        assert!(!n.is_open());
        // Letters pick rows: Help ▸ K runs Keyboard Shortcuts.
        n.open(&m, idx(&m, "Help"), true);
        assert_eq!(n.key(&m, Key::Char('k')), Some(Cmd::ShortcutSheet));
        // F10 leaves the bar.
        n.open(&m, 0, true);
        n.key(&m, Key::Toggle);
        assert!(!n.is_open());
        // Home / End.
        n.open(&m, 0, true);
        n.key(&m, Key::End);
        assert_eq!(n.row, Some(m[0].rows.len() - 1));
        n.key(&m, Key::Home);
        assert_eq!(n.row, Some(0));
    }

    /// The bar and its dropdowns on the 4 px grid, inside the window.
    #[test]
    fn geometry() {
        let m = menus();
        let measure = |s: &str| 7.0 * s.chars().count() as f32;
        let t = titles(&m, &measure);
        assert_eq!(t[0], (BAR_PAD_X, 44.0), "File: 28 + 16");
        for (i, (x, w)) in t.iter().enumerate() {
            assert_eq!((x % 4.0, w % 4.0), (0.0, 0.0));
            assert_eq!(title_at(&t, x + 1.0), Some(i));
        }
        assert_eq!(title_at(&t, 2.0), None);
        for d in [BAR_H, BAR_PAD_X, TITLE_PAD_X, TITLE_INSET_Y, ROW_H, SEP_H, PAD, TEXT_X, CHECK_W, ACCEL_GAP, ARROW_W, MIN_W, EDGE] {
            assert_eq!(d % 4.0, 0.0, "{d}");
        }
        for x in &m {
            let (w, h) = size(&x.rows, &measure);
            assert_eq!(w % 4.0, 0.0);
            assert!(w >= MIN_W);
            assert_eq!(h, 2.0 * PAD + x.rows.iter().map(Row::height).sum::<f32>());
            // Each row is found at its own top.
            for (i, r) in x.rows.iter().enumerate() {
                let y = row_top(&x.rows, i) + 1.0;
                assert_eq!(row_at(&x.rows, y), r.selectable().then_some(i));
            }
        }
        // A wide label and a shortcut widen the dropdown.
        let rows = vec![Row::Item { cmd: None, label: "x".repeat(40), shortcut: "Ctrl+S".into(), enabled: true, check: Some(true) }];
        assert_eq!(size(&rows, &measure).0, grid(8.0 + 24.0 + 16.0 + 280.0 + 32.0 + 42.0));
        // Near the right edge the dropdown moves left; a submenu flips left
        // and stays above the bottom.
        let win = (600.0, 400.0);
        let d = dropdown((560.0, 40.0), (200.0, 300.0), win);
        assert_eq!(d, (396.0, BAR_H, 200.0, 300.0));
        assert!(d.0 + d.2 <= win.0 - EDGE);
        let s = submenu(d, 280.0, (200.0, 100.0), win);
        assert!(s.0 + s.2 <= d.0 + PAD && s.1 + s.3 <= win.1 - EDGE, "{s:?}");
        let s = submenu((0.0, BAR_H, 200.0, 300.0), 40.0, (200.0, 100.0), win);
        assert_eq!(s, (196.0, BAR_H + 36.0, 200.0, 100.0));
        assert!(contains(s, 196.0, 64.0) && !contains(s, 396.0, 64.0));
    }
}
