//! Drive a preset through a scripted run, offline, and record what the simulation does.
//!
//! `cargo run --release --example diag -- <preset> [key=value ...]`
//!
//! Keys: `liftoff`, `overrun`, `mixture` (the raw [`Controls`] values handed to `Engine::new`, so
//! out-of-range values reach the simulation exactly as a caller would pass them), `heavy=1` for the
//! 96 kHz quality, `out=<dir>` (default `target/diag`).
//!
//! Writes `<out>/<preset>.wav` (48 kHz stereo float) to listen to, and `<out>/<preset>.csv` with one
//! row per 100 ms: engine state, simulation health counters, and the output's level in four bands.
//! Prints a summary per phase of the script.
use enginesynth_sim::{Controls, Engine, EngineConfig, QualityPreset, SAMPLE_RATE};
use std::io::Write;

/// One phase of the scripted run.
struct Phase {
    name: &'static str,
    secs: f64,
    throttle: f64,
    brake: f64,
    /// shift to this gear (1-based) at the start of the phase
    shift: Option<usize>,
}

const SCRIPT: &[Phase] = &[
    Phase {
        name: "idle",
        secs: 1.0,
        throttle: 0.0,
        brake: 0.0,
        shift: None,
    },
    Phase {
        name: "wot-1st",
        secs: 6.0,
        throttle: 1.0,
        brake: 0.0,
        shift: None,
    },
    Phase {
        name: "lift",
        secs: 2.0,
        throttle: 0.0,
        brake: 0.0,
        shift: None,
    },
    Phase {
        name: "wot-1st-again",
        secs: 3.0,
        throttle: 1.0,
        brake: 0.0,
        shift: None,
    },
    Phase {
        name: "wot-2nd",
        secs: 3.0,
        throttle: 1.0,
        brake: 0.0,
        shift: Some(2),
    },
    Phase {
        name: "half-2nd",
        secs: 2.0,
        throttle: 0.5,
        brake: 0.0,
        shift: None,
    },
    Phase {
        name: "lift-brake",
        secs: 2.0,
        throttle: 0.0,
        brake: 1.0,
        shift: None,
    },
    Phase {
        name: "idle-end",
        secs: 1.0,
        throttle: 0.0,
        brake: 0.0,
        shift: None,
    },
];

/// Band edges for the level columns, Hz: <150, 150-600, 600-2000, >2000.
const BANDS: [&str; 4] = ["lt150", "150_600", "600_2k", "gt2k"];

/// RBJ biquad, direct form I.
#[derive(Clone, Copy)]
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    x: [f64; 2],
    y: [f64; 2],
}

impl Biquad {
    fn new(f: f64, high: bool) -> Self {
        let w = 2.0 * std::f64::consts::PI * f / SAMPLE_RATE as f64;
        let alpha = w.sin() / (2.0 * std::f64::consts::FRAC_1_SQRT_2);
        let c = w.cos();
        let a0 = 1.0 + alpha;
        let b = if high {
            [(1.0 + c) / 2.0, -(1.0 + c), (1.0 + c) / 2.0]
        } else {
            [(1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0]
        };
        Biquad {
            b: b.map(|v| v / a0),
            a: [-2.0 * c / a0, (1.0 - alpha) / a0],
            x: [0.0; 2],
            y: [0.0; 2],
        }
    }

    fn run(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.b[1] * self.x[0] + self.b[2] * self.x[1]
            - self.a[0] * self.y[0]
            - self.a[1] * self.y[1];
        self.x = [x, self.x[0]];
        self.y = [y, self.y[0]];
        y
    }
}

/// Splits a signal into the four bands with 4th-order (two cascaded Butterworth) filters.
struct BandSplit {
    filters: [Vec<Biquad>; 4],
}

impl BandSplit {
    fn new() -> Self {
        let lp = |f| [Biquad::new(f, false), Biquad::new(f, false)];
        let hp = |f| [Biquad::new(f, true), Biquad::new(f, true)];
        BandSplit {
            filters: [
                lp(150.0).to_vec(),
                [hp(150.0), lp(600.0)].concat(),
                [hp(600.0), lp(2000.0)].concat(),
                hp(2000.0).to_vec(),
            ],
        }
    }

