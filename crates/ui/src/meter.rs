//! The meter map (batch 5 spec §1, §2; signed d-2026-12-10-22): the song's
//! time signature and its changes, and how they count the song's ticks into
//! bars and beats.
//!
//! Every position stays a tick (960 to the quarter note, whatever the
//! meter), so **changing the map never moves a tick**: it never changes what
//! plays, what exports or what the checker says. It changes only how time is
//! counted: bar numbers, where bar lines fall, and what "a bar" means for
//! snapping. A 4/4 map with no changes gives exactly the 4/4 numbers
//! Cartwave always had.
//!
//! - **A bar** lasts `numerator × 4 / denominator` quarter notes (4/4 = 3840
//!   ticks, 3/4 = 2880, 6/8 = 2880, 7/8 = 3360). Denominators are 1, 2, 4, 8
//!   or 16, as Live (manual 6.5), so a bar is always whole ticks.
//! - **A beat** is the denominator's note: 6/8 has six eighth-note beats.
//! - **Bars count on** through every change (spec Q1 a): each change starts
//!   a new bar at beat 1. A change that lands mid-bar leaves that bar short
//!   (Q2 a, as Live 6.5); the short bar keeps its own number.
//! - The song's own signature is the bar-1 marker: it holds from tick 0 and
//!   is never moved or removed, only edited. Changes sit at ticks after 0;
//!   two never share a tick (a new one at a taken tick replaces it).
//!
//! Lookups are binary searches over the changes (spec §7, "Speed"). Before
//! tick 0 (a drag left of the song's start) the song's signature is counted
//! backwards, so rounding there is what it always was in 4/4.

use crate::state::PPQ;

/// The denominators a time signature may have (Live 6.5).
pub const DENOMINATORS: [u8; 5] = [1, 2, 4, 8, 16];
/// The largest numerator (one or two digits, Live 6.5).
pub const MAX_NUMERATOR: u8 = 99;

/// A time signature: beats in a bar over the beat's note.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Sig {
    num: u8,
    den: u8,
}

impl Sig {
    /// 4/4: every song's signature until it is changed.
    pub const FOUR_FOUR: Sig = Sig { num: 4, den: 4 };

    /// `num`/`den`, if it is one Cartwave accepts (1-99 over 1, 2, 4, 8, 16).
    pub fn new(num: u8, den: u8) -> Option<Sig> {
        ((1..=MAX_NUMERATOR).contains(&num) && DENOMINATORS.contains(&den)).then_some(Sig { num, den })
    }

    pub fn num(self) -> u8 {
        self.num
    }

    pub fn den(self) -> u8 {
        self.den
    }

    /// A beat's length in ticks (the denominator's note).
    pub fn beat_ticks(self) -> u32 {
        PPQ * 4 / self.den as u32
    }

    /// A whole bar's length in ticks.
    pub fn bar_ticks(self) -> u32 {
        self.beat_ticks() * self.num as u32
    }

    /// Typed text: two numbers separated by a slash, comma, period or spaces
    /// ("3/4", "3 4", "6,8"; Live 6.5). Anything else, or a signature out of
    /// range, is `None`.
    pub fn parse(text: &str) -> Option<Sig> {
        let mut parts = text.trim().split(|c: char| c == '/' || c == ',' || c == '.' || c.is_whitespace()).filter(|s| !s.is_empty());
        let (n, d) = (parts.next()?, parts.next()?);
        if parts.next().is_some() || n.len() > 2 || d.len() > 2 {
            return None;
        }
        Sig::new(n.parse().ok()?, d.parse().ok()?)
    }

    /// "3/4" (also how the project file writes it).
    pub fn text(self) -> String {
        format!("{}/{}", self.num, self.den)
    }
}

impl Default for Sig {
    fn default() -> Self {
        Self::FOUR_FOUR
    }
}

/// A time signature change: from `tick` on, bars are `sig`'s.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Change {
    pub tick: u32,
    pub sig: Sig,
}

