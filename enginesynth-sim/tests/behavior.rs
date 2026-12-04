//! Behaviour of the public interface. Run with `--release`: the simulation is slow unoptimised.
use enginesynth_sim::{BlowOff, Engine, EngineConfig, Error, QualityPreset};

fn engine(preset: &str) -> Engine {
    Engine::new(EngineConfig::new(preset)).unwrap()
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
    let v = k20a.vehicle.as_ref().expect("the K20A preset has a vehicle");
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
        assert!(out.iter().all(|x| x.is_finite() && x.abs() <= 1.0), "{}: non-finite or clipped sample", p.id);
        assert!(out.iter().any(|x| x.abs() > 1e-4), "{}: silent", p.id);
        assert!(e.rpm().is_finite() && e.rpm() > 0.0, "{}: rpm {}", p.id, e.rpm());
    }
}

#[test]
fn bad_config_is_an_error_not_a_panic() {
    assert_eq!(Engine::new(EngineConfig::new("no_such_engine")).err(), Some(Error::UnknownPreset("no_such_engine".into())));
    let mut c = EngineConfig::new("honda_k20a");
    c.start_rpm = f64::NAN;
    assert_eq!(Engine::new(c).err(), Some(Error::BadStartRpm));
}

#[test]
fn same_seed_same_samples_different_seed_different_samples() {
    let render = |seed| {
        let mut c = EngineConfig::new("honda_k20a");
        c.seed = seed;
        let mut e = Engine::new(c).unwrap();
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
    assert!(open.rpm() > idle.rpm() + 500.0, "idle {} vs open {}", idle.rpm(), open.rpm());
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
    assert!(play(false) == play(true), "non-finite input changed the output");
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

#[test]
fn a_shift_cuts_torque() {
    let mut e = engine("honda_k20a");
    e.set_throttle(1.0);
    run(&mut e, 200);
    let before = e.torque_nm();
    assert!(e.shift_to(2));
    run(&mut e, 1);
    assert!(e.is_shifting());
    assert!(e.torque_nm() < before, "torque {} should dip below {} during the shift", e.torque_nm(), before);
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
    assert!(plain != drive(|e| e.set_mixture(1.3)), "mixture changed nothing");
    assert!(plain != drive(|e| e.set_overrun_fuel(1.0)), "overrun fuel changed nothing");
    assert!(plain != drive(|e| e.set_liftoff_pops(1.0)), "lift-off pops changed nothing");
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
    let mut e = Engine::new(c).unwrap();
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
