//! The port must sound exactly like the original `sim` crate. These hashes come from driving the
//! original (`Live` with drive on, auto-shift off) through the same scenario; any change to the
//! simulation, mixing or setters that alters a sample breaks them.
use enginesynth_sim::{Engine, EngineConfig, QualityPreset};

fn fnv(buf: &[f32], acc: &mut u64) {
    for x in buf {
        *acc = acc.wrapping_mul(0x100000001b3) ^ x.to_bits() as u64;
    }
}

/// 3 s in 10 ms blocks: throttle ramp, two upshifts, a downshift, fueling changes, then lift and brake.
fn scenario(preset: &str, quality: QualityPreset) -> (u64, f64, f32) {
    let mut cfg = EngineConfig::new(preset);
    cfg.quality = quality;
    cfg.start_rpm = 900.0;
    let mut e = Engine::new(cfg).unwrap();
    let (mut acc, mut peak) = (0xcbf29ce484222325u64, 0f32);
    let mut buf = vec![0f32; 2 * 480];
    for blk in 0..300 {
        let t = blk as f64 * 0.01;
        e.set_throttle(if t < 1.5 { (t / 1.5).min(1.0) } else if t < 2.2 { 1.0 } else { 0.0 });
        if blk == 60 {
            e.shift_to(e.gear() + 1);
        }
        if blk == 120 {
            e.shift_to(e.gear() + 1);
        }
        if blk == 200 {
            e.shift_to(e.gear() - 1);
        }
        if blk == 80 {
            e.set_mixture(1.2);
            e.set_overrun_fuel(0.5);
            e.set_liftoff_pops(1.0);
        }
        e.set_brake(if blk > 270 { 0.5 } else { 0.0 });
        e.render(&mut buf);
        fnv(&buf, &mut acc);
        peak = buf.iter().fold(peak, |m, x| m.max(x.abs()));
    }
    (acc, e.rpm(), peak)
}

fn check(preset: &str, q: QualityPreset, hash: u64, rpm: f64) {
    let (h, r, _) = scenario(preset, q);
    assert_eq!(h, hash, "{preset} {q:?}: samples differ from the original crate");
    assert!((r - rpm).abs() < 5e-4, "{preset} {q:?}: rpm {r} vs {rpm}");
}

#[test]
fn matches_original_honda_k20a_light() {
    check("honda_k20a", QualityPreset::Light, 0x6fbd0f68dd5d363f, 3622.034);
}
#[test]
fn matches_original_turbo_audi_light() {
    check("audi_rr_20v_turbo", QualityPreset::Light, 0xe85b1a4dc05ba7dd, 906.559);
}
#[test]
fn matches_original_citroen_light() {
    check("citroen_2cv_602", QualityPreset::Light, 0x148afafe37349b9b, 2188.016);
}
#[test]
fn matches_original_honda_k20a_heavy() {
    check("honda_k20a", QualityPreset::Heavy, 0x10183b9c0c85b3d5, 3681.420);
}
