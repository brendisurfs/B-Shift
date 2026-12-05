//! The public face of the crate: one engine, in a vehicle, rendered a block at a time.
//!
//! The caller owns *when* to shift gears; the engine only provides the mechanical effect of a
//! shift (the torque cut while the gearbox changes). Every setter takes effect on the next
//! [`Engine::render`] call.

use crate::audio::Decim;
use crate::engine::{Drive, Limiter, Mode, System};
use crate::spec::{self, EngineSpec};
use std::f64::consts::PI;
use std::fmt;

/// Sample rate of [`Engine::render`] output, Hz.
pub const SAMPLE_RATE: u32 = 48_000;

/// Range of the mixture control (fuel-air equivalence ratio; 1.0 is stoichiometric).
pub const MIXTURE_MIN: f64 = 0.7;
pub const MIXTURE_MAX: f64 = 1.7;

/// The seed [`EngineConfig::new`] uses. Same seed, same preset, same inputs: same samples.
pub const DEFAULT_SEED: u64 = 0x9E37_79B9_7F4A_7C15;

#[derive(Debug, Clone, PartialEq)]
pub enum Error {
    /// no preset has this id (see [`Engine::presets`])
    UnknownPreset(String),
    /// an embedded definition failed to parse (a bug in the crate's data, not in the caller's input)
    BadDefinition { preset: String, reason: String },
    /// `start_rpm` was not a finite number
    BadStartRpm,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::UnknownPreset(id) => write!(f, "unknown engine preset '{id}'"),
            Error::BadDefinition { preset, reason } => {
                write!(f, "engine definition '{preset}' is invalid: {reason}")
            }
            Error::BadStartRpm => write!(f, "start_rpm must be finite"),
        }
    }
}
impl std::error::Error for Error {}

/// CPU against fidelity. Both render 48 kHz audio.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum QualityPreset {
    /// 48 kHz inner simulation rate
    #[default]
    Light,
    /// 96 kHz inner simulation rate: about twice the CPU
    Heavy,
}

impl QualityPreset {
    /// the sim's own quality string (see `crate::quality`)
    fn name(self) -> &'static str {
        match self {
            QualityPreset::Light => "live48+W+m+r",
            QualityPreset::Heavy => "live96+W+m+r",
        }
    }
}

/// Which engine (and the vehicle it pushes), how finely to simulate it, and the noise seed.
#[derive(Debug, Clone)]
pub struct EngineConfig {
    /// preset id, one of [`Engine::presets`]
    pub preset: String,
    pub quality: QualityPreset,
    pub seed: u64,
    /// starting engine speed, rpm. Zero or less: the engine starts from its resting speed.
    pub start_rpm: f64,
}

impl Default for EngineConfig {
    fn default() -> Self {
        EngineConfig {
            preset: "ducati_1098_testastretta".into(),
            quality: QualityPreset::default(),
            seed: DEFAULT_SEED,
            start_rpm: 0.0,
        }
    }
}

impl EngineConfig {
    pub fn new(preset: impl Into<String>) -> Self {
        EngineConfig {
            preset: preset.into(),
            seed: DEFAULT_SEED,
            start_rpm: 0.0,
            ..Default::default()
        }
    }
}

/// The vehicle that comes with a preset.
#[derive(Debug, Clone, PartialEq)]
pub struct VehicleInfo {
    pub name: String,
    /// "car", "motorcycle" or "race car"
    pub kind: String,
    /// mass the engine pushes, with driver or rider, kg
    pub mass_kg: f64,
    pub gear_count: usize,
}

/// One entry of the preset library.
#[derive(Debug, Clone, PartialEq)]
pub struct PresetInfo {
    pub id: &'static str,
    pub label: String,
    pub cylinders: usize,
    pub idle_rpm: f64,
    pub redline_rpm: f64,
    /// `None` for the presets whose definition has no vehicle: they get a generic car scaled to the engine
    pub vehicle: Option<VehicleInfo>,
}

