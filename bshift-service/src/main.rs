mod audio;
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

use bshift_core::controller::{
    DualSenseController, EventLoopConfig, LEFT_BUMPER_MASK, RIGHT_BUMPER_MASK, connect_device,
    run_controller_event_loop,
};

use enginesynth_sim::{self, Engine, EngineConfig};
use watch::channel;

pub struct State {
    pub gear: usize,
    pub gear_count: usize,
}

impl State {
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
    println!("Hello, world!");
    let mut eng = Engine::new(EngineConfig {
        preset: "triumph_daytona_675".into(),
        ..Default::default()
    })?;

    let (brake_tx, mut brake_rx) = channel(0u8);
    let (shifter_tx, mut shifter_rx) = channel(0u8);
    let (throttle_tx, mut throttle_rx) = channel(0u8);

    let queue = Arc::new(Mutex::new(VecDeque::<[f32; 128]>::new()));

    let eng_queue = queue.clone();

    let mut state = State {
        gear: 0,
        gear_count: eng.gear_count(),
    };

    std::thread::spawn(move || {
        let mut out = [0.0f32; 128];
        loop {
            eng.render(&mut out);

            if let Some(val) = shifter_rx.get_if_new() {
                // ignore zero values
                if val == 0 {
                    continue;
                }

                let is_left = (val & LEFT_BUMPER_MASK) != 0;
                let is_right = (val & RIGHT_BUMPER_MASK) != 0;

                if is_left {
                    state.downshift();
                }

                if is_right {
                    state.upshift();
                }

                eng.shift_to(state.gear);
                println!("Shifted to: {}", eng.gear());
            }

            if let Some(val) = throttle_rx.get_if_new() {
                println!("Throttle: {val}");
                eng.set_throttle((val as f64 / 255.0).clamp(0.0, 1.0));
            }

            if let Some(val) = brake_rx.get_if_new() {
                println!("Received brake: {val}");
                eng.set_brake((val as f64 / 255.0).clamp(0.0, 1.0));
            }
        }
    });

    let device = connect_device()?;
    let controller = DualSenseController::default();

    let config = EventLoopConfig {
        device,
        brake_tx,
        bumper_tx: shifter_tx,
        throttle_tx,
        controller,
    };

    run_controller_event_loop(config)?;

    Ok(())
}
