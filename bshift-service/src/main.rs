mod audio;

use std::{
    thread::{sleep, spawn},
    time::Duration,
};

use bshift_core::controller::dualsense::{
    DualSenseController, EventLoopConfig,
    ShiftAction::{self},
    connect_controller_device, run_controller_event_loop,
};

use crossbeam::channel::bounded;
use enginesynth_sim::{self, Controls, Engine, EngineConfig, QualityPreset, VehiclePreset};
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
        preset: VehiclePreset::Flat8,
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
    let (throttle_tx, throttle_rx) = bounded::<u8>(MAX_CHAN_SIZE);
    let (shifter_tx, shifter_rx) = bounded::<ShiftAction>(MAX_CHAN_SIZE);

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
            // TODO: Handle neutral events later to rev to the moon
            if let Ok(val) = shifter_rx.try_recv() {
                match val {
                    ShiftAction::Down => {
                        if !eng.is_shifting() && eng.gear().checked_sub(1).is_some_and(|v| v >= 1) {
                            debug!("Shifting down");
                            eng.shift_to(eng.gear() - 1);
                        }
                    }

                    ShiftAction::Up => {
                        if !eng.is_shifting() && eng.gear() < eng.gear_count() {
                            debug!("Shifting up");
                            eng.shift_to(eng.gear() + 1);
                        }
                    }

                    ShiftAction::Neutral => debug!("hit neutral"),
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

            tracing::debug!("RPM: {}", eng.rpm());
        }
    });

    let device = connect_controller_device()?;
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