/// How a turbo's blow-off valve behaves on lift-off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlowOff {
    Closed,
    Recirculate,
    Vent,
}

/// What the rev limiter cuts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RevLimiter {
    Fuel,
    Spark,
}

/// Everything the caller sets. Kept apart from the simulation state so a diverged simulation can be
/// rebuilt and the caller's inputs re-applied.
///
/// [`Engine::new`] applies these through the same setters as later changes, so the same rules hold:
/// finite values are clamped to the ranges below, non-finite ones are ignored (the default stays).
#[derive(Debug, Clone)]
pub struct Controls {
    /// 0..1
    pub throttle: f64,
    /// 0..1
    pub brake: f64,
    /// 0-based, clamped to the gearbox
    pub gear: usize,
    /// [`MIXTURE_MIN`]..[`MIXTURE_MAX`], 1.0 is stoichiometric
    pub mixture: f64,
    /// 0..1, share of overrun cycles that are fuelled (see [`Engine::set_overrun_fuel`])
    pub overrun_fuel: f64,
    /// 0..1, how much fuel wets the port walls (see [`Engine::set_liftoff_pops`])
    pub liftoff_pops: f64,
    pub limiter: RevLimiter,
    pub blow_off: Option<BlowOff>,
    /// 0..16, 1 is the preset's default
    pub whistle: Option<f64>,
}

impl Default for Controls {
    fn default() -> Self {
        Self {
            throttle: 0.0,
            brake: 0.0,
            gear: 0,
            mixture: 1.0,
            overrun_fuel: 0.0,
            liftoff_pops: 0.0,
            limiter: RevLimiter::Fuel,
            blow_off: None,
            whistle: None,
        }
    }
}

pub struct Engine {
    sys: System,
    spec: EngineSpec,
    cfg: EngineConfig,
    controls: Controls,
    /// inner steps per output sample
    k: usize,
    dec: [Decim; 4],
    env: f64,
    level: f64,
    fade: f64,
    last_rpm: f64,
    /// times the simulation diverged and was rebuilt (see [`Engine::recover`])
    recoveries: u64,
    /// counters of simulations discarded by [`Engine::recover`], so totals survive a rebuild
    diag_base: crate::engine::Diag,
}

/// A snapshot of the simulation's internal health, for diagnostics and logging. Counters are
/// running totals since the engine was created (they survive a recovery).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Diagnostics {
    /// times the simulation produced non-finite values and was rebuilt from scratch
    pub recoveries: u64,
    /// combustion cycles planned (one per cylinder per engine cycle)
    pub cycles: u64,
    /// fueled cycles that should have fired but did not (mixture outside the flammable range)
    pub misfires: u64,
    /// cycles that ran on port-wall fuel film alone (injector off)
    pub film_cycles: u64,
    /// times a cylinder's energy went non-finite and was reset in place (should stay 0)
    pub cyl_resets: u64,
    /// largest port-wall film over all cylinders, in full charges (|film| / one cylinder's charge).
    /// NaN or infinite means the film model has diverged.
    pub film_max: f64,
    /// throttle the cylinders actually see after shaping, idle control and traction control, 0..1
    pub throttle_eff: f64,
    /// traction control's throttle factor, 1 = not intervening (1 for the generic car)
    pub traction: f64,
    /// clutch fully engaged
    pub clutch_locked: bool,
    /// rev limiter currently cutting
    pub limiter: bool,
}

impl Engine {
    /// Every engine/vehicle preset, in the library's order (singles first, then by size).
    pub fn presets() -> Vec<PresetInfo> {
        spec::names()
            .into_iter()
            .filter_map(|id| {
                let s = spec::preset(id).ok()?;
                let vehicle = s.vehicle.as_ref().map(|v| {
                    let d = Drive::for_engine(&s, 0, 0.0);
                    VehicleInfo {
                        name: v.name.clone(),
                        kind: v.kind.clone(),
                        mass_kg: d.mass,
                        gear_count: d.gears.len(),
                    }
                });
                Some(PresetInfo {
                    id,
                    label: s.label.clone(),
                    cylinders: s.n(),
                    idle_rpm: s.idle,
                    redline_rpm: s.redline,
                    vehicle,
                })
            })
            .collect()
    }

