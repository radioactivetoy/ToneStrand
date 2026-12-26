//! What the driver's buffer callback does with each block: read the recorded channels, write the played ones.
//! Kept free of drivers and raw pointers (the callback hands in byte slices) so it is tested like any other code,
//! including running it again for a second take, which is where a first version broke.

use super::samples::SampleType;

pub struct Capture {
    inputs: Vec<SampleType>,
    outputs: Vec<SampleType>,
    recorded: Vec<Vec<f32>>,
    play: Vec<f32>,
    played: usize,
    frames: usize,
    target: usize,
    done: bool,
}

impl Capture {
    pub fn new(inputs: Vec<SampleType>, outputs: Vec<SampleType>) -> Capture {
        let recorded = vec![Vec::new(); inputs.len()];
        Capture { inputs, outputs, recorded, play: Vec::new(), played: 0, frames: 0, target: 0, done: false }
    }

    /// Starts a take of `frames` samples per channel, playing `play` (silence after it ends) on every output.
    /// Can be called again for the next take: nothing of the last one is kept.
    pub fn start(&mut self, frames: usize, play: Vec<f32>) {
        self.recorded.iter_mut().for_each(|r| {
            r.clear();
            r.reserve(frames);
        });
        (self.play, self.played, self.frames, self.target, self.done) = (play, 0, 0, frames, false);
    }

    /// Bytes per sample of each recorded / played channel.
    pub fn input_widths(&self) -> Vec<usize> {
        self.inputs.iter().map(|t| t.bytes()).collect()
    }

    /// Bytes per sample of the k-th recorded channel (0 past the last): no allocation, for the driver's callback.
    pub fn input_width(&self, k: usize) -> usize {
        self.inputs.get(k).map_or(0, |t| t.bytes())
    }

    pub fn output_width(&self, k: usize) -> usize {
        self.outputs.get(k).map_or(0, |t| t.bytes())
    }

    pub fn output_widths(&self) -> Vec<usize> {
        self.outputs.iter().map(|t| t.bytes()).collect()
    }

    /// How many frames of this take have gone by (what the driver has really delivered).
    pub fn frames(&self) -> usize {
        self.frames
    }

    pub fn done(&self) -> bool {
        self.done
    }

    /// One block of `frames` samples. `inputs[k]` and `outputs[k]` are the driver's buffers for the k-th channel opened
    /// (a slice shorter than needed is ignored rather than trusted).
    pub fn process(&mut self, inputs: &[&[u8]], outputs: &mut [&mut [u8]], frames: usize) {
        for ((buf, ty), rec) in inputs.iter().zip(&self.inputs).zip(self.recorded.iter_mut()) {
            let w = ty.bytes();
            for i in 0..frames {
                if rec.len() >= self.target {
                    break;
                }
                if let Some(s) = buf.get(i * w..(i + 1) * w) {
                    rec.push(ty.decode(s));
                }
            }
        }
        for (buf, ty) in outputs.iter_mut().zip(&self.outputs) {
            let w = ty.bytes();
            for i in 0..frames {
                let v = self.play.get(self.played + i).copied().unwrap_or(0.0);
                if let Some(s) = buf.get_mut(i * w..(i + 1) * w) {
                    ty.encode(v, s);
                }
            }
        }
        self.played += frames;
        self.frames += frames;
        if frames > 0 && self.frames >= self.target + frames {
            self.done = true;
        }
    }

