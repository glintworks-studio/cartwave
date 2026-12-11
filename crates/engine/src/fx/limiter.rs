//! Limiter (batch 4; the reference manual, 29.24 Limiter). A pass-through stub
//! until DC11 fills it in: it has no parameters yet and leaves the signal
//! as it is. DC11 owns this file: its parameter list (`PARAMS`, in the
//! order automation and the UI index them), its buffers (allocated in
//! `new`, on the UI thread, sized for `MAX_RATE`) and its sound.

use super::{Block, Fx, ParamSpec};

/// The parameters, in their units (none yet).
pub const PARAMS: &[ParamSpec] = &[];

#[derive(Clone, Debug)]
pub struct Limiter {
    rate: f64,
}

impl Limiter {
    /// UI thread: every buffer is allocated here, sized for `super::MAX_RATE`.
    pub fn new(rate: f64) -> Self {
        Self { rate }
    }

    pub fn sample_rate(&self) -> f64 {
        self.rate
    }
}

impl Fx for Limiter {
    fn params(&self) -> &'static [ParamSpec] {
        PARAMS
    }

    fn set_sample_rate(&mut self, rate: f64) {
        self.rate = rate;
    }

    fn reset(&mut self) {}

    fn process(&mut self, _: &Block, _: &mut [f32], _: &mut [f32]) {}
}