    fn run(&mut self, x: f64) -> [f64; 4] {
        self.filters
            .each_mut()
            .map(|chain| chain.iter_mut().fold(x, |v, f| f.run(v)))
    }
}

fn db(sum_sq: f64, n: usize) -> f64 {
    10.0 * (sum_sq / n.max(1) as f64).max(1e-12).log10()
}

fn write_wav(path: &std::path::Path, samples: &[f32]) -> std::io::Result<()> {
    let mut f = std::io::BufWriter::new(std::fs::File::create(path)?);
    let data_len = (samples.len() * 4) as u32;
    let rate = SAMPLE_RATE;
    f.write_all(b"RIFF")?;
    f.write_all(&(36 + data_len).to_le_bytes())?;
    f.write_all(b"WAVEfmt ")?;
    f.write_all(&16u32.to_le_bytes())?;
    f.write_all(&3u16.to_le_bytes())?; // IEEE float
    f.write_all(&2u16.to_le_bytes())?; // stereo
    f.write_all(&rate.to_le_bytes())?;
    f.write_all(&(rate * 8).to_le_bytes())?; // bytes per second
    f.write_all(&8u16.to_le_bytes())?; // block align
    f.write_all(&32u16.to_le_bytes())?; // bits per sample
    f.write_all(b"data")?;
    f.write_all(&data_len.to_le_bytes())?;
    for s in samples {
        f.write_all(&s.to_le_bytes())?;
    }
    f.flush()
}

#[derive(Default)]
struct PhaseSummary {
    rpm_min: f64,
    rpm_max: f64,
    misfires: u64,
    cycles: u64,
    film_cycles: u64,
    recoveries: u64,
    cyl_resets: u64,
    band_sq: [f64; 4],
    total_sq: f64,
    n: usize,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let preset = args.next().unwrap_or_else(|| "yamaha_r1_crossplane".into());
    let mut controls = Controls::default();
    let mut config = EngineConfig::new(&preset);
    let mut out_dir = std::path::PathBuf::from("target/diag");
    for kv in args {
        let (k, v) = kv
            .split_once('=')
            .ok_or_else(|| format!("expected key=value, got '{kv}'"))?;
        match k {
            "liftoff" => controls.liftoff_pops = v.parse()?,
            "overrun" => controls.overrun_fuel = v.parse()?,
            "mixture" => controls.mixture = v.parse()?,
            "heavy" => {
                if v == "1" {
                    config.quality = QualityPreset::Heavy;
                }
            }
            "out" => out_dir = v.into(),
            _ => return Err(format!("unknown key '{k}'").into()),
        }
    }
    std::fs::create_dir_all(&out_dir)?;
    let tag = format!(
        "{preset}_lo{}_ov{}{}",
        controls.liftoff_pops,
        controls.overrun_fuel,
        if config.quality == QualityPreset::Heavy {
            "_heavy"
        } else {
            ""
        }
    );
    println!(
        "{preset}: liftoff={} overrun={} mixture={} quality={:?}",
        controls.liftoff_pops, controls.overrun_fuel, controls.mixture, config.quality
    );

    let mut eng = Engine::new(config, controls)?;
    let block_frames = 480; // 10 ms, as the service renders
    let rows_every = 10; // blocks per CSV row = 100 ms
    let mut buf = vec![0f32; block_frames * 2];
    let mut wav = Vec::new();
    let mut csv =
        std::io::BufWriter::new(std::fs::File::create(out_dir.join(format!("{tag}.csv")))?);
    writeln!(
        csv,
        "t,phase,throttle,brake,gear,rpm,speed_kmh,torque_nm,throttle_eff,traction,locked,limiter,\
         recoveries,cyl_resets,cycles,misfires,film_cycles,film_max,rms_db,{}",
        BANDS.map(|b| format!("db_{b}")).join(",")
    )?;

    let mut split = BandSplit::new();
    let mut t = 0.0;
    let mut first_recovery: Option<(f64, &str)> = None;
    let mut summaries = Vec::new();

