//! `controller.rs` holds the logic for reading data off of generic game controllers, such as the
//! Playstation 5 DualSense controller.
//! The logic to mask over different trigger/bumper combinations is initially set up for the
//! playstations controller at the time of writing (2026-12-04), however, it is my goal to make it
//! generic as possible when I have access to more controllers.

use std::time::Duration;

use anyhow::anyhow;
use crossbeam::channel::{Sender, TrySendError, tick};
use hidapi::HidDevice;
use tracing::{debug, trace};

use crate::controller;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShiftAction {
    Up,
    Down,
    Neutral,
}

// The chord to match on shifting to neutral
const NEUTRAL_CHORD_NUM: u8 = 3;
pub const LEFT_BUMPER_MASK: u8 = 0b0001;
pub const RIGHT_BUMPER_MASK: u8 = 0b0010;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct BumperState(u8);

impl BumperState {
    const MASK: u8 = 0b1111; // upper bits are Share/Options/L3/R3

    fn from_report_byte(byte: u8) -> Self {
        Self(byte & Self::MASK)
    }

    pub fn held(&self, button: u8) -> bool {
        self.0 & button != 0
    }

    /// Buttons that went down since `old`.
    pub fn pressed_since(self, old: Self) -> u8 {
        self.0 & !old.0
    }

    /// Buttons that were released since `old`.
    pub fn released_since(self, old: Self) -> u8 {
        old.0 & !self.0
    }

    /// Exact chord, e.g. `L1 | R2`. Match on this for non-overlapping actions.
    pub fn chord(self) -> u8 {
        self.0
    }
}

// one of the controllers I know how to implement
#[derive(Default)]
pub struct DualSenseController {
    bumper_state: BumperState,
    throttle_state: u8,
    brake_state: u8,
}

#[derive(Clone, Copy)]
pub enum DualSenseTrigger {
    LeftTrigger = 5,
    RightTrigger = 6,
}

impl DualSenseController {
    const LDPAD_X: usize = 1;
    const LDPAD_Y: usize = 2;
    const RDPAD_X: usize = 3;
    const RDPAD_Y: usize = 4;
    const BUMPERS: usize = 9; // index for bumper in input buf.

    pub(crate) fn on_trigger_change<F>(
        &mut self,
        trigger: DualSenseTrigger,
        buf: &[u8],
        callback_fn: F,
    ) where
        F: FnOnce(u8),
    {
        let Some(&byte) = buf.get(trigger as usize) else {
            return;
        };

        let old_trigger_state = match trigger {
            DualSenseTrigger::LeftTrigger => self.brake_state,
            DualSenseTrigger::RightTrigger => self.throttle_state,
        };

        if byte != old_trigger_state {
            match trigger {
                DualSenseTrigger::LeftTrigger => {
                    self.brake_state = byte;
                }
                DualSenseTrigger::RightTrigger => {
                    self.throttle_state = byte;
                }
            }

            callback_fn(byte);
        }
    }

    pub(crate) fn on_bumper_change<F>(&mut self, buf: &[u8], callback_fn: F)
    where
        F: FnOnce(BumperState),
    {
        let Some(&byte) = buf.get(Self::BUMPERS) else {
            return;
        };

        let old_state = self.bumper_state;
        let new_state = BumperState::from_report_byte(byte);

        if new_state != old_state {
            self.bumper_state = new_state;
            callback_fn(new_state);
        }
    }

    pub fn on_chord<F>(&mut self, buf: &[u8], callback_fn: F)
    where
        F: FnOnce(BumperState, BumperState),
    {
    }
}

/// PS5 DualSense vendor_id
pub const VID: u16 = 1356;

/// PS5 DualSense product_id
pub const PID: u16 = 3302;

const MAX_READ_TIMEOUT: i32 = 1000;

/// Connects to the dualsense controller (other controllers will be added later)
pub fn connect_controller_device() -> anyhow::Result<HidDevice> {
    let api = hidapi::HidApi::new()?;
    let device = api.open(VID, PID)?;
    tracing::debug!("{:?}", device.get_product_string());

    Ok(device)
}

pub struct ControllerListenerConfig {
    pub device: HidDevice,
    pub controller: DualSenseController,
    // send channel to send bumper updates to whoever is listening
    // just putting u8 for now so that I have something to read, will put a useful value later
    // after I have thought through the design more.
    // pub shifter_tx: Sender<ShiftAction>,
    // Same with throttle and brake, I will replace this with a more appropriate value when  I go back to
    // revise the system.
    // pub brake_tx: Sender<u8>,
    // pub throttle_tx: Sender<u8>,
}

pub struct ControllerListener {
    device: HidDevice,
    controller: DualSenseController,
    event_buffer: [u8; 10],
    read_length: usize,
}

impl ControllerListener {
    pub fn new(config: ControllerListenerConfig) -> Self {
        Self {
            device: config.device,
            controller: config.controller,
            event_buffer: [0u8; 10],
            read_length: 0,
        }
    }

