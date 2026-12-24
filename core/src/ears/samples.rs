//! Sample formats of an ASIO driver's buffers (the numbers are the ASIO type codes), read and written as f32.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SampleType {
    Int16,
    Int24,
    /// 32-bit slot holding `bits` significant bits, right aligned (32 means the whole slot).
    Int32 {
        bits: u32,
    },
    Float32,
    Float64,
}

impl SampleType {
    /// From ASIO's little-endian type codes (the big-endian ones, from old PowerPC Macs, and DSD are refused).
    pub fn from_asio(code: i32) -> Option<SampleType> {
        Some(match code {
            16 => SampleType::Int16,
            17 => SampleType::Int24,
            18 => SampleType::Int32 { bits: 32 },
            19 => SampleType::Float32,
            20 => SampleType::Float64,
            24 => SampleType::Int32 { bits: 16 },
            25 => SampleType::Int32 { bits: 18 },
            26 => SampleType::Int32 { bits: 20 },
            27 => SampleType::Int32 { bits: 24 },
            _ => return None,
        })
    }

    pub fn bytes(self) -> usize {
        match self {
            SampleType::Int16 => 2,
            SampleType::Int24 => 3,
            SampleType::Int32 { .. } | SampleType::Float32 => 4,
            SampleType::Float64 => 8,
        }
    }

    /// One sample, as a number between -1 and 1. `b` must hold `bytes()` bytes.
    pub fn decode(self, b: &[u8]) -> f32 {
        match self {
            SampleType::Int16 => i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0,
            SampleType::Int24 => (i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8) as f32 / 8_388_608.0,
            SampleType::Int32 { bits } => {
                let v = i32::from_le_bytes([b[0], b[1], b[2], b[3]]);
                // Shift the significant bits to the top (this also drops anything above them), then scale.
                let top = if bits >= 32 { v } else { v << (32 - bits) };
                (top as f64 / 2_147_483_648.0) as f32
            }
            SampleType::Float32 => f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
            SampleType::Float64 => f64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]) as f32,
        }
    }

    /// Writes one sample (clamped to -1..1) into `out`, which must hold `bytes()` bytes.
    pub fn encode(self, x: f32, out: &mut [u8]) {
        let x = x.clamp(-1.0, 1.0);
        match self {
            SampleType::Int16 => out[..2].copy_from_slice(&((x * 32767.0).round() as i16).to_le_bytes()),
            SampleType::Int24 => out[..3].copy_from_slice(&((x * 8_388_607.0).round() as i32).to_le_bytes()[..3]),
            SampleType::Int32 { bits } => {
                let max = ((1i64 << (bits - 1)) - 1) as f64;
                let v = (x as f64 * max).round() as i32;
                out[..4].copy_from_slice(&v.to_le_bytes());
            }
            SampleType::Float32 => out[..4].copy_from_slice(&x.to_le_bytes()),
            SampleType::Float64 => out[..8].copy_from_slice(&(x as f64).to_le_bytes()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_supported_type_round_trips() {
        for code in [16, 17, 18, 19, 20, 24, 25, 26, 27] {
            let t = SampleType::from_asio(code).unwrap();
            for &x in &[0.0f32, 0.5, -0.5, 0.25, -0.999, 0.999] {
                let mut buf = [0u8; 8];
                t.encode(x, &mut buf);
                let y = t.decode(&buf[..t.bytes()]);
                let tol = match t {
                    SampleType::Int32 { bits: 16 } | SampleType::Int16 => 1e-4,
                    SampleType::Int32 { bits: 18 } => 1e-5,
                    SampleType::Int32 { bits: 20 } => 1e-5,
                    _ => 1e-6,
                };
                assert!((x - y).abs() < tol, "code {code}: {x} came back as {y}");
            }
        }
    }

    #[test]
    fn unknown_and_big_endian_codes_are_refused() {
        assert!(SampleType::from_asio(0).is_none() && SampleType::from_asio(2).is_none() && SampleType::from_asio(32).is_none());
    }

    #[test]
    fn a_24_bit_value_in_a_32_bit_slot_reads_right() {
        // 24 significant bits, right aligned: 0x400000 is half of full scale.
        let t = SampleType::from_asio(27).unwrap();
        assert!((t.decode(&0x0040_0000i32.to_le_bytes()) - 0.5).abs() < 1e-6);
        // Left aligned in the whole slot (type 18): 0x40000000 is half.
        let t = SampleType::from_asio(18).unwrap();
        assert!((t.decode(&0x4000_0000i32.to_le_bytes()) - 0.5).abs() < 1e-6);
    }
}