    for phase in SCRIPT {
        if let Some(g) = phase.shift
            && !eng.shift_to(g)
        {
            println!(
                "  ! shift to {g} at {t:.1}s refused (gear {}, shifting {})",
                eng.gear(),
                eng.is_shifting()
            );
        }
        eng.set_throttle(phase.throttle);
        eng.set_brake(phase.brake);
        let start = eng.diagnostics();
        let mut sum = PhaseSummary {
            rpm_min: f64::INFINITY,
            ..Default::default()
        };
        let blocks = (phase.secs * SAMPLE_RATE as f64 / block_frames as f64).round() as usize;
        let (mut row_band, mut row_total, mut row_n) = ([0.0f64; 4], 0.0f64, 0usize);

        for b in 0..blocks {
            eng.render(&mut buf);
            wav.extend_from_slice(&buf);
            for fr in buf.as_chunks::<2>().0 {
                let m = 0.5 * (fr[0] as f64 + fr[1] as f64);
                let bands = split.run(m);
                for i in 0..4 {
                    row_band[i] += bands[i] * bands[i];
                }
                row_total += m * m;
                row_n += 1;
            }
            t += block_frames as f64 / SAMPLE_RATE as f64;
            let rpm = eng.rpm();
            sum.rpm_min = sum.rpm_min.min(rpm);
            sum.rpm_max = sum.rpm_max.max(rpm);

            if (b + 1) % rows_every == 0 || b + 1 == blocks {
                let d = eng.diagnostics();
                if d.recoveries > 0 && first_recovery.is_none() {
                    first_recovery = Some((t, phase.name));
                }
                writeln!(
                    csv,
                    "{t:.2},{},{},{},{},{rpm:.0},{:.1},{:.1},{:.3},{:.3},{},{},{},{},{},{},{},{:.3},{:.1},{}",
                    phase.name,
                    phase.throttle,
                    phase.brake,
                    eng.gear(),
                    eng.speed_ms() * 3.6,
                    eng.torque_nm(),
                    d.throttle_eff,
                    d.traction,
                    d.clutch_locked as u8,
                    d.limiter as u8,
                    d.recoveries,
                    d.cyl_resets,
                    d.cycles,
                    d.misfires,
                    d.film_cycles,
                    d.film_max,
                    db(row_total, row_n),
                    row_band.map(|s| format!("{:.1}", db(s, row_n))).join(","),
                )?;
                for i in 0..4 {
                    sum.band_sq[i] += row_band[i];
                }
                sum.total_sq += row_total;
                sum.n += row_n;
                (row_band, row_total, row_n) = ([0.0; 4], 0.0, 0);
            }
        }
        let end = eng.diagnostics();
        sum.misfires = end.misfires - start.misfires;
        sum.cycles = end.cycles - start.cycles;
        sum.film_cycles = end.film_cycles - start.film_cycles;
        sum.recoveries = end.recoveries - start.recoveries;
        sum.cyl_resets = end.cyl_resets - start.cyl_resets;
        summaries.push((phase.name, sum, end));
    }

    write_wav(&out_dir.join(format!("{tag}.wav")), &wav)?;

    println!(
        "\n{:<14} {:>12} {:>9} {:>9} {:>6} {:>6} {:>9}  {:>6} | band dB below total: {}",
        "phase",
        "rpm",
        "misfire%",
        "film-cyc",
        "recov",
        "cylNaN",
        "film_max",
        "rms",
        BANDS.join(" ")
    );
    for (name, s, end) in &summaries {
        let total = db(s.total_sq, s.n);
        let rel = s.band_sq.map(|b| format!("{:>6.1}", db(b, s.n) - total));
        println!(
            "{name:<14} {:>5.0}-{:<6.0} {:>8.1}% {:>9} {:>6} {:>6} {:>9.3}  {:>6.1} | {}",
            s.rpm_min,
            s.rpm_max,
            100.0 * s.misfires as f64 / s.cycles.max(1) as f64,
            s.film_cycles,
            s.recoveries,
            s.cyl_resets,
            end.film_max,
            total,
            rel.join(" ")
        );
    }
    match first_recovery {
        Some((t, p)) => {
            println!("\nfirst recovery (simulation rebuilt) by t={t:.1}s, in phase '{p}'")
        }
        None => println!("\nno recoveries"),
    }
    println!("wrote {}/{tag}.wav and .csv", out_dir.display());
    Ok(())
}