    pub fn new(cfg: EngineConfig, controls: Controls) -> Result<Engine, Error> {
        if !cfg.start_rpm.is_finite() {
            return Err(Error::BadStartRpm);
        }
        let spec = spec::preset(&cfg.preset)?;
        let quality = crate::quality(cfg.quality.name());
        let k = (quality.rate / SAMPLE_RATE as f64).round() as usize;
        let mut engine = Engine {
            sys: System::build(&spec, &quality, cfg.seed),
            spec,
            cfg,
            controls: Controls::default(),
            k,
            dec: [Decim::new(k), Decim::new(k), Decim::new(k), Decim::new(k)],
            env: 0.0,
            level: 4.0,
            fade: 0.0,
            last_rpm: 0.0,
            recoveries: 0,
            diag_base: Default::default(),
        };

        let start = engine.cfg.start_rpm;
        engine.sys.mode = Mode::Free;

        if start > 0.0 {
            engine.sys.omega = start * PI / 30.0;
        }

        engine.enter_drive(controls.gear, 0.0);
        engine.apply_controls(&controls);
        engine.last_rpm = engine.sys.rpm();

        Ok(engine)
    }

    /// The engine's own vehicle (or the generic car scaled to the engine), in `gear` (0-based), with the
    /// clutch slipping. Gear changes are never made by the engine itself.
    fn enter_drive(&mut self, gear: usize, omega: f64) {
        let mut d = Drive::for_engine(&self.spec, gear, omega);
        d.auto = false;
        d.locked = false;
        d.down_rpm = Drive::auto_down_rpm(&self.spec);
        self.sys.mode = Mode::Drive(d);
    }

    /// Apply every control through its public setter, so construction, recovery and live changes
    /// share one validation path (an unclamped value here once let liftoff 10 blow up the film model).
    fn apply_controls(&mut self, c: &Controls) {
        self.set_throttle(c.throttle);
        self.set_brake(c.brake);
        self.set_mixture(c.mixture);
        self.set_overrun_fuel(c.overrun_fuel);
        self.set_liftoff_pops(c.liftoff_pops);
        self.set_rev_limiter(c.limiter);
        if let Some(b) = c.blow_off {
            self.set_blow_off(b);
        }
        if let Some(w) = c.whistle {
            self.set_whistle(w);
        }
        if let Mode::Drive(d) = &self.sys.mode {
            self.controls.gear = d.gear;
        }
    }

    // ------------------------------------------------------------------ controls
    // Non-finite values are ignored; finite ones are clamped to their range.

    /// Throttle, 0..1.
    pub fn set_throttle(&mut self, x: f64) {
        if x.is_finite() {
            self.controls.throttle = x.clamp(0.0, 1.0);
            self.sys.throttle_cmd = self.controls.throttle;
        }
    }

    /// Wheel brake, 0..1.
    pub fn set_brake(&mut self, x: f64) {
        if x.is_finite() {
            self.controls.brake = x.clamp(0.0, 1.0);
            if let Mode::Drive(d) = &mut self.sys.mode {
                d.brake = self.controls.brake;
            }
        }
    }

    /// Engage `gear` (1 is first). Starts the gearbox's torque cut, as a real shift does. Returns false
    /// and changes nothing if the vehicle has no such gear, the gear is already engaged, or a shift is
    /// still in progress.
    pub fn shift_to(&mut self, gear: usize) -> bool {
        let Mode::Drive(d) = &mut self.sys.mode else {
            return false;
        };
        if gear == 0 || gear > d.gears.len() || gear - 1 == d.gear || d.shifting > 0.0 {
            return false;
        }
        d.gear = gear - 1;
        d.shifting = d.shift_time;
        self.controls.gear = d.gear;
        true
    }

