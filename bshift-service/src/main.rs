mod audio;

use std::time::Duration;

use bshift_core::controller::{
    DualSenseController, EventLoopConfig, LEFT_BUMPER_MASK, RIGHT_BUMPER_MASK, connect_device,
    run_controller_event_loop,
};

use enginesynth_sim::{self, Controls, Engine, EngineConfig};
use ringbuf::traits::{Observer, Producer, Split};
use watch::channel;

use crate::audio::play_audio;

pub struct EngineState {
    pub gear: usize,
    pub gear_count: usize,
}

impl EngineState {
    pub fn upshift(&mut self) {
        if self.gear + 1 > self.gear_count {
            return;
        }
        self.gear += 1;
    }

    pub fn downshift(&mut self) {
        if let Some(new_gear) = self.gear.checked_sub(1) {
            self.gear = new_gear;
        }
    }
}

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt().init();

    tracing::info!("Starting engine");
    let config = EngineConfig {
        preset: "yamaha_r1_crossplane".into(),
        quality: enginesynth_sim::QualityPreset::Light,
        start_rpm: 1200.0,
        ..Default::default()
    };

    let controls = Controls {
        overrun_fuel: 50.5,
        ..Default::default()
    };

    let mut eng = Engine::new(config, controls)?;

    eng.shift_to(0);

    let (brake_tx, mut brake_rx) = channel(0u8);
    let (shifter_tx, mut shifter_rx) = channel(0u8);
    let (throttle_tx, mut throttle_rx) = channel(0u8);

    let (mut sample_producer, sample_consumer) = ringbuf::HeapRb::<f32>::new(960 * 4).split();
    let _stream = play_audio(sample_consumer)?;

    let mut state = EngineState {
        gear: eng.gear(),
        gear_count: eng.gear_count(),
    };

    std::thread::spawn(move || {
        let mut output_buffer = [0.0f32; 960];
        loop {
            // we sleep while the buffer loads up so we dont get choppy
            while sample_producer.vacant_len() < output_buffer.len() {
                std::thread::sleep(Duration::from_millis(10));
            }

            eng.render(&mut output_buffer);
            sample_producer.push_slice(&output_buffer);

            if let Some(val) = shifter_rx.get_if_new().filter(|&v| v != 0) {
                let is_left = (val & LEFT_BUMPER_MASK) != 0;
                let is_right = (val & RIGHT_BUMPER_MASK) != 0;

                if is_left && !eng.is_shifting() {
                    tracing::debug!("Shifting down");
                    state.downshift();
                }

                if is_right && !eng.is_shifting() {
                    tracing::debug!("Shifting up");
                    state.upshift();
                }

                eng.shift_to(state.gear);
                tracing::debug!("Shifted to: {}", eng.gear());
            }

            if let Some(val) = throttle_rx.get_if_new() {
                tracing::debug!("Throttle: {val}");
                eng.set_throttle((val as f64 / 255.0).clamp(0.0, 1.0));
            }

            if let Some(val) = brake_rx.get_if_new() {
                tracing::debug!("Received brake: {val}");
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
