#![allow(unused)]
mod audio;

use std::{
    thread::{sleep, spawn},
    time::Duration,
};

use bshift_core::controller::dualsense::{
    ControllerListener, ControllerListenerConfig, DualSenseController, DualSenseTrigger,
    ShiftAction::{self},
    connect_controller_device,
};

use crossbeam::channel::bounded;
use enginesynth_sim::{
    self, Controls, Engine, EngineConfig, QualityPreset, SAMPLE_RATE, VehiclePreset,
};
use ringbuf::{
    HeapRb,
    traits::{Observer, Producer, Split},
};
use tracing::{Level, debug, info, trace};

use crate::audio::{
    dsp::{LowpassFilter, MIN_HZ, rpm_to_cutoff_hz},
    play_engine_audio,
};

const VACANT_SLEEP: u64 = 1;
const GEAR_CHANGE_INCREMENT: usize = 1;
const SOUND_OUTPUT_BUF_SIZE: usize = 960;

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

    let mut engine_control = Engine::new(config, controls)?;

    let device = connect_controller_device()?;
    let controller = DualSenseController::default();

    let config = ControllerListenerConfig { device, controller };
    let mut input_control = ControllerListener::new(config);

    let (mut sample_producer, sample_consumer) =
        HeapRb::<f32>::new(SOUND_OUTPUT_BUF_SIZE * 4).split();

    // NOTE: do not drop this stream, or else no sound will come out.
    let _stream = play_engine_audio(sample_consumer)?;
    let mut audio_filter = LowpassFilter::new(SAMPLE_RATE as f64, 300.0);

    let mut engine_sound_output_buf = [0.0f32; SOUND_OUTPUT_BUF_SIZE];
    loop {
        // we sleep while the buffer loads up so we dont get choppy
        while sample_producer.vacant_len() < engine_sound_output_buf.len() {
            sleep(Duration::from_millis(VACANT_SLEEP));
        }

        // NOTE: these two must be called in this EXACT ORDER:
        // 1. read_device_input_buffer
        // 2. eng.render.
        // reversing the order causes a delay in input response.
        input_control.read_device_input_buffer()?;
        engine_control.render(&mut engine_sound_output_buf);

        // OPTIONAL: can filter down the stream to mimic being inside a car if you want.
        audio_filter.set_filter_level(rpm_to_cutoff_hz(
            engine_control.rpm(),
            engine_control.idle_rpm(),
            engine_control.redline_rpm(),
        ));

        audio_filter.process_stereo_samples(&mut engine_sound_output_buf);
        sample_producer.push_slice(&engine_sound_output_buf);

        input_control.on_gear_change(|action| {
            let can_shift_down = !engine_control.is_shifting()
                && engine_control
                    .gear()
                    .checked_sub(GEAR_CHANGE_INCREMENT)
                    .is_some_and(|v| v >= 1);

            let can_shift_up = !engine_control.is_shifting()
                && engine_control.gear() < engine_control.gear_count();

            // TODO: 2026-12-07 - Handle neutral action to rev to limiter
            match action {
                ShiftAction::Down if can_shift_down => {
                    debug!("Shifting down");
                    engine_control.shift_to(engine_control.gear() - GEAR_CHANGE_INCREMENT);
                }

                ShiftAction::Up if can_shift_up => {
                    debug!("Shifting up");
                    engine_control.shift_to(engine_control.gear() + GEAR_CHANGE_INCREMENT);
                }
                _ => {}
            }
        });

        input_control.on_trigger_change(DualSenseTrigger::RightTrigger, |val| {
            trace!("Throttle: {val}");
            engine_control.set_throttle((val as f64 / 255.0).clamp(0.0, 1.0));
        });

        input_control.on_trigger_change(DualSenseTrigger::LeftTrigger, |val| {
            trace!("Received brake: {val}");
            engine_control.set_brake((val as f64 / 255.0).clamp(0.0, 1.0));
        });

        tracing::trace!("RPM: {}", engine_control.rpm());
    }
}