    /// The recorded channels. The same number of (now empty) channels stay, so the next take can start.
    pub fn take(&mut self) -> Vec<Vec<f32>> {
        self.target = 0; // a block that arrives late records nothing
        self.recorded.iter_mut().map(std::mem::take).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f32_block(v: f32, n: usize) -> Vec<u8> {
        (0..n).flat_map(|_| v.to_le_bytes()).collect()
    }

    fn run(c: &mut Capture, frames: usize, block: usize) -> Vec<Vec<f32>> {
        let ty = SampleType::Float32;
        let (a, b) = (f32_block(0.25, block), f32_block(-0.5, block));
        let mut out = vec![0u8; block * ty.bytes()];
        let mut calls = 0;
        while !c.done() && calls < 1000 {
            c.process(&[&a, &b], &mut [&mut out[..]], block);
            calls += 1;
        }
        let _ = frames;
        c.take()
    }

    #[test]
    fn a_take_records_exactly_the_asked_number_of_samples_on_every_channel() {
        let mut c = Capture::new(vec![SampleType::Float32; 2], vec![SampleType::Float32]);
        c.start(1000, vec![0.5; 300]);
        let r = run(&mut c, 1000, 256);
        assert_eq!((r.len(), r[0].len(), r[1].len()), (2, 1000, 1000));
        assert!((r[0][10] - 0.25).abs() < 1e-6 && (r[1][10] + 0.5).abs() < 1e-6);
    }

    #[test]
    fn a_second_take_works_after_the_first_was_taken() {
        // The first version emptied the list of channels when the first take was collected, and the next block
        // indexed past it: in the driver's callback thread that aborts the whole program.
        let mut c = Capture::new(vec![SampleType::Float32; 2], vec![SampleType::Float32]);
        c.start(500, vec![0.5; 100]);
        let first = run(&mut c, 500, 128);
        assert_eq!(first[0].len(), 500);
        c.start(700, vec![0.5; 100]);
        let second = run(&mut c, 700, 128);
        assert_eq!((second.len(), second[0].len(), second[1].len()), (2, 700, 700));
    }

    #[test]
    fn the_played_signal_is_written_in_order_and_then_silence() {
        let mut c = Capture::new(vec![SampleType::Float32], vec![SampleType::Float32]);
        c.start(8, (1..=6).map(|v| v as f32 / 10.0).collect());
        let ty = SampleType::Float32;
        let a = f32_block(0.0, 4);
        let mut out = vec![0u8; 4 * ty.bytes()];
        c.process(&[&a], &mut [&mut out[..]], 4);
        let got: Vec<f32> = out.chunks(4).map(|b| ty.decode(b)).collect();
        assert_eq!(got, vec![0.1, 0.2, 0.3, 0.4]);
        c.process(&[&a], &mut [&mut out[..]], 4);
        let got: Vec<f32> = out.chunks(4).map(|b| ty.decode(b)).collect();
        assert_eq!(got, vec![0.5, 0.6, 0.0, 0.0]);
    }

    #[test]
    fn a_late_block_after_the_take_was_collected_is_harmless() {
        // The driver can still deliver a block just after it was told to stop; it must find a usable state.
        let mut c = Capture::new(vec![SampleType::Float32; 2], vec![SampleType::Float32]);
        let (a, mut out) = (f32_block(0.3, 64), vec![0u8; 64 * 4]);
        c.process(&[&a, &a], &mut [&mut out[..]], 64); // before any take was started
        c.start(100, vec![]);
        run(&mut c, 100, 64);
        c.process(&[&a, &a], &mut [&mut out[..]], 64); // after it was collected
        c.process(&[], &mut [], 64); // nothing handed in at all
        assert_eq!(c.take().iter().map(Vec::len).collect::<Vec<_>>(), vec![0, 0]);
    }

    #[test]
    fn a_short_or_missing_buffer_is_ignored_not_trusted() {
        let mut c = Capture::new(vec![SampleType::Float32; 2], vec![SampleType::Float32]);
        c.start(100, vec![]);
        let short = f32_block(0.1, 3);
        let mut tiny = [0u8; 4];
        c.process(&[&short], &mut [&mut tiny[..]], 64); // one input of two, blocks larger than the buffers
        assert_eq!(c.take().iter().map(Vec::len).collect::<Vec<_>>(), vec![3, 0]);
    }
}
