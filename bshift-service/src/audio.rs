use std::collections::VecDeque;

use anyhow::anyhow;
use cpal::traits::{HostTrait, StreamTrait};
use rodio::{DeviceTrait, Player};

pub fn play_audio(audio_ringbuf: VecDeque<f32>) -> anyhow::Result<()> {
    let host = cpal::default_host();
    let device = host.default_output_device().expect("some device present");
    let config = device.default_output_config()?;

    let stream = device.build_output_stream(config.config(), on_data, on_error, None)?;

    stream.play()?;
    Ok(())
}

fn on_data(data: &mut [f32], _: &cpal::OutputCallbackInfo) {
    todo!("Implement reading from buffer into the data")
}

fn on_error(err: cpal::Error) {
    todo!("Handle errors more effectively")
}
