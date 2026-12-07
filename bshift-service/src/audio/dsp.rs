//! Will have all the filtering and stuff
//!

pub const MIN_HZ: f32 = 20.0;
const MAX_HZ: f32 = 20_000.0;

use fundsp::{
    filter::Lowpole,
    prelude32::{U1, lowpass_hz},
    prelude64::{An, AudioNode, AudioUnit},
    svf::{FixedSvf, LowpassMode},
};

pub struct LowpassFilter {
    left: An<FixedSvf<f32, LowpassMode<f32>>>,
    right: An<FixedSvf<f32, LowpassMode<f32>>>,
}

impl LowpassFilter {
    pub fn new(sample_rate: f64, cutoff_hz: f32) -> Self {
        let q = std::f32::consts::FRAC_1_SQRT_2;
        let mut left = lowpass_hz(cutoff_hz, q);
        let mut right = lowpass_hz(cutoff_hz, q);
        left.set_sample_rate(sample_rate);
        right.set_sample_rate(sample_rate);

        Self { left, right }
    }

    pub fn set_filter_level(&mut self, cutoff: f32) {
        let cutoff = cutoff.clamp(MIN_HZ, MAX_HZ);
        self.left.set_cutoff(cutoff);
        self.right.set_cutoff(cutoff);
    }

    pub fn process_stereo_samples(&mut self, samples: &mut [f32]) {
        for frame in samples.as_chunks_mut::<2>().0 {
            frame[0] = self.left.filter_mono(frame[0]);
            frame[1] = self.right.filter_mono(frame[1]);
        }
    }
}

pub fn rpm_to_cutoff_hz(rpm: f64, idle_rpm: f64, redline_rpm: f64) -> f32 {
    let normalized_rpm = ((rpm - idle_rpm) / (redline_rpm - idle_rpm)) as f32;

    MIN_HZ + normalized_rpm * (200.0 - MIN_HZ)
}
