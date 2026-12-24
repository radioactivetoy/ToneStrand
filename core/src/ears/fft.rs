//! A small radix-2 FFT, enough for averaged spectra. No dependencies.

use std::f64::consts::PI;

/// In-place FFT of `re`/`im` (same power-of-two length).
pub(super) fn fft(re: &mut [f64], im: &mut [f64]) {
    let n = re.len();
    debug_assert!(n.is_power_of_two() && im.len() == n);
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = -2.0 * PI / len as f64;
        let (wr, wi) = (ang.cos(), ang.sin());
        for start in (0..n).step_by(len) {
            let (mut cr, mut ci) = (1.0, 0.0);
            for k in 0..len / 2 {
                let (a, b) = (start + k, start + k + len / 2);
                let tr = re[b] * cr - im[b] * ci;
                let ti = re[b] * ci + im[b] * cr;
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
                let ncr = cr * wr - ci * wi;
                ci = cr * wi + ci * wr;
                cr = ncr;
            }
        }
        len <<= 1;
    }
}

/// Averaged power spectrum (Welch: Hann window, 50 % overlap). Returns `size / 2 + 1` bins of power per
/// bin. Only the relative levels matter to the callers.
pub(super) fn power_spectrum(x: &[f32], size: usize) -> Vec<f64> {
    let window: Vec<f64> = (0..size).map(|i| 0.5 - 0.5 * (2.0 * PI * i as f64 / size as f64).cos()).collect();
    let wsum: f64 = window.iter().map(|w| w * w).sum();
    let mut acc = vec![0.0; size / 2 + 1];
    let mut frames = 0usize;
    let hop = size / 2;
    let mut start = 0;
    while start + size <= x.len() {
        let mut re: Vec<f64> = (0..size).map(|i| x[start + i] as f64 * window[i]).collect();
        let mut im = vec![0.0; size];
        fft(&mut re, &mut im);
        for (k, a) in acc.iter_mut().enumerate() {
            let scale = if k == 0 || k == size / 2 { 1.0 } else { 2.0 };
            *a += scale * (re[k] * re[k] + im[k] * im[k]) / wsum;
        }
        frames += 1;
        start += hop;
    }
    if frames > 0 {
        for a in &mut acc {
            *a /= frames as f64;
        }
    }
    acc
}
