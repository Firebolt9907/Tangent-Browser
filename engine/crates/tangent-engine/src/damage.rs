//! Coarse page-level damage tracking. Blitz tracks fine-grained per-node style/layout damage
//! internally; this layer only answers "does the host need to schedule a frame at all, and does
//! that frame need a restyle/relayout or only a repaint (scroll)?".

use std::ops::{BitOr, BitOrAssign};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Damage(u8);

impl Damage {
    pub const STYLE: Damage = Damage(1 << 0);
    pub const LAYOUT: Damage = Damage(1 << 1);
    pub const PAINT: Damage = Damage(1 << 2);
    /// Only the root scroll offset changed: the retained frame can be shifted.
    pub const SCROLL: Damage = Damage(1 << 3);
    pub const ALL: Damage = Damage(0b111);

    pub const fn empty() -> Self {
        Damage(0)
    }
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }
    pub const fn intersects(self, other: Damage) -> bool {
        self.0 & other.0 != 0
    }
    pub fn remove(&mut self, other: Damage) {
        self.0 &= !other.0;
    }
}

impl BitOr for Damage {
    type Output = Damage;
    fn bitor(self, rhs: Damage) -> Damage {
        Damage(self.0 | rhs.0)
    }
}

impl BitOrAssign for Damage {
    fn bitor_assign(&mut self, rhs: Damage) {
        self.0 |= rhs.0;
    }
}