/// One bar of the map.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bar {
    /// Its number, counting from 1 (bars before tick 0 count 0, -1 …).
    pub number: i64,
    /// Its first tick (negative only before the song's start).
    pub start: i64,
    /// Its length in ticks: the signature's whole bar, or less when a change
    /// cuts it short.
    pub len: u32,
    /// Its signature.
    pub sig: Sig,
}

impl Bar {
    /// The tick after its last.
    pub fn end(&self) -> i64 {
        self.start + self.len as i64
    }

    /// Whether a change cuts it short.
    pub fn is_short(&self) -> bool {
        self.len < self.sig.bar_ticks()
    }
}

/// A place in bars and beats, as the clock reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    /// The bar's number, from 1.
    pub bar: i64,
    /// The beat in the bar, from 1 (the denominator's note).
    pub beat: u32,
    /// Ticks past that beat's start.
    pub ticks: u32,
    /// The signature in force.
    pub sig: Sig,
}

/// The song's signature and its changes. Fields are private so the changes
/// stay sorted, after tick 0 and one per tick, and the bar counts stay in
/// step with them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MeterMap {
    song: Sig,
    changes: Vec<Change>,
    /// The number (from 1) of the first bar of each change's span.
    first_bar: Vec<i64>,
}

impl Default for MeterMap {
    fn default() -> Self {
        Self::new(Sig::FOUR_FOUR, Vec::new())
    }
}

impl MeterMap {
    /// A map from the song's signature and changes in any order: a change at
    /// tick 0 becomes the song's signature, and of two at one tick the later
    /// in the list wins (as MIDI files are read, spec §7).
    pub fn new(song: Sig, changes: Vec<Change>) -> Self {
        let mut m = Self { song, changes: Vec::with_capacity(changes.len()), first_bar: Vec::new() };
        for c in changes {
            m.put(c);
        }
        m.recount();
        m
    }

    /// The song's own signature (the bar-1 marker).
    pub fn song(&self) -> Sig {
        self.song
    }

    /// The changes after tick 0, in time order.
    pub fn changes(&self) -> &[Change] {
        &self.changes
    }

    /// 4/4 with no changes: the map every song had before format 15, and
    /// the one a project needs no format 15 for.
    pub fn is_four_four(&self) -> bool {
        self.song == Sig::FOUR_FOUR && self.changes.is_empty()
    }

    /// Sets the song's own signature.
    pub fn set_song(&mut self, sig: Sig) {
        self.song = sig;
        self.recount();
    }

    /// Adds a change (at tick 0: sets the song's signature); one already at
    /// that tick is replaced.
    pub fn insert(&mut self, c: Change) {
        self.put(c);
        self.recount();
    }

    /// Removes the change at `tick`; false if there is none (the song's own
    /// signature at tick 0 can't be removed).
    pub fn remove(&mut self, tick: u32) -> bool {
        let Ok(i) = self.changes.binary_search_by_key(&tick, |c| c.tick) else { return false };
        self.changes.remove(i);
        self.recount();
        true
    }

    /// Changes the signature in force at `tick` (the change at or before it,
    /// or the song's): the METER cell's edit, which never adds a change.
    pub fn set_in_force(&mut self, tick: u32, sig: Sig) {
        match self.span_of(tick as i64) {
            0 => self.song = sig,
            i => self.changes[i - 1].sig = sig,
        }
        self.recount();
    }

    /// The signature in force at `tick`.
    pub fn sig_at(&self, tick: i64) -> Sig {
        self.span(self.span_of(tick)).1
    }

    /// The bar `tick` is in.
    pub fn bar_at(&self, tick: i64) -> Bar {
        let i = self.span_of(tick);
        let (start, sig, end) = self.span(i);
        let len = sig.bar_ticks() as i64;
        let k = (tick - start).div_euclid(len);
        let bar_start = start + k * len;
        let bar_len = end.map_or(len, |e| len.min(e - bar_start));
        Bar { number: self.first_bar[i] + k, start: bar_start, len: bar_len as u32, sig }
    }

