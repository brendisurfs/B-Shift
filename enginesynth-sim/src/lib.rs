//! Engine sound from one-dimensional gas dynamics (library port of enginesynth's `sim`).
mod audio;
mod boost;
mod engine;
mod gas;
mod pipe;
mod spec;
mod synth;
mod turbo;
mod wave;

use engine::Quality;

pub use synth::{
    BlowOff, Controls, DEFAULT_SEED, Diagnostics, Engine, EngineConfig, Error, MIXTURE_MAX,
    MIXTURE_MIN, QualityPreset, RevLimiter, SAMPLE_RATE,
};

// WHY ARE MACROS SO HARD
macro_rules! define_presets {
      ($($id:ident => $path:literal),* $(,)?) => {
          #[allow(non_camel_case_types)]
          #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
          pub enum VehiclePreset { $($id),* }

          impl VehiclePreset {
              pub const ALL: &'static [Self] = &[$(Self::$id),*];

              /// retrieves the id as a string
              pub const fn id(self) -> &'static str {
                  match self { $(Self::$id => stringify!($id)),* }
              }

              /// retrievees the json config file for this preset
              pub const fn json(self) -> &'static str {
                  match self { $(Self::$id => include_str!($path)),* }
              }
          }
      };
  }

include!(concat!(env!("OUT_DIR"), "/presets.rs"));

impl Default for VehiclePreset {
    fn default() -> Self {
        Self::Flat8
    }
}

pub fn quality(name: &str) -> Quality {
    // Experiments, off unless asked for:
    // "<name>+f" = grid pipes reconstruct and compute fluxes in 32-bit floats (state stays 64-bit)
    if let Some(base) = name.strip_suffix("+f") {
        let mut q = quality(base);
        q.f32 = true;
        return q;
    }
    // "<name>+m" = cheaper transcendental functions in the cylinder model (cube root, Woschni powers)
    if let Some(base) = name.strip_suffix("+m") {
        let mut q = quality(base);
        q.fast_math = true;
        return q;
    }
    // "<name>+r" = open-end radiation solve warm-started with the last solve's slope
    if let Some(base) = name.strip_suffix("+r") {
        let mut q = quality(base);
        q.rad_fast = true;
        return q;
    }
    // "<name>+k" = same grid with third-order reconstruction
    if let Some(base) = name.strip_suffix("+k") {
        let mut q = quality(base);
        q.recon = 1;
        return q;
    }
    // "<name>+w" = pipes without a valve on them are solved along characteristics (wave.rs)
    if let Some(base) = name.strip_suffix("+w") {
        let mut q = quality(base);
        q.wave = true;
        return q;
    }
    // "<name>+W" = as +w, and intake runners too
    if let Some(base) = name.strip_suffix("+W") {
        let mut q = quality(base);
        q.wave = true;
        q.wave_runners = true;
        return q;
    }
    // experiment hook: "m<rate-kHz>c<cfl>" e.g. m96c0.6 = matched grids at 96 kHz, CFL 0.6
    if let Some(rest) = name.strip_prefix('m')
        && let Some((r, c)) = rest.split_once('c')
        && let (Ok(r), Ok(c)) = (r.parse::<f64>(), c.parse::<f64>())
    {
        return Quality {
            rate: r * 1000.0,
            dx_ex: 0.0,
            dx_in: 0.0,
            matched_cfl: c,
            recon: 0,
            wave: false,
            wave_runners: false,
            f32: false,
            fast_math: false,
            rad_fast: false,
        };
    }
    match name {
        "final" => Quality {
            rate: 192_000.0,
            dx_ex: 0.008,
            dx_in: 0.005,
            matched_cfl: 0.0,
            recon: 0,
            wave: false,
            wave_runners: false,
            f32: false,
            fast_math: false,
            rad_fast: false,
        },
        // grids matched to each pipe's gas, for real-time use
        "live96" => Quality {
            rate: 96_000.0,
            dx_ex: 0.0,
            dx_in: 0.0,
            matched_cfl: 0.88,
            recon: 0,
            wave: false,
            wave_runners: false,
            f32: false,
            fast_math: false,
            rad_fast: false,
        },
        "live48" => Quality {
            rate: 48_000.0,
            dx_ex: 0.0,
            dx_in: 0.0,
            matched_cfl: 0.88,
            recon: 0,
            wave: false,
            wave_runners: false,
            f32: false,
            fast_math: false,
            rad_fast: false,
        },
        _ => Quality {
            rate: 96_000.0,
            dx_ex: 0.016,
            dx_in: 0.010,
            matched_cfl: 0.0,
            recon: 0,
            wave: false,
            wave_runners: false,
            f32: false,
            fast_math: false,
            rad_fast: false,
        },
    }
}