    pub fn on_trigger_change<F>(&mut self, trigger: DualSenseTrigger, callback_fn: F)
    where
        F: FnOnce(u8),
    {
        self.controller.on_trigger_change(
            trigger,
            &self.event_buffer[..self.read_length],
            callback_fn,
        );
    }

    pub fn on_gear_change<F>(&mut self, callback_fn: F)
    where
        F: FnOnce(ShiftAction),
    {
        // paddle shifters
        self.controller
            .on_bumper_change(&self.event_buffer[..self.read_length], |new| {
                if new.chord() == NEUTRAL_CHORD_NUM {
                    callback_fn(ShiftAction::Neutral);
                    return;
                }

                if (new.0 & LEFT_BUMPER_MASK) != 0 {
                    callback_fn(ShiftAction::Down);
                    return;
                }
                if (new.0 & RIGHT_BUMPER_MASK) != 0 {
                    callback_fn(ShiftAction::Up);
                }
            });
    }

    pub fn read_device_input_buffer(&mut self) -> anyhow::Result<()> {
        let len = self
            .device
            .read_timeout(&mut self.event_buffer, MAX_READ_TIMEOUT)?;

        self.read_length = len;
        if len == 0 {
            return Err(anyhow!("Read length was 0"));
        }

        Ok(())
    }
}

// NOTE: controller will later be generic so that any type of controller that has 4 trigger buttons
// can be supported, as well as maybe wheels and pedals.
// For now, as of writing this 2026-12-04, its only a dualsense because thats all i have.
// TODO: implement a signal that can cancel the loop safely on close.
// pub fn run_controller_event_loop(cfg: ControllerListenerConfig) -> anyhow::Result<()> {
//     let ControllerListenerConfig {
//         device,
//         mut controller,
//         shifter_tx,
//         throttle_tx,
//         brake_tx,
//     } = cfg;
//
//     // size of the controls coming in
//     let mut buf = [0u8; 10];
//
//     // NON-TERMINATING
//     while tick(Duration::from_millis(10)).recv().is_ok() {
//         let len = device.read_timeout(&mut buf, MAX_READ_TIMEOUT)?;
//         if len == 0 {
//             continue;
//         }
//
//         // brake
//         controller.on_trigger_change(DualSenseTriggers::LeftTrigger, &buf[..len], |val| {
//             if let Err(TrySendError::Disconnected(_)) = brake_tx.try_send(val) {
//                 tracing::error!("Brake queue has disconnected, unable to send event");
//             };
//         });
//
//         // throttle
//         controller.on_trigger_change(DualSenseTriggers::RightTrigger, &buf[..len], |val| {
//             if let Err(TrySendError::Disconnected(_)) = throttle_tx.try_send(val) {
//                 tracing::error!("Throttle queue has disconnected");
//             };
//         });
//
//         // paddle shifters
//         controller.on_bumper_change(&buf[..len], |new| {
//             if new.chord() == NEUTRAL_CHORD_NUM {
//                 shifter_tx.send(ShiftAction::Neutral);
//             }
//
//             let shift_action = if (new.0 & LEFT_BUMPER_MASK) != 0 {
//                 ShiftAction::Down
//             } else if (new.0 & RIGHT_BUMPER_MASK) != 0 {
//                 ShiftAction::Up
//             } else {
//                 return;
//             };
//
//             if shifter_tx.try_send(shift_action).is_err() {
//                 tracing::warn!("Queue full, dropping event: {shift_action:?}");
//             };
//         });
//     }
//
//     Ok(())
// }
//
// // wireless/bluetooth mapping checks 12/06/2026
// // Since the bit fields change for a wireless or Bluetooth connected controller,
// // this needs to be updated to check whether the connection is via Bluetooth or via USB
// #[cfg(test)]
// mod tests {
//     use crate::controller::dualsense::{BumperState, MAX_READ_TIMEOUT, PID, VID};
//
//     #[test]
//     fn test_wireless_mapping() {
//         const BUMPER_INDEX: usize = 10; // index for bumper in input buf.
//         const MASK: u8 = 0b1111; // upper bits are Share/Options/L3/R3
//         let api = hidapi::HidApi::new().expect("hidapi should open");
//         let device = api.open(VID, PID).expect("api should open");
//         dbg!(device.get_product_string(), device.get_device_info());
//
//         // size of the controls coming in
//         let mut buf = [0u8; 12];
//
//         // NON-TERMINATING
//         //     loop {
//         //         let len = device
//         //             .read_timeout(&mut buf, MAX_READ_TIMEOUT)
//         //             .expect("read timeout");
//         //
//         //         if len == 0 {
//         //             continue;
//         //         }
//         //
//         //         let Some(b) = buf.get(BUMPER_INDEX) else {
//         //             continue;
//         //         };
//         //
//         //         let state = BumperState::from_report_byte(*b);
//         //     }
//     }
// }
