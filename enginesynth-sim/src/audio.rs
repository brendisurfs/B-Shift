//! Decimation from the simulation rate to 48 kHz, and WAV output.

pub struct Decim {
    taps: Vec<f64>,
    buf: Vec<f64>,
    pos: usize,
    k: usize,
    phase: usize,
}

impl Decim {
    pub fn new(k: usize) -> Self {
        let m = 24 * k;
        let n = 2 * m + 1;
        let fc = 0.45 / k as f64; // cycles per input sample
        let mut taps = vec![0.0; n];
        let mut sum = 0.0;
        for i in 0..n {
            let x = i as f64 - m as f64;
            let sinc = if x == 0.0 {
                2.0 * fc
            } else {
                (2.0 * std::f64::consts::PI * fc * x).sin() / (std::f64::consts::PI * x)
            };
            let w = 0.42 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / (n - 1) as f64).cos()
                + 0.08 * (4.0 * std::f64::consts::PI * i as f64 / (n - 1) as f64).cos();
            taps[i] = sinc * w;
            sum += taps[i];
        }
        for t in taps.iter_mut() {
            *t /= sum;
        }
        Decim {
            taps,
            buf: vec![0.0; n],
            pos: 0,
            k,
            phase: 0,
        }
    }

    #[inline]
    pub fn push(&mut self, x: f64) -> Option<f64> {
        let n = self.buf.len();
        self.buf[self.pos] = x;
        self.pos = (self.pos + 1) % n;
        self.phase += 1;
        if self.phase < self.k {
            return None;
        }
        self.phase = 0;
        let mut acc = 0.0;
        let (a, b) = self.buf.split_at(self.pos);
        let mut ti = 0;
        for v in b.iter().chain(a.iter()) {
            acc += v * self.taps[ti];
            ti += 1;
        }
        Some(acc)
    }
}
