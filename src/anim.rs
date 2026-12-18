//! Motion tokens and helpers.
//!
//! All motion is spring-based (rust-glass's model) and every helper takes the
//! Reduce motion setting: when it is on, values jump instead of moving.
//! Tokens: fast 120 ms, base 200 ms, slow 320 ms. The `Tuning::response` is
//! the spring's period, so the tokens map directly to response seconds;
//! damping is 1.0 for fades.

use rust_glass::animation::Tuning;
use rust_glass::context::{Context, Id};

/// Hover/press tints, small fades.
pub const FAST: Tuning = Tuning::new(0.14, 1.0);
/// Page transitions, larger movement.
pub const SLOW: Tuning = Tuning::new(0.32, 0.92);

/// Motion helper for one frame.
#[derive(Clone, Copy, Debug)]
pub struct Motion {
    pub reduce: bool,
}

impl Motion {
    pub fn new(reduce: bool) -> Self {
        Self { reduce }
    }

    /// Animate a value, honoring Reduce motion (instant when reduced).
    pub fn value(&self, ctx: &mut Context, id: Id, target: f32, tuning: Tuning) -> f32 {
        if self.reduce {
            target
        } else {
            ctx.animate(id, target, tuning)
        }
    }
}