    /// Bar `number` (from 1; numbers below 1 count back from the song's start
    /// in its own signature).
    pub fn bar(&self, number: i64) -> Bar {
        let i = self.first_bar.partition_point(|&b| b <= number).saturating_sub(1);
        let (start, sig, end) = self.span(i);
        let len = sig.bar_ticks() as i64;
        let bar_start = start + (number - self.first_bar[i]) * len;
        let bar_len = end.map_or(len, |e| len.min(e - bar_start));
        Bar { number, start: bar_start, len: bar_len as u32, sig }
    }

    /// Where bar `number` starts.
    pub fn bar_start(&self, number: i64) -> i64 {
        self.bar(number).start
    }

    /// Bars, beats and ticks at `tick`.
    pub fn place(&self, tick: i64) -> Place {
        let b = self.bar_at(tick);
        let beat = b.sig.beat_ticks() as i64;
        let into = tick - b.start;
        Place { bar: b.number, beat: (into / beat) as u32 + 1, ticks: (into % beat) as u32, sig: b.sig }
    }

    /// The bar line nearest `tick`: Snap to Bar. On a tie, the later line
    /// (as the fixed grids round).
    pub fn round_to_bar(&self, tick: i64) -> i64 {
        let b = self.bar_at(tick);
        if 2 * (tick - b.start) >= b.len as i64 {
            b.end()
        } else {
            b.start
        }
    }

    /// The bar line at or before `tick`.
    pub fn floor_to_bar(&self, tick: i64) -> i64 {
        self.bar_at(tick).start
    }

    /// The bars that start in `from..to`, in order.
    pub fn bars(&self, from: i64, to: i64) -> impl Iterator<Item = Bar> + '_ {
        let first = self.bar_at(from);
        let mut next = if first.start < from { first.number + 1 } else { first.number };
        std::iter::from_fn(move || {
            let b = self.bar(next);
            next += 1;
            (b.start < to).then_some(b)
        })
    }

    /// The beat lines in `from..to` (bar lines included), in order.
    pub fn beats(&self, from: i64, to: i64) -> impl Iterator<Item = i64> + '_ {
        self.bars(self.floor_to_bar(from), to).flat_map(move |b| {
            let step = b.sig.beat_ticks() as usize;
            (b.start..b.end()).step_by(step).filter(move |&t| t >= from && t < to)
        })
    }

    /// The bars a change cuts short, in order.
    pub fn short_bars(&self) -> Vec<Bar> {
        self.changes.iter().map(|c| self.bar_at(c.tick as i64 - 1)).filter(Bar::is_short).collect()
    }

    // ── inside ──

    fn put(&mut self, c: Change) {
        if c.tick == 0 {
            self.song = c.sig;
            return;
        }
        match self.changes.binary_search_by_key(&c.tick, |x| x.tick) {
            Ok(i) => self.changes[i] = c,
            Err(i) => self.changes.insert(i, c),
        }
    }

    /// The span `tick` is in: 0 is the song's own (and everything before
    /// tick 0), `i` the span of change `i - 1`.
    fn span_of(&self, tick: i64) -> usize {
        self.changes.partition_point(|c| (c.tick as i64) <= tick)
    }

    /// Span `i`'s start, signature and end (`None`: it runs on forever).
    fn span(&self, i: usize) -> (i64, Sig, Option<i64>) {
        let end = self.changes.get(i).map(|c| c.tick as i64);
        match i {
            0 => (0, self.song, end),
            _ => {
                let c = self.changes[i - 1];
                (c.tick as i64, c.sig, end)
            }
        }
    }

    fn recount(&mut self) {
        self.first_bar.clear();
        let mut n = 1i64;
        for i in 0..=self.changes.len() {
            self.first_bar.push(n);
            if let (start, sig, Some(end)) = self.span(i) {
                let len = sig.bar_ticks() as i64;
                n += (end - start + len - 1) / len;
            }
        }
    }
}

#[cfg(test)]
#[path = "meter_tests.rs"]
mod tests;
