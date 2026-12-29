//! A small FLAC writer for Sing's takes (the desktop keeps them as FLAC; a browser has no FLAC encoder
//! of its own): 16-bit stereo, fixed predictors and Rice coding, 4096 samples a frame.
//!
//! SPDX-License-Identifier: GPL-3.0-or-later

const BLOCK: usize = 4096;

struct Bits {
    out: Vec<u8>,
    acc: u64,
    held: u32,
}

impl Bits {
    /// The low `n` bits of `v` (n <= 32).
    fn put(&mut self, v: u64, n: u32) {
        if n == 0 {
            return;
        }
        self.acc = (self.acc << n) | (v & ((1u64 << n) - 1));
        self.held += n;
        while self.held >= 8 {
            self.held -= 8;
            self.out.push((self.acc >> self.held) as u8);
        }
    }
    fn align(&mut self) {
        if self.held > 0 {
            self.put(0, 8 - self.held);
        }
    }
    /// `q` zeros and a one.
    fn unary(&mut self, mut q: u32) {
        while q >= 32 {
            self.put(0, 32);
            q -= 32;
        }
        self.put(1, q + 1);
    }
}

fn crc(data: &[u8], poly: u16, width: u32) -> u16 {
    let top = 1u16 << (width - 1);
    let mut c = 0u16;
    for &b in data {
        c ^= (b as u16) << (width - 8);
        for _ in 0..8 {
            c = if c & top != 0 { (c << 1) ^ poly } else { c << 1 };
        }
    }
    if width == 8 { c & 0xFF } else { c }
}

/// The frame number, coded as UTF-8 codes a character (up to 36 bits).
fn number(b: &mut Bits, v: u64) {
    if v < 0x80 {
        return b.put(v, 8);
    }
    let mut extra = 1;
    while extra < 6 && v >> (6 * extra + 6 - extra) != 0 {
        extra += 1;
    }
    b.put((0xFF << (7 - extra)) & 0xFF | (v >> (6 * extra)), 8);
    for i in (0..extra).rev() {
        b.put(0x80 | ((v >> (6 * i)) & 0x3F), 8);
    }
}

/// The differences of `x` taken `order` times (the fixed predictors' residual).
fn residual(x: &[i32], order: usize) -> Vec<i32> {
    let mut r = x.to_vec();
    for _ in 0..order {
        for i in (1..r.len()).rev() {
            r[i] -= r[i - 1];
        }
    }
    r.split_off(order)
}

fn subframe(b: &mut Bits, x: &[i32]) {
    if x.iter().all(|&v| v == x[0]) {
        b.put(0, 8); // constant
        return b.put(x[0] as u64, 16);
    }
    let order = (0..=4.min(x.len() - 1)).min_by_key(|&o| residual(x, o).iter().map(|v| v.unsigned_abs() as u64).sum::<u64>()).unwrap_or(0);
    b.put(((8 + order) << 1) as u64, 8);
    for &v in &x[..order] {
        b.put(v as u64, 16);
    }
    let folded: Vec<u32> = residual(x, order).iter().map(|&v| ((v << 1) ^ (v >> 31)) as u32).collect();
    // up to 16 partitions, each with its own Rice parameter
    let parts_order = if x.len() % 16 == 0 && x.len() / 16 > 4 { 4 } else { 0 };
    b.put(0, 2); // Rice, 4-bit parameters
    b.put(parts_order, 4);
    let size = x.len() >> parts_order;
    let mut at = 0;
    for p in 0..1usize << parts_order {
        let n = if p == 0 { size - order } else { size };
        let part = &folded[at..at + n];
        at += n;
        let mean = part.iter().map(|&v| v as u64).sum::<u64>() / n.max(1) as u64;
        let k = (63 - (mean + 1).leading_zeros()).min(14);
        b.put(k as u64, 4);
        for &v in part {
            b.unary(v >> k);
            b.put(v as u64, k);
        }
    }
}

/// `pcm`: interleaved stereo.
pub fn encode(pcm: &[i16], rate: u32) -> Vec<u8> {
    let frames = pcm.len() / 2;
    let mut b = Bits { out: Vec::with_capacity(pcm.len()), acc: 0, held: 0 };
    b.out.extend_from_slice(b"fLaC");
    b.put(0x80, 8); // STREAMINFO, the only block
    b.put(34, 24);
    b.put(BLOCK as u64, 16);
    b.put(BLOCK as u64, 16);
    b.put(0, 24); // frame sizes: not said
    b.put(0, 24);
    b.put(rate as u64, 20);
    b.put(1, 3); // two channels
    b.put(15, 5); // 16 bits
    b.put((frames as u64) >> 32, 4);
    b.put(frames as u64, 32);
    for _ in 0..4 {
        b.put(0, 32); // no MD5
    }
    for (i, block) in pcm[..frames * 2].chunks(BLOCK * 2).enumerate() {
        let n = block.len() / 2;
        let start = b.out.len();
        b.put(0xFFF8, 16);
        b.put(if n == BLOCK { 12 } else { 7 }, 4);
        b.put(0, 4); // the rate as STREAMINFO says
        b.put(1, 4); // left, right
        b.put(4, 3); // 16 bits
        b.put(0, 1);
        number(&mut b, i as u64);
        if n != BLOCK {
            b.put(n as u64 - 1, 16);
        }
        let c = crc(&b.out[start..], 0x07, 8);
        b.put(c as u64, 8);
        for ch in 0..2 {
            let x: Vec<i32> = block.chunks_exact(2).map(|f| f[ch] as i32).collect();
            subframe(&mut b, &x);
        }
        b.align();
        let c = crc(&b.out[start..], 0x8005, 16);
        b.put(c as u64, 16);
    }
    b.out
}

#[cfg(test)]
mod tests {
    use super::*;
    use symphonia::core::audio::SampleBuffer;
    use symphonia::core::io::MediaSourceStream;

    /// Read back by the player's own decoder.
    fn decode(bytes: Vec<u8>) -> Vec<i16> {
        let source = MediaSourceStream::new(Box::new(std::io::Cursor::new(bytes)), Default::default());
        let mut format = symphonia::default::get_probe().format(&Default::default(), source, &Default::default(), &Default::default()).unwrap().format;
        let track = format.default_track().unwrap().clone();
        let mut decoder = symphonia::default::get_codecs().make(&track.codec_params, &Default::default()).unwrap();
        let mut out = Vec::new();
        while let Ok(packet) = format.next_packet() {
            let audio = decoder.decode(&packet).unwrap();
            let mut buf = SampleBuffer::<i16>::new(audio.capacity() as u64, *audio.spec());
            buf.copy_interleaved_ref(audio);
            out.extend_from_slice(buf.samples());
        }
        out
    }

    #[test]
    fn what_is_written_reads_back_bit_for_bit() {
        let mut seed = 1u32;
        let mut noise = || {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (seed >> 16) as i16
        };
        // a tone, silence, full-scale noise, a short last block; past 128 frames (a two-byte frame number)
        let mut pcm: Vec<i16> = (0..BLOCK * 130).flat_map(|i| {
            let t = ((i as f32 * 0.03).sin() * 20_000.0) as i16;
            [t, t / 2]
        }).collect();
        pcm.extend(std::iter::repeat_n(0, BLOCK * 2));
        pcm.extend((0..BLOCK * 2).map(|_| noise()));
        pcm.extend([i16::MAX, i16::MIN, 5, -5, 9, 9]);
        let flac = encode(&pcm, 44_100);
        assert!(flac.len() < pcm.len() * 2, "smaller than the samples");
        assert_eq!(decode(flac), pcm);
    }
}
