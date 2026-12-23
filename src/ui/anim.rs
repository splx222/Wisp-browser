//! Motion. Everything that moves is a critically damped spring: it starts and stops softly, never
//! overshoots, and can be sent somewhere else halfway without a jump.
//!
//! Drawing stays immediate. A draw function asks its window's `Table` for a value ("how far is
//! this button's highlight?") and names the target; the table moves the value there frame by frame.
#![forbid(unsafe_code)]

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// Windows' "Animation effects" switch is off: everything goes straight to its target.
pub static STILL: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug)]
pub struct Spring {
    pub x: f32,
    pub to: f32,
    v: f32,
    /// Closer than this counts as there.
    near: f32,
    speed: f32,
}

impl Spring {
    pub const fn new(x: f32, near: f32, speed: f32) -> Spring {
        Spring { x, to: x, v: 0.0, near, speed }
    }
    /// A length or position in 96-DPI units.
    pub const fn length(x: f32) -> Spring {
        Spring::new(x, 0.2, 26.0)
    }
    /// A share from 0 to 1.
    pub const fn part(x: f32) -> Spring {
        Spring::new(x, 0.004, 26.0)
    }
    pub const fn speed(self, speed: f32) -> Spring {
        Spring { speed, ..self }
    }
    pub fn done(&self) -> bool {
        self.x == self.to && self.v == 0.0
    }
    pub fn snap(&mut self, to: f32) {
        (self.x, self.to, self.v) = (to, to, 0.0);
    }
    /// Sets the target, at once if motion is switched off.
    pub fn go(&mut self, to: f32) {
        self.to = to;
        if STILL.load(Relaxed) {
            self.snap(to);
        }
    }
    /// Moves on by `dt` seconds. Returns whether anything changed.
    pub fn step(&mut self, dt: f32) -> bool {
        if self.done() {
            return false;
        }
        // The exact solution, so the frame rate doesn't change the path.
        let d = self.x - self.to;
        let c = self.v + self.speed * d;
        let e = (-self.speed * dt).exp();
        self.x = self.to + (d + c * dt) * e;
        self.v = (self.v - self.speed * c * dt) * e;
        if (self.x - self.to).abs() < self.near && self.v.abs() < self.near * 40.0 {
            self.snap(self.to);
        }
        true
    }
}

/// What a value in a table is for.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Key {
    X,
    Y,
    W,
    H,
    /// Being there at all: 0 is gone.
    Show,
    Hover,
    Select,
    /// Colour instead of grey.
    Colour,
    Opacity,
    /// Title and icon instead of the icon alone.
    Wide,
    /// Picture instead of the letter tile.
    Picture,
    /// A tile behind a favicon that would be lost on the theme's background.
    Tile,
    Badge(u8),
    /// From an old text to a new one.
    Swap,
}

impl Key {
    fn spring(self, x: f32) -> Spring {
        match self {
            Key::X | Key::Y | Key::W | Key::H => Spring::length(x).speed(30.0),
            Key::Hover => Spring::part(x).speed(48.0),
            _ => Spring::part(x).speed(34.0),
        }
    }
}

/// Turns anything hashable into an id for a table.
pub fn id(v: impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    v.hash(&mut h);
    h.finish()
}

struct Val {
    s: Spring,
    used: bool,
}

/// The moving values of one window, or one part of it.
pub struct Table {
    vals: RefCell<HashMap<(Key, u64), Val>>,
    texts: RefCell<HashMap<u64, (String, String)>>,
    busy: Cell<bool>,
    /// Nothing was drawn yet, so nothing has a place to come from.
    first: Cell<bool>,
    /// Places and sizes go straight to their targets in the next frame, e.g. while the window is
    /// resized. Fades carry on.
    pub snap: Cell<bool>,
    /// Anything new is simply there, e.g. a tab that scrolls into view.
    pub jump: Cell<bool>,
}

impl Default for Table {
    fn default() -> Table {
        Table { vals: RefCell::default(), texts: RefCell::default(), busy: Cell::new(false), first: Cell::new(true), snap: Cell::new(false), jump: Cell::new(false) }
    }
}