    /// Fuel-air equivalence ratio, clamped to [`MIXTURE_MIN`]..[`MIXTURE_MAX`] (1.0 is stoichiometric;
    /// richer is darker and burbles more, leaner is raspier).
    pub fn set_mixture(&mut self, phi: f64) {
        if phi.is_finite() {
            self.controls.mixture = phi.clamp(MIXTURE_MIN, MIXTURE_MAX);
            self.sys.phi = self.controls.mixture;
        }
    }

    /// Share of overrun cycles (throttle shut, engine driven by the car) that are fuelled instead of
    /// cut, 0..1. More means more crackle on the overrun.
    pub fn set_overrun_fuel(&mut self, x: f64) {
        if x.is_finite() {
            self.controls.overrun_fuel = x.clamp(0.0, 1.0);
            self.sys.overrun_fuel = self.controls.overrun_fuel;
        }
    }

    /// Lift-off pops, 0..1: how much fuel wets the port walls and feeds the first cycles after the
    /// throttle shuts. 0 is none.
    pub fn set_liftoff_pops(&mut self, x: f64) {
        if x.is_finite() {
            self.controls.liftoff_pops = x.clamp(0.0, 1.0);
            self.sys.liftoff = self.controls.liftoff_pops;
        }
    }

    pub fn set_rev_limiter(&mut self, kind: RevLimiter) {
        self.controls.limiter = kind;
        self.sys.limiter_kind = match kind {
            RevLimiter::Fuel => Limiter::FuelCut,
            RevLimiter::Spark => Limiter::SparkCut,
        };
    }

    /// Turbo blow-off valve. Returns false (and changes nothing) for an engine without a turbo.
    pub fn set_blow_off(&mut self, mode: BlowOff) -> bool {
        let ok = self.sys.set_blowoff(match mode {
            BlowOff::Closed => "none",
            BlowOff::Recirculate => "recirc",
            BlowOff::Vent => "vent",
        });
        if ok {
            self.controls.blow_off = Some(mode);
        }
        ok
    }

    /// Turbo whistle gain, 0..16 (1 is the preset's default). No effect on an engine without a turbo.
    pub fn set_whistle(&mut self, gain: f64) {
        if gain.is_finite() {
            let gain = gain.clamp(0.0, 16.0);
            self.controls.whistle = Some(gain);
            self.sys.set_whistle(gain);
        }
    }

    // ------------------------------------------------------------------ readback

    pub fn rpm(&self) -> f64 {
        self.sys.rpm()
    }

    /// Engaged gear, 1 is first.
    pub fn gear(&self) -> usize {
        match &self.sys.mode {
            Mode::Drive(d) => d.gear + 1,
            _ => self.controls.gear + 1,
        }
    }

    pub fn gear_count(&self) -> usize {
        match &self.sys.mode {
            Mode::Drive(d) => d.gears.len(),
            _ => 0,
        }
    }

    /// True while the gearbox torque cut of a shift is in progress.
    pub fn is_shifting(&self) -> bool {
        matches!(&self.sys.mode, Mode::Drive(d) if d.shifting > 0.0)
    }

    /// Vehicle speed, m/s.
    pub fn speed_ms(&self) -> f64 {
        match &self.sys.mode {
            Mode::Drive(d) => d.v,
            _ => 0.0,
        }
    }

    /// Crank torque, N m.
    pub fn torque_nm(&self) -> f64 {
        self.sys.torque
    }

    pub fn idle_rpm(&self) -> f64 {
        self.spec.idle
    }

    pub fn redline_rpm(&self) -> f64 {
        self.spec.redline
    }

