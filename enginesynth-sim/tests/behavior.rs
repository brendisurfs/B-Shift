//! Behaviour of the public interface. Run with `--release`: the simulation is slow unoptimised.
use enginesynth_sim::{BlowOff, Controls, Engine, EngineConfig, Error, QualityPreset};

fn engine(preset: &str) -> Engine {
    Engine::new(EngineConfig::new(preset), Controls::default()).unwrap()
}

/// Render `blocks` blocks of 10 ms and return everything.
fn run(e: &mut Engine, blocks: usize) -> Vec<f32> {
    let mut all = Vec::new();
    let mut buf = vec![0f32; 960];
    for _ in 0..blocks {
        e.render(&mut buf);
        all.extend_from_slice(&buf);
    }
    all
}

#[test]
fn presets_are_listed_with_their_vehicles() {
    let p = Engine::presets();
    assert_eq!(p.len(), 86);
    assert_eq!(p.iter().filter(|x| x.vehicle.is_some()).count(), 59);
    let k20a = p.iter().find(|x| x.id == "honda_k20a").unwrap();
    let v = k20a
        .vehicle
        .as_ref()
        .expect("the K20A preset has a vehicle");
    assert!(v.gear_count >= 5 && v.mass_kg > 500.0);
    // the gear count a caller reads from the listing is the one the engine shifts through
    assert_eq!(engine("honda_k20a").gear_count(), v.gear_count);
}

#[test]
fn every_preset_renders_finite_audible_sound() {
    for p in Engine::presets() {
        let mut e = engine(p.id);
        e.set_throttle(0.6);
        let out = run(&mut e, 12);
        assert!(
            out.iter().all(|x| x.is_finite() && x.abs() <= 1.0),
            "{}: non-finite or clipped sample",
            p.id
        );
        assert!(out.iter().any(|x| x.abs() > 1e-4), "{}: silent", p.id);
        assert!(
            e.rpm().is_finite() && e.rpm() > 0.0,
            "{}: rpm {}",
            p.id,
            e.rpm()
        );
    }
}

#[test]
fn bad_config_is_an_error_not_a_panic() {
    assert_eq!(
        Engine::new(EngineConfig::new("no_such_engine"), Controls::default()).err(),
        Some(Error::UnknownPreset("no_such_engine".into()))
    );
    let mut c = EngineConfig::new("honda_k20a");
    c.start_rpm = f64::NAN;
    assert_eq!(
        Engine::new(c, Controls::default()).err(),
        Some(Error::BadStartRpm)
    );
}

#[test]
fn same_seed_same_samples_different_seed_different_samples() {
    let render = |seed| {
        let mut c = EngineConfig::new("honda_k20a");
        c.seed = seed;
        let mut e = Engine::new(c, Controls::default()).unwrap();
        e.set_throttle(0.5);
        run(&mut e, 20)
    };
    assert!(render(1) == render(1));
    assert!(render(1) != render(2));
}

#[test]
fn throttle_raises_engine_speed() {
    let mut idle = engine("honda_k20a");
    let mut open = engine("honda_k20a");
    open.set_throttle(1.0);
    run(&mut idle, 100);
    run(&mut open, 100);
    assert!(
        open.rpm() > idle.rpm() + 500.0,
        "idle {} vs open {}",
        idle.rpm(),
        open.rpm()
    );
}

#[test]
fn non_finite_inputs_are_ignored() {
    let play = |poison: bool| {
        let mut e = engine("audi_rr_20v_turbo");
        e.set_throttle(0.7);
        if poison {
            e.set_throttle(f64::NAN);
            e.set_brake(f64::INFINITY);
            e.set_mixture(f64::NAN);
            e.set_overrun_fuel(f64::NAN);
            e.set_liftoff_pops(f64::NEG_INFINITY);
            e.set_whistle(f64::NAN);
        }
        run(&mut e, 30)
    };
    assert!(
        play(false) == play(true),
        "non-finite input changed the output"
    );
}

#[test]
fn shifting_is_commanded_by_the_caller_and_never_automatic() {
    let mut e = engine("honda_k20a");
    assert_eq!(e.gear(), 1);
    assert!(!e.shift_to(0), "there is no gear 0");
    assert!(!e.shift_to(e.gear_count() + 1), "past the top gear");
    assert!(!e.shift_to(1), "already in first");
    assert!(e.shift_to(2));
    assert_eq!(e.gear(), 2);
    assert!(e.is_shifting());
    assert!(!e.shift_to(3), "a shift is still in progress");
    run(&mut e, 100); // 1 s
    assert!(!e.is_shifting());
    // full throttle through the redline in second gear: the engine must not shift on its own
    e.set_throttle(1.0);
    run(&mut e, 600);
    assert_eq!(e.gear(), 2);
    assert!(e.speed_ms() > 5.0);
}

/// Mean crank torque over `ms` milliseconds. The instantaneous value swings by hundreds of N m
/// within one engine cycle, so single readings can't be compared.
fn mean_torque(e: &mut Engine, ms: usize) -> f64 {
    let mut buf = [0f32; 96]; // 1 ms
    (0..ms)
        .map(|_| {
            e.render(&mut buf);
            e.torque_nm()
        })
        .sum::<f64>()
        / ms as f64
}