impl Table {
    /// The value now, on its way to `to`. Something new is simply there.
    pub fn ease(&self, k: Key, id: u64, to: f32) -> f32 {
        self.ease_from(k, id, to, to)
    }
    /// The same, but something new starts at `from`.
    pub fn ease_from(&self, k: Key, id: u64, to: f32, from: f32) -> f32 {
        let mut m = self.vals.borrow_mut();
        let there = self.first.get() || self.jump.get();
        let v = m.entry((k, id)).or_insert_with(|| Val { s: k.spring(if there { to } else { from }), used: true });
        v.used = true;
        v.s.to = to;
        let place = matches!(k, Key::X | Key::Y | Key::W | Key::H);
        if (place && self.snap.get()) || STILL.load(Relaxed) {
            v.s.snap(to);
        }
        if !v.s.done() {
            self.busy.set(true);
        }
        v.s.x
    }
    /// A switch between off and on. Costs nothing while it's off.
    pub fn on(&self, k: Key, id: u64, on: bool) -> f32 {
        if !on && !self.vals.borrow().contains_key(&(k, id)) {
            return 0.0;
        }
        let x = self.ease_from(k, id, if on { 1.0 } else { 0.0 }, 0.0);
        if !on && x == 0.0 {
            self.vals.borrow_mut().remove(&(k, id));
        }
        x
    }
    pub fn has(&self, k: Key, id: u64) -> bool {
        self.vals.borrow().contains_key(&(k, id))
    }
    /// Holds a value where it is and returns it, for something on its way out.
    pub fn hold(&self, k: Key, id: u64) -> Option<f32> {
        let mut m = self.vals.borrow_mut();
        let v = m.get_mut(&(k, id))?;
        v.used = true;
        Some(v.s.x)
    }
    /// Puts a value somewhere, e.g. under the pointer. It moves on from there.
    pub fn put(&self, k: Key, id: u64, x: f32) {
        if let Some(v) = self.vals.borrow_mut().get_mut(&(k, id)) {
            v.s.snap(x);
        }
    }
    /// The text shown before `now` and how far the change is, while it lasts.
    pub fn swap(&self, id: u64, now: &str) -> Option<(String, f32)> {
        let mut m = self.texts.borrow_mut();
        let known = m.contains_key(&id);
        let t = m.entry(id).or_insert_with(|| (String::new(), now.into()));
        if t.1 != now {
            t.0 = std::mem::replace(&mut t.1, now.into());
            self.vals.borrow_mut().remove(&(Key::Swap, id));
        }
        let x = self.ease_from(Key::Swap, id, 1.0, if known { 0.0 } else { 1.0 });
        (x < 1.0).then(|| (t.0.clone(), x))
    }

    /// Something still moves.
    pub fn busy(&self) -> bool {
        self.busy.get()
    }
    /// Moves everything on. Returns whether the window needs painting.
    pub fn step(&self, dt: f32) -> bool {
        if !self.busy.replace(false) {
            return false;
        }
        for v in self.vals.borrow_mut().values_mut() {
            v.s.step(dt);
        }
        true
    }
    /// After painting: forgets what wasn't drawn any more.
    pub fn sweep(&self) {
        let mut vals = self.vals.borrow_mut();
        vals.retain(|_, v| std::mem::replace(&mut v.used, false));
        self.texts.borrow_mut().retain(|k, _| vals.contains_key(&(Key::Swap, *k)));
        self.first.set(false);
        self.snap.set(false);
    }
    pub fn clear(&self) {
        self.vals.borrow_mut().clear();
        self.texts.borrow_mut().clear();
        self.first.set(true);
    }
}

pub fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn springs_arrive_without_overshoot() {
        let mut s = Spring::length(0.0);
        s.go(100.0);
        let (mut last, mut n) = (0.0, 0);
        while s.step(1.0 / 60.0) {
            assert!(s.x >= last && s.x <= 100.0);
            (last, n) = (s.x, n + 1);
        }
        assert!(s.done() && (12..30).contains(&n), "{n} frames");
    }

    #[test]
    fn frame_rate_does_not_change_the_path() {
        let (mut a, mut b) = (Spring::length(0.0), Spring::length(0.0));
        a.go(100.0);
        b.go(100.0);
        (0..4).for_each(|_| _ = a.step(0.01));
        b.step(0.04);
        assert!((a.x - b.x).abs() < 0.01);
    }

    #[test]
    fn neighbours_stay_gapless() {
        // Two touching tabs whose targets change halfway: the second starts where the first ends.
        let t = Table::default();
        let at = |w: f32| (t.ease(Key::X, 1, 0.0), t.ease(Key::W, 1, w), t.ease(Key::X, 2, w), t.ease(Key::W, 2, w));
        at(200.0);
        t.sweep();
        for (i, w) in [120.0, 120.0, 120.0, 180.0, 180.0, 90.0, 90.0, 90.0].into_iter().enumerate() {
            let (x1, w1, x2, _) = at(w);
            assert!((x1 + w1 - x2).abs() < 0.01, "frame {i}");
            t.step(0.016);
        }
    }

    #[test]
    fn tables_forget_what_is_gone() {
        let t = Table::default();
        assert_eq!(t.on(Key::Hover, 5, false), 0.0);
        t.ease(Key::X, 1, 3.0);
        t.sweep();
        assert_eq!(t.on(Key::Hover, 5, true), 0.0);
        assert!(t.busy() && t.step(0.02));
        assert!(t.on(Key::Hover, 5, true) > 0.0);
        t.sweep();
        assert_eq!(t.hold(Key::X, 1), None);
    }
}
