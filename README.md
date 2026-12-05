# B-Shift


## Status

Audio comes through and you can use a DualSense controller with it! to run: `cargo r --bin bshift-service --release`. Make sure your controller is plugged in or connected before you run it, or it will not run (hot plugging not configured yet). 

## Description

The purpose of this project is to explore an open library for implementing eShift into EVs.

As EVs become more prominent and more accessible, I believe a majority of people who are very much into cars, into the art of driving, the art of working through gears, need some sort of motivation to convert over to an EV.
Currently, EVs leave a lot to be desired for people who enjoy the interactive aspect of driving, and I hope to explore that missing piece.
Of course, this is not automotive industry ready, but it should provide basic building blocks in case anyone comes across it.

This was originally inspired by Hyundai's IONIQ 5 N, which features paddle shifters, emulating a gearbox and traditional engine power curves.
When I found out about this, I was hooked. I thought this was the coolest idea in the world.
I am not a math wizard, so getting comfortable with the math will take a bit of time.
But I am incredibly determined to do this.

## Goals

- [ ] Create a library that provides the correct calculations for all the necessary units of measurement to emulate a gearbox and engine. (IN PROGRESS)

- [ ] Integrate with [enginesynth](https://github.com/joelev/enginesynth) to emulate various engine noises, that can be output to a system audio device. (IN PROGRESS)

- [ ] Expose a user-facing service to interface with, allowing people to plug in game controllers, steering wheels, etc. (TODO)

- [ ] Expose an interface to interact with a CAN bus, allowing for robotics and mechanics enthusiasts to integrate the system into a model electric vehicle project. (TODO)

- [ ] Put this whole system on a board. (TODO?)

_NOTE_

> I have the intention to put this on a board for embedding into hardware projects, but I have zero clue what I want to target right now.
> If you read this and have a suggestion, please open an issue so we can discuss it and I can learn. Thank you!

## Pieces

### bshift-core

Holds all the base logic and math for converting units, calculating power, rpm, torque.

### bshift-service 

The interaction point for external input. Will allow for game controller input and CAN bus.

### enginesynth

`enginesynth-sim` is the `sim` crate of enginesynth (MIT, see `enginesynth-sim/LICENSE`) turned into a library.
It renders engine audio for a preset engine and its vehicle, driven live by the components in `bshift-core`.


> Example:

```rust
use enginesynth_sim::{Engine, EngineConfig};

let mut engine = Engine::new(EngineConfig::new("honda_k20a"))?;   // see Engine::presets()
engine.set_throttle(0.8);          // inputs from the controller / CAN bus, any time
engine.set_mixture(1.1);           // fueling: mixture, overrun fuel, lift-off pops
engine.shift_to(2);                // B-Shift decides when; the engine only applies the torque cut
let mut block = [0f32; 960];       // 10 ms of interleaved stereo at SAMPLE_RATE (48 kHz)
engine.render(&mut block);         // hand this to the audio device
let rpm = engine.rpm();            // read back for B-Shift's own logic
```

Shift logic and coordination lives in B-Shift, not in the audio crate. 
Run its tests with `cargo test --release -p enginesynth-sim`.

## Current System Design

Please see `SystemDiagram.drawio` for the connection outline. 

--- References
[Porsche E-Shift Explained](https://newsroom.porsche.com/en/2026/products/porsche-e-shift-electromobility-43019.html)
[Hyundai N e-shift manual](https://ownersmanual.hyundai.com/full_webhelp/NE1N/2026/en_US/id23BS9L00GE9.html)
[Hyundai N Active Sound+](https://ownersmanual.hyundai.com/full_webhelp/NE1N/2026/en_US/id23BS9L00K4Y.html)

