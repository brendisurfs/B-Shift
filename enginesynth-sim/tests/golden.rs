//! Pins the exact output of the port, so no change to the simulation, mixing or setters alters a
//! sample unnoticed. The hashes first came from the original `sim` crate; the port has since
//! diverged from it on purpose, and they were re-recorded at commit b729a7a. Re-record them only for
//! a change meant to alter the sound, and say why in the commit.
use enginesynth_sim::{Controls, Engine, EngineConfig, QualityPreset, VehiclePreset};

fn fnv(buf: &[f32], acc: &mut u64) {
    for x in buf {
        *acc = acc.wrapping_mul(0x100000001b3) ^ x.to_bits() as u64;
    }
}

/// 3 s in 10 ms blocks: throttle ramp, two upshifts, a downshift, fueling changes, then lift and brake.
fn scenario(preset: VehiclePreset, quality: QualityPreset) -> (u64, f64, f32) {
    let mut cfg = EngineConfig::new(preset);
    cfg.quality = quality;
    cfg.start_rpm = 900.0;
    let mut e = Engine::new(cfg, Controls::default()).unwrap();
    let (mut acc, mut peak) = (0xcbf29ce484222325u64, 0f32);
    let mut buf = vec![0f32; 2 * 480];
    for blk in 0..300 {
        let t = blk as f64 * 0.01;
        e.set_throttle(if t < 1.5 {
            (t / 1.5).min(1.0)
        } else if t < 2.2 {
            1.0
        } else {
            0.0
        });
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

fn check(preset: VehiclePreset, q: QualityPreset, hash: u64, rpm: f64) {
    let (h, r, _) = scenario(preset, q);
    assert_eq!(h, hash, "{preset:?} {q:?}: samples changed");
    assert!((r - rpm).abs() < 1e-3, "{preset:?} {q:?}: rpm {r} vs {rpm}");
}

#[test]
fn matches_original_honda_k20a_light() {
    check(
        VehiclePreset::HondaK20A,
        QualityPreset::Light,
        0x2d0b8a2fe8e4c741,
        3930.6432,
    );
}
#[test]
fn matches_original_turbo_audi_light() {
    check(
        VehiclePreset::AudiRr20VTurbo,
        QualityPreset::Light,
        0xe8633a4781006395,
        1003.0714,
    );
}
#[test]
fn matches_original_citroen_light() {
    check(
        VehiclePreset::Citroen2Cv602,
        QualityPreset::Light,
        0x043df93e4eb8501d,
        2277.2234,
    );
}
#[test]
fn matches_original_honda_k20a_heavy() {
    check(
        VehiclePreset::HondaK20A,
        QualityPreset::Heavy,
        0xb864db4836d96c3d,
        3935.0119,
    );
}
