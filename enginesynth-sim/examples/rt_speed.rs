//! How much faster than real time does a preset render? `cargo run --release --example rt_speed -- [preset]`
use enginesynth_sim::{Engine, EngineConfig, QualityPreset, VehiclePreset};
use std::time::Instant;

/// Accepts the variant name or the definition's file name: `HondaK20A` or `honda_k20a`.
fn find_preset(name: &str) -> Option<VehiclePreset> {
    let key = name.replace('_', "").to_lowercase();
    VehiclePreset::ALL
        .iter()
        .copied()
        .find(|p| p.id().to_lowercase() == key)
}

fn main() {
    let name = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "honda_k20a".into());
    let preset = find_preset(&name).unwrap_or_else(|| panic!("unknown preset '{name}'"));
    for q in [QualityPreset::Light, QualityPreset::Heavy] {
        let mut cfg = EngineConfig::new(preset);
        cfg.quality = q;
        let mut e = Engine::new(cfg, Default::default()).expect("preset");
        e.set_throttle(0.8);
        let mut buf = vec![0f32; 2 * 480]; // 10 ms
        let t = Instant::now();
        for _ in 0..500 {
            e.render(&mut buf);
        }
        let took = t.elapsed().as_secs_f64();
        println!(
            "{preset:?} {q:?}: 5 s of audio in {took:.2} s ({:.1}x real time), {:.0} rpm",
            5.0 / took,
            e.rpm()
        );
    }
}
