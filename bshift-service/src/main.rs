mod audio;

use std::{
    thread::{sleep, spawn},
    time::Duration,
};

use bshift_core::controller::{
    DualSenseController, EventLoopConfig, LEFT_BUMPER_MASK, RIGHT_BUMPER_MASK, connect_device,
    run_controller_event_loop,
};

use crossbeam::channel::bounded;
use enginesynth_sim::{self, Controls, Engine, EngineConfig, QualityPreset};
use ringbuf::traits::{Observer, Producer, Split};
use tracing::{Level, debug, info};

use crate::audio::play_audio;

/// Defines the size limit that receiving event channels can have,
/// in order to reduce delays in events.
const MAX_CHAN_SIZE: usize = 4;

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_max_level(Level::DEBUG)
        .init();

    info!("Starting engine");

    let config = EngineConfig {
        preset: "yamaha_r1_crossplane".into(),
        quality: QualityPreset::Light,
        ..Default::default()
    };

    let controls = Controls {
        overrun_fuel: 0.15,
        liftoff_pops: 0.15,
        ..Default::default()
    };

    let mut eng = Engine::new(config, controls)?;

    let (brake_tx, brake_rx) = bounded::<u8>(MAX_CHAN_SIZE);
    let (shifter_tx, shifter_rx) = bounded::<u8>(MAX_CHAN_SIZE);
    let (throttle_tx, throttle_rx) = bounded::<u8>(MAX_CHAN_SIZE);

    let (mut sample_producer, sample_consumer) = ringbuf::HeapRb::<f32>::new(960 * 4).split();
    let _stream = play_audio(sample_consumer)?;

    spawn(move || {
        let mut output_buffer = [0.0f32; 960];
        loop {
            // we sleep while the buffer loads up so we dont get choppy
            while sample_producer.vacant_len() < output_buffer.len() {
                sleep(Duration::from_millis(1));
            }

            eng.render(&mut output_buffer);
            sample_producer.push_slice(&output_buffer);

            // Handle shifting events
            if let Ok(val) = shifter_rx.try_recv()
                && val != 0
            {
                let is_left = (val & LEFT_BUMPER_MASK) != 0;
                let is_right = (val & RIGHT_BUMPER_MASK) != 0;

                // Downshift
                if is_left
                    && !eng.is_shifting()
                    && eng.gear().checked_sub(1).is_some_and(|v| v >= 1)
                {
                    eng.shift_to(eng.gear() - 1);
                }

                // Upshift
                if is_right && !eng.is_shifting() && eng.gear() < eng.gear_count() {
                    eng.shift_to(eng.gear() + 1);
                }

                debug!("Shifted to: {}", eng.gear());
            }

            if let Ok(val) = throttle_rx.try_recv() {
                debug!("Throttle: {val}");
                eng.set_throttle((val as f64 / 255.0).clamp(0.0, 1.0));
            }

            if let Ok(val) = brake_rx.try_recv() {
                debug!("Received brake: {val}");
                eng.set_brake((val as f64 / 255.0).clamp(0.0, 1.0));
            }
        }
    });

    let device = connect_device()?;
    let controller = DualSenseController::default();

    let config = EventLoopConfig {
        device,
        brake_tx,
        shifter_tx,
        throttle_tx,
        controller,
    };

    run_controller_event_loop(config)?;

    Ok(())
}