#[test]
fn a_shift_cuts_torque() {
    let mut e = engine("honda_k20a");
    e.set_throttle(1.0);
    run(&mut e, 200);
    let before = mean_torque(&mut e, 50);
    assert!(e.shift_to(2));
    run(&mut e, 2); // past the throttle's 10 ms smoothing
    let during = mean_torque(&mut e, 50);
    assert!(e.is_shifting());
    assert!(
        during < 0.5 * before,
        "mean torque {during} should drop well below {before} during the shift"
    );
}

/// Out-of-range fuelling once blew up the port-wall film model: the engine misfired, stuck below
/// the limiter and would eventually go NaN. Values are clamped and the film kept finite.
#[test]
fn out_of_range_controls_are_clamped_at_construction() {
    let render = |liftoff, overrun| {
        let controls = Controls {
            liftoff_pops: liftoff,
            overrun_fuel: overrun,
            ..Default::default()
        };
        let mut e = Engine::new(EngineConfig::new("yamaha_r1_crossplane"), controls).unwrap();
        e.set_throttle(1.0);
        let mut out = run(&mut e, 150);
        e.set_throttle(0.0);
        out.extend(run(&mut e, 50));
        out
    };
    assert!(
        render(10.0, 50.0) == render(1.0, 1.0),
        "values past the range should act as the range's end"
    );
}

#[test]
fn heavy_liftoff_stays_stable_through_repeated_pulls() {
    let controls = Controls {
        liftoff_pops: 1.0,
        overrun_fuel: 1.0,
        ..Default::default()
    };
    let mut e = Engine::new(EngineConfig::new("yamaha_r1_crossplane"), controls).unwrap();
    // 30 s: alternating 2 s at full throttle and 1 s lifted, into the limiter and back
    for _ in 0..10 {
        e.set_throttle(1.0);
        let pull = run(&mut e, 200);
        e.set_throttle(0.0);
        let lift = run(&mut e, 100);
        assert!(pull.iter().chain(&lift).all(|x| x.is_finite()));
        let d = e.diagnostics();
        assert!(
            d.film_max.is_finite() && d.film_max < 20.0,
            "film diverging: {} charges",
            d.film_max
        );
    }
    let d = e.diagnostics();
    assert_eq!(d.recoveries, 0, "the simulation had to be rebuilt");
    assert_eq!(d.cyl_resets, 0, "a cylinder's energy went non-finite");
    // a few rich cycles at each tip-out are the feature; a misfiring engine is the bug
    let rate = d.misfires as f64 / d.cycles as f64;
    assert!(rate < 0.05, "{:.1}% of cycles misfired", 100.0 * rate);
}

#[test]
fn full_throttle_reaches_the_limiter_with_liftoff_on() {
    let controls = Controls {
        liftoff_pops: 1.0,
        ..Default::default()
    };
    let mut e = Engine::new(EngineConfig::new("yamaha_r1_crossplane"), controls).unwrap();
    e.set_throttle(1.0);
    let mut top: f64 = 0.0;
    for _ in 0..700 {
        run(&mut e, 1);
        top = top.max(e.rpm());
    }
    assert!(
        top > 0.98 * e.redline_rpm(),
        "topped out at {top:.0} rpm of {:.0}",
        e.redline_rpm()
    );
}

#[test]
fn fueling_controls_change_the_sound() {
    // settings made up front, then a pull and a lift-off, so mixture, overrun fuel and pops all have a say
    let drive = |f: fn(&mut Engine)| {
        let mut e = engine("honda_k20a");
        f(&mut e);
        e.set_throttle(1.0);
        let mut out = run(&mut e, 80);
        e.set_throttle(0.0);
        out.extend(run(&mut e, 60));
        out
    };
    let plain = drive(|_| {});
    assert!(
        plain != drive(|e| e.set_mixture(1.3)),
        "mixture changed nothing"
    );
    assert!(
        plain != drive(|e| e.set_overrun_fuel(1.0)),
        "overrun fuel changed nothing"
    );
    assert!(
        plain != drive(|e| e.set_liftoff_pops(1.0)),
        "lift-off pops changed nothing"
    );
}

#[test]
fn turbo_options_only_apply_to_turbo_engines() {
    assert!(!engine("honda_k20a").set_blow_off(BlowOff::Vent));
    assert!(engine("audi_rr_20v_turbo").set_blow_off(BlowOff::Recirculate));
}

#[test]
fn heavy_quality_runs_at_the_same_output_rate() {
    let mut c = EngineConfig::new("honda_k20a");
    c.quality = QualityPreset::Heavy;
    let mut e = Engine::new(c, Controls::default()).unwrap();
    e.set_throttle(0.5);
    let out = run(&mut e, 5);
    assert_eq!(out.len(), 5 * 960); // 480 stereo frames = 10 ms at 48 kHz
    assert!(out.iter().all(|x| x.is_finite()));
}

#[test]
fn odd_trailing_sample_is_left_alone() {
    let mut e = engine("honda_k20a");
    let mut buf = [7.0f32; 5];
    e.render(&mut buf);
    assert_eq!(buf[4], 7.0);
}
