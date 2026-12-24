//! Loudness in LUFS (ITU-R BS.1770, mono): K-weighting, 400 ms blocks, two gates.

use std::f64::consts::PI;

struct Biquad {
    b: [f64; 3],
    a: [f64; 3],
}

impl Biquad {
    fn run(&self, x: &[f32]) -> Vec<f64> {
        let (mut x1, mut x2, mut y1, mut y2) = (0.0, 0.0, 0.0, 0.0);
        x.iter()
            .map(|&s| {
                let s = s as f64;
                let y = self.b[0] * s + self.b[1] * x1 + self.b[2] * x2 - self.a[1] * y1 - self.a[2] * y2;
                x2 = x1;
                x1 = s;
                y2 = y1;
                y1 = y;
                y
            })
            .collect()
    }
}

/// The two K-weighting stages for any sample rate (the standard's constants, bilinear transform).
fn k_weighting(fs: f64) -> [Biquad; 2] {
    // Stage 1: high shelf (+4 dB around 1.68 kHz).
    let (f0, g, q) = (1681.974450955533, 3.999843853973347, 0.7071752369554196);
    let k = (PI * f0 / fs).tan();
    let vh = 10f64.powf(g / 20.0);
    let vb = vh.powf(0.4996667741545416);
    let a0 = 1.0 + k / q + k * k;
    let shelf = Biquad {
        b: [(vh + vb * k / q + k * k) / a0, 2.0 * (k * k - vh) / a0, (vh - vb * k / q + k * k) / a0],
        a: [1.0, 2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
    };
    // Stage 2: high pass at 38 Hz.
    let (f0, q) = (38.13547087602444, 0.5003270373238773);
    let k = (PI * f0 / fs).tan();
    let a0 = 1.0 + k / q + k * k;
    let hp = Biquad { b: [1.0, -2.0, 1.0], a: [1.0, 2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0] };
    [shelf, hp]
}

/// Integrated loudness in LUFS, or `None` when the recording is shorter than one block or everything
/// is below the absolute gate (-70 LUFS), i.e. there is no sound to measure.
pub(super) fn integrated_lufs(x: &[f32], fs: u32) -> Option<f64> {
    let fsf = fs as f64;
    let [s1, s2] = k_weighting(fsf);
    let y = s2.run(&s1.run(x).iter().map(|&v| v as f32).collect::<Vec<_>>());
    let block = (0.4 * fsf) as usize;
    let hop = (0.1 * fsf) as usize;
    if block == 0 || hop == 0 || y.len() < block {
        return None;
    }
    let mut energies = Vec::new();
    let mut start = 0;
    while start + block <= y.len() {
        let e: f64 = y[start..start + block].iter().map(|v| v * v).sum::<f64>() / block as f64;
        energies.push(e);
        start += hop;
    }
    let lufs = |e: f64| -0.691 + 10.0 * e.log10();
    let above: Vec<f64> = energies.iter().copied().filter(|&e| lufs(e) > -70.0).collect();
    if above.is_empty() {
        return None;
    }
    let mean = above.iter().sum::<f64>() / above.len() as f64;
    let rel = lufs(mean) - 10.0;
    let gated: Vec<f64> = above.into_iter().filter(|&e| lufs(e) > rel).collect();
    if gated.is_empty() {
        return None;
    }
    Some(lufs(gated.iter().sum::<f64>() / gated.len() as f64))
}
