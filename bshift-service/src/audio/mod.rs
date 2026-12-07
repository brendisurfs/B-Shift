pub mod dsp;
use cpal::{
    Stream,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use ringbuf::traits::Consumer;

pub fn play_engine_audio(mut consumer: ringbuf::HeapCons<f32>) -> anyhow::Result<Stream> {
    let host = cpal::default_host();
    let device = host.default_output_device().expect("some device present");
    tracing::info!("{:?}", device);

    let mut config = device.default_output_config()?.config();

    config.sample_rate = 48_000;

    tracing::debug!(
        "Sample rate: {:?} | Chan: {:?}",
        config.sample_rate,
        config.channels
    );

    let on_data = move |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
        let sample_count = consumer.pop_slice(data);
        data[sample_count..].fill(0.0);
    };

    let stream = device.build_output_stream(config, on_data, on_error, None)?;

    stream.play()?;

    Ok(stream)
}

fn on_error(err: cpal::Error) {
    tracing::error!(%err);
}