    /// Internal health of the simulation (see [`Diagnostics`]). Cheap; fine to call every block.
    pub fn diagnostics(&self) -> Diagnostics {
        let d = &self.sys.diag;
        let charge = self.sys.af_charge().max(1e-12);
        let film_max = self
            .sys
            .cyls
            .iter()
            .map(|c| c.film / charge)
            .fold(0.0f64, |m, f| {
                if f.is_finite() && m.is_finite() {
                    m.max(f.abs())
                } else {
                    f64::NAN
                }
            });
        let (traction, clutch_locked) = match &self.sys.mode {
            Mode::Drive(d) => (d.tc, d.locked),
            _ => (1.0, false),
        };
        Diagnostics {
            recoveries: self.recoveries,
            cycles: self.diag_base.cycles + d.cycles,
            misfires: self.diag_base.misfires + d.misfires,
            film_cycles: self.diag_base.film_cycles + d.film_cycles,
            cyl_resets: self.diag_base.cyl_resets + d.cyl_resets,
            film_max,
            throttle_eff: self.sys.throttle_eff,
            traction,
            clutch_locked,
            limiter: self.sys.limiter,
        }
    }

    // ------------------------------------------------------------------ audio

    /// Fill `out` with the next block of interleaved stereo `f32`, at [`SAMPLE_RATE`]. A trailing odd
    /// sample is left untouched. Allocation-free, so it is safe to call from an audio callback.
    pub fn render(&mut self, out: &mut [f32]) {
        let (att, rel) = (
            1.0 - (-1.0f64 / (0.010 * SAMPLE_RATE as f64)).exp(),
            1.0 - (-1.0f64 / (0.250 * SAMPLE_RATE as f64)).exp(),
        );
        let mut diverged = false;
        for fr in out.as_chunks_mut::<2>().0 {
            let mut s = [0.0f64; 4];
            for _ in 0..self.k {
                let o = self.sys.advance();
                for c in 0..4 {
                    if let Some(v) = self.dec[c].push(o[c]) {
                        s[c] = v;
                    }
                }
            }
            let centre = 0.707 * (0.6 * s[2] + 2.0 * s[3]);
            let (mut l, mut r) = (s[0] + centre, s[1] + centre);
            if !(l.is_finite() && r.is_finite()) {
                l = 0.0;
                r = 0.0;
                diverged = true;
            }
            // level riding: halve the dynamic range in dB against a slowly adapting loud reference
            let e = 0.5 * (l * l + r * r);
            self.env += (e - self.env) * if e > self.env { att } else { rel };
            let rms = self.env.sqrt();
            if rms > self.level {
                self.level += (rms - self.level) * 0.0005;
            } else {
                self.level += (rms.max(1.0) - self.level) * 0.000002;
            }
            let g = (1.0 / (rms.max(0.01 * self.level) / self.level).sqrt()).min(20.0) * 0.28
                / self.level;
            self.fade = (self.fade + 1.0 / 2400.0).min(1.0);
            fr[0] = ((l * g).tanh() * 0.95 * self.fade) as f32;
            fr[1] = ((r * g).tanh() * 0.95 * self.fade) as f32;
        }
        if diverged || !self.sys.rpm().is_finite() {
            self.recover();
        } else {
            self.last_rpm = self.sys.rpm();
        }
    }

    /// The simulation produced non-finite values. Rebuild it at the last good engine speed and gear and
    /// re-apply the caller's inputs, instead of staying silent forever.
    fn recover(&mut self) {
        self.recoveries += 1;
        let old = self.sys.diag;
        self.diag_base.cycles += old.cycles;
        self.diag_base.misfires += old.misfires;
        self.diag_base.film_cycles += old.film_cycles;
        self.diag_base.cyl_resets += old.cyl_resets;
        let q = crate::quality(self.cfg.quality.name());
        self.sys = System::build(&self.spec, &q, self.cfg.seed);
        let rpm = if self.last_rpm.is_finite() {
            self.last_rpm.max(self.spec.idle)
        } else {
            self.spec.idle
        };
        self.sys.omega = rpm * PI / 30.0;
        self.enter_drive(self.controls.gear, self.sys.omega);
        let controls = self.controls.clone();
        self.apply_controls(&controls);
        self.dec = [
            Decim::new(self.k),
            Decim::new(self.k),
            Decim::new(self.k),
            Decim::new(self.k),
        ];
        self.env = 0.0;
        self.fade = 0.0;
    }
}
