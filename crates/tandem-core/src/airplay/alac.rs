//! ALAC (Apple Lossless) decoder for the audio of an AirPlay 1 sender.
//!
//! AirPlay sends its sound as ALAC packets, so a receiver needs a decoder. This one is written from the
//! description of the format in Apple's open source ALAC (Apache 2.0), so the file contains no third party code.
//! It parses bytes from the network, so it never panics and never allocates more than one frame per channel.
//! Only 16 bit mono and stereo is supported, which is what AirPlay uses.

use std::fmt;

const QBSHIFT: u32 = 9;
const QB: u32 = 1 << QBSHIFT;
const MMULSHIFT: u32 = 2;
const MDENSHIFT: u32 = 6;
const MOFF: u32 = 16;
const BITOFF: i64 = 24;
const MAX_PREFIX: u32 = 9;
const N_MAX_MEAN_CLAMP: u32 = 0xffff;
const N_MEAN_CLAMP_VAL: u32 = 0xffff;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlacError {
    /// A valid stream that this decoder does not handle (other bit depths, 3 or more channels, ...).
    Unsupported,
    /// Bytes that cannot be an ALAC packet, or a number that does not fit.
    Malformed,
}

impl fmt::Display for AlacError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            AlacError::Unsupported => "unsupported ALAC stream",
            AlacError::Malformed => "malformed ALAC data",
        })
    }
}

impl std::error::Error for AlacError {}

/// The eleven numbers of the fmtp line of an AirPlay announcement, in order:
/// frame_length, compatible_version, bit_depth, pb, mb, kb, channels, max_run, max_frame_bytes, avg_bit_rate, sample_rate
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub frame_length: u32,
    pub bit_depth: u8,
    pub pb: u8,
    pub mb: u8,
    pub kb: u8,
    pub channels: u8,
    pub max_run: u16,
    pub sample_rate: u32,
}

impl Config {
    /// From the numbers of the fmtp line (without the leading payload type). Refuses what this decoder does not do.
    pub fn from_fmtp(numbers: &[u32]) -> Result<Config, AlacError> {
        let n: &[u32; 11] = numbers.try_into().map_err(|_| AlacError::Unsupported)?;
        let small = |v: u32| u8::try_from(v).map_err(|_| AlacError::Malformed);
        let config = Config {
            frame_length: n[0],
            bit_depth: small(n[2])?,
            pb: small(n[3])?,
            mb: small(n[4])?,
            kb: small(n[5])?,
            channels: small(n[6])?,
            max_run: u16::try_from(n[7]).map_err(|_| AlacError::Malformed)?,
            sample_rate: n[10],
        };
        let ok = config.bit_depth == 16
            && (1..=2).contains(&config.channels)
            && (1..=16384).contains(&config.frame_length)
            && (1..=16).contains(&config.kb);
        if ok { Ok(config) } else { Err(AlacError::Unsupported) }
    }
}

/// MSB first bit reader. The position never goes past the end; peeking past the end sees zeros.
struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Bits<'a> {
    fn new(data: &'a [u8]) -> Self {
        Bits { data, pos: 0 }
    }

    fn remaining(&self) -> usize {
        self.data.len().saturating_mul(8).saturating_sub(self.pos)
    }

    /// Next `n` bits (0 to 32) without consuming them.
    fn peek(&self, n: u32) -> u32 {
        let n = n.min(32);
        let first = self.pos / 8;
        let mut acc: u64 = 0;
        for i in 0..5 {
            acc = (acc << 8) | u64::from(self.data.get(first + i).copied().unwrap_or(0));
        }
        let shift = 40 - (self.pos % 8) as u32 - n;
        ((acc >> shift) & ((1u64 << n) - 1)) as u32
    }

    fn skip(&mut self, n: usize) -> Result<(), AlacError> {
        if n > self.remaining() {
            return Err(AlacError::Malformed);
        }
        self.pos += n;
        Ok(())
    }

    fn read(&mut self, n: u32) -> Result<u32, AlacError> {
        if n > 32 {
            return Err(AlacError::Malformed);
        }
        let v = self.peek(n);
        self.skip(n as usize)?;
        Ok(v)
    }

    fn read_signed(&mut self, n: u32) -> Result<i32, AlacError> {
        let v = self.read(n)? as i32;
        Ok(sign_extend(v, n))
    }

    fn align(&mut self) -> Result<(), AlacError> {
        self.skip(self.pos.wrapping_neg() % 8)
    }

    /// Number of 1 bits at the read position (at most 32).
    fn leading_ones(&self) -> u32 {
        (!self.peek(32)).leading_zeros()
    }
}

fn sign_extend(x: i32, bits: u32) -> i32 {
    let shift = 32u32.saturating_sub(bits);
    x.checked_shl(shift).map_or(0, |v| v >> shift)
}

fn lg3a(x: u32) -> u32 {
    31 - x.wrapping_add(3).leading_zeros()
}

/// One value of the adaptive Golomb code. The escape form (prefix of 9 ones) carries the raw value.
fn get_32(br: &mut Bits, m: u32, k: u32, max_bits: u32) -> Result<u32, AlacError> {
    let pre = br.leading_ones();
    if pre >= MAX_PREFIX {
        br.skip(MAX_PREFIX as usize)?;
        return br.read(max_bits);
    }
    br.skip(pre as usize + 1)?;
    if k == 0 {
        return Err(AlacError::Malformed);
    }
    if k == 1 {
        return Ok(pre);
    }
    let v = br.peek(k);
    let mut result = pre.wrapping_mul(m);
    if v >= 2 {
        result = result.wrapping_add(v - 1);
        br.skip(k as usize)?;
    } else {
        br.skip(k as usize - 1)?;
    }
    Ok(result)
}

/// Same code for the length of a run of zeros, with a 16 bit escape.
fn get_16(br: &mut Bits, m: u32, k: u32) -> Result<u32, AlacError> {
    let pre = br.leading_ones();
    if pre >= MAX_PREFIX {
        br.skip(MAX_PREFIX as usize)?;
        return br.read(16);
    }
    br.skip(pre as usize + 1)?;
    if k == 0 || k > 32 {
        return Err(AlacError::Malformed);
    }
    let v = br.peek(k);
    let mut result = pre.wrapping_mul(m);
    if v >= 2 {
        result = result.wrapping_add(v - 1);
        br.skip(k as usize)?;
    } else {
        br.skip(k as usize - 1)?;
    }
    Ok(result)
}

/// Entropy decode `out.len()` residuals of one channel.
fn read_residuals(br: &mut Bits, out: &mut [i32], start_mb: u32, pb: u32, kb: u32, chan_bits: u32) -> Result<(), AlacError> {
    let num = out.len();
    let wb: u32 = (1u32 << kb) - 1;
    let mut mb = start_mb;
    let mut zmode: u32 = 0;
    let mut c = 0usize;
    while c < num {
        let k = lg3a(mb >> QBSHIFT).min(kb);
        let m = (1u32 << k) - 1;
        let n = get_32(br, m, k, chan_bits)?;
        let ndecode = n.wrapping_add(zmode);
        let multiplier = (-((ndecode & 1) as i32)) | 1;
        let value = ((ndecode.wrapping_add(1)) >> 1) as i32;
        *out.get_mut(c).ok_or(AlacError::Malformed)? = value.wrapping_mul(multiplier);
        c += 1;
        mb = pb.wrapping_mul(ndecode).wrapping_add(mb).wrapping_sub(pb.wrapping_mul(mb) >> QBSHIFT);
        if n > N_MAX_MEAN_CLAMP {
            mb = N_MEAN_CLAMP_VAL;
        }
        zmode = 0;
        if (mb << MMULSHIFT) < QB && c < num {
            zmode = 1;
            let k = i64::from(mb.leading_zeros()) - BITOFF + i64::from(mb.wrapping_add(MOFF) >> MDENSHIFT);
            if !(1..=32).contains(&k) {
                return Err(AlacError::Malformed);
            }
            let mz = (((1u64 << k) - 1) as u32) & wb;
            let n = get_16(br, mz, k as u32)? as usize;
            let end = c.checked_add(n).filter(|&e| e <= num).ok_or(AlacError::Malformed)?;
            out.get_mut(c..end).ok_or(AlacError::Malformed)?.fill(0);
            c = end;
            if n >= 65535 {
                zmode = 0;
            }
            mb = 0;
        }
    }
    Ok(())
}

fn sign(x: i32) -> i32 {
    x.signum()
}

/// Plain running sum, the first stage when the channel header says mode != 0.
fn running_sum(pc: &[i32], out: &mut [i32], chan_bits: u32) {
    let mut prev = 0i32;
    for (j, (o, &p)) in out.iter_mut().zip(pc).enumerate() {
        prev = if j == 0 { p } else { sign_extend(p.wrapping_add(prev), chan_bits) };
        *o = prev;
    }
}

/// Adaptive LPC. `coefs` adapt while running, so the caller passes a fresh copy per packet.
fn predict(pc: &[i32], out: &mut [i32], coefs: &mut [i16], den_shift: u32, chan_bits: u32) {
    let num = pc.len().min(out.len());
    let num_active = coefs.len();
    if num == 0 {
        return;
    }
    out[0] = pc[0];
    if num_active == 0 {
        out[1..num].copy_from_slice(&pc[1..num]);
        return;
    }
    if num_active == 31 {
        running_sum(&pc[..num], &mut out[..num], chan_bits);
        return;
    }
    for j in 1..=num_active.min(num - 1) {
        out[j] = sign_extend(pc[j].wrapping_add(out[j - 1]), chan_bits);
    }
    let lim = num_active + 1;
    let den_half: i32 = if den_shift > 0 { 1 << (den_shift - 1) } else { 0 };
    for j in lim..num {
        let top = out[j - lim];
        let mut sum = 0i32;
        for (k, &coef) in coefs.iter().enumerate() {
            sum = sum.wrapping_add(i32::from(coef).wrapping_mul(out[j - 1 - k].wrapping_sub(top)));
        }
        let del = pc[j];
        let mut del0 = del;
        out[j] = sign_extend(del.wrapping_add(top).wrapping_add(sum.wrapping_add(den_half) >> den_shift), chan_bits);
        let sg = sign(del);
        if sg == 0 {
            continue;
        }
        for k in (0..num_active).rev() {
            let dd = top.wrapping_sub(out[j - 1 - k]);
            let sgn = sign(dd);
            let weight = (num_active - k) as i32;
            if sg > 0 {
                coefs[k] = coefs[k].wrapping_sub(sgn as i16);
                del0 = del0.wrapping_sub(weight.wrapping_mul(sgn.wrapping_mul(dd) >> den_shift));
                if del0 <= 0 {
                    break;
                }
            } else {
                coefs[k] = coefs[k].wrapping_add(sgn as i16);
                del0 = del0.wrapping_sub(weight.wrapping_mul(sgn.wrapping_neg().wrapping_mul(dd) >> den_shift));
                if del0 >= 0 {
                    break;
                }
            }
        }
    }
}

pub struct Decoder {
    config: Config,
    /// Residuals, first stage output and finished samples, reused between packets.
    res: Vec<i32>,
    tmp: Vec<i32>,
    chan: [Vec<i32>; 2],
}

struct Header {
    mode: u32,
    den_shift: u32,
    pb_factor: u32,
    coefs: Vec<i16>,
}

impl Decoder {
    pub fn new(config: Config) -> Decoder {
        Decoder { config, res: Vec::new(), tmp: Vec::new(), chan: [Vec::new(), Vec::new()] }
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    /// One packet in, its samples out: 16 bit, left and right in turn for stereo. Never panics, whatever the bytes are.
    pub fn decode(&mut self, packet: &[u8]) -> Result<Vec<i16>, AlacError> {
        let mut br = Bits::new(packet);
        loop {
            match br.read(3)? {
                tag @ (0 | 1 | 3) => {
                    let stereo = tag == 1;
                    if stereo != (self.config.channels == 2) {
                        return Err(AlacError::Unsupported);
                    }
                    return self.audio_element(&mut br, stereo);
                }
                4 => {
                    br.skip(4)?;
                    let align = br.read(1)? == 1;
                    let mut count = br.read(8)?;
                    if count == 255 {
                        count += br.read(8)?;
                    }
                    if align {
                        br.align()?;
                    }
                    br.skip(count as usize * 8)?;
                }
                6 => {
                    let mut count = br.read(4)?;
                    if count == 15 {
                        count = (count + br.read(8)?).saturating_sub(1);
                    }
                    br.skip(count as usize * 8)?;
                }
                7 => return Ok(Vec::new()),
                _ => return Err(AlacError::Unsupported),
            }
        }
    }

    fn audio_element(&mut self, br: &mut Bits, stereo: bool) -> Result<Vec<i16>, AlacError> {
        br.skip(4)?;
        if br.read(12)? != 0 {
            return Err(AlacError::Malformed);
        }
        let partial = br.read(1)? == 1;
        if br.read(2)? != 0 {
            return Err(AlacError::Unsupported);
        }
        let escape = br.read(1)? == 1;
        let num = if partial { br.read(32)? } else { self.config.frame_length };
        if num > self.config.frame_length {
            return Err(AlacError::Malformed);
        }
        let num = num as usize;
        let channels = if stereo { 2 } else { 1 };
        let bit_depth = u32::from(self.config.bit_depth);
        let chan_bits = bit_depth + u32::from(stereo);
        let (mut mix_bits, mut mix_res) = (0u32, 0i32);

        for ch in &mut self.chan {
            ch.clear();
            ch.resize(num, 0);
        }
        if escape {
            for i in 0..num {
                for ch in self.chan.iter_mut().take(channels) {
                    *ch.get_mut(i).ok_or(AlacError::Malformed)? = br.read_signed(bit_depth)?;
                }
            }
        } else {
            mix_bits = br.read(8)?;
            mix_res = i32::from(br.read(8)? as u8 as i8);
            let mut headers = Vec::with_capacity(channels);
            for _ in 0..channels {
                let mode = br.read(4)?;
                let den_shift = br.read(4)?;
                let pb_factor = br.read(3)?;
                let num_coefs = br.read(5)?;
                let mut coefs = Vec::with_capacity(num_coefs as usize);
                for _ in 0..num_coefs {
                    coefs.push(br.read(16)? as u16 as i16);
                }
                headers.push(Header { mode, den_shift, pb_factor, coefs });
            }
            self.res.clear();
            self.res.resize(num, 0);
            self.tmp.clear();
            self.tmp.resize(num, 0);
            for (header, out) in headers.iter_mut().zip(self.chan.iter_mut()) {
                let pb = u32::from(self.config.pb) * header.pb_factor / 4;
                read_residuals(br, &mut self.res, u32::from(self.config.mb), pb, u32::from(self.config.kb), chan_bits)?;
                if header.mode == 0 {
                    predict(&self.res, out, &mut header.coefs, header.den_shift, chan_bits);
                } else {
                    running_sum(&self.res, &mut self.tmp, chan_bits);
                    predict(&self.tmp, out, &mut header.coefs, header.den_shift, chan_bits);
                }
            }
        }

        let mut pcm = Vec::with_capacity(num * channels);
        let [u, v] = &self.chan;
        if stereo {
            if mix_res != 0 && mix_bits > 31 {
                return Err(AlacError::Malformed);
            }
            for (&u, &v) in u.iter().zip(v) {
                let (l, r) = if mix_res != 0 {
                    let l = u.wrapping_add(v).wrapping_sub(mix_res.wrapping_mul(v) >> mix_bits);
                    (l, l.wrapping_sub(v))
                } else {
                    (u, v)
                };
                pcm.push(l as i16);
                pcm.push(r as i16);
            }
        } else {
            pcm.extend(u.iter().map(|&s| s as i16));
        }
        Ok(pcm)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CFG_352: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/airplay/airplay-352.cfg"));
    const ALAC_352: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/airplay/airplay-352.alac"));
    const PCM_352: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/airplay/airplay-352.pcm"));
    const CFG_4096: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/airplay/default-4096.cfg"));
    const ALAC_4096: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/airplay/default-4096.alac"));
    const PCM_4096: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/airplay/default-4096.pcm"));

    fn config(cfg: &str) -> Config {
        let numbers: Vec<u32> = cfg.split_whitespace().map(|t| t.parse().unwrap()).collect();
        Config::from_fmtp(&numbers).unwrap()
    }

    fn packets(blob: &[u8]) -> Vec<&[u8]> {
        let mut list = Vec::new();
        let mut rest = blob;
        while rest.len() >= 2 {
            let len = u16::from_be_bytes([rest[0], rest[1]]) as usize;
            list.push(&rest[2..2 + len]);
            rest = &rest[2 + len..];
        }
        list
    }

    fn pcm(bytes: &[u8]) -> Vec<i16> {
        bytes.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect()
    }

    struct Writer {
        bytes: Vec<u8>,
        bits: usize,
    }

    impl Writer {
        fn new() -> Writer {
            Writer { bytes: Vec::new(), bits: 0 }
        }
        fn put(&mut self, value: u32, n: u32) {
            for i in (0..n).rev() {
                if self.bits % 8 == 0 {
                    self.bytes.push(0);
                }
                let bit = ((value >> i) & 1) as u8;
                *self.bytes.last_mut().unwrap() |= bit << (7 - self.bits % 8);
                self.bits += 1;
            }
        }
    }

    fn raw_packet(tag: u32, partial: Option<u32>, samples: &[i16]) -> Vec<u8> {
        let mut w = Writer::new();
        w.put(tag, 3);
        w.put(0, 4);
        w.put(0, 12);
        w.put(partial.is_some() as u32, 1);
        w.put(0, 2);
        w.put(1, 1);
        if let Some(n) = partial {
            w.put(n, 32);
        }
        for &s in samples {
            w.put(s as u16 as u32, 16);
        }
        w.put(7, 3);
        w.bytes
    }

    fn check_vector(cfg: &str, alac: &[u8], source: &[u8]) {
        let mut decoder = Decoder::new(config(cfg));
        let mut out = Vec::new();
        for p in packets(alac) {
            out.extend(decoder.decode(p).unwrap());
        }
        let source = pcm(source);
        assert!(out.len() >= source.len());
        if let Some(i) = (0..source.len()).find(|&i| out[i] != source[i]) {
            panic!("first difference at sample {i} (packet sample {}): {} vs {}", i, out[i], source[i]);
        }
    }

    #[test]
    fn vectors_decode_bit_exact() {
        check_vector(CFG_352, ALAC_352, PCM_352);
        check_vector(CFG_4096, ALAC_4096, PCM_4096);
    }

    #[test]
    fn airplay_packets_have_352_frames() {
        let mut decoder = Decoder::new(config(CFG_352));
        let list = packets(ALAC_352);
        for p in &list[..list.len() - 1] {
            assert_eq!(decoder.decode(p).unwrap().len(), 352 * 2);
        }
        // The encoder ends the stream with a short partial frame packet of 0 samples.
        assert_eq!(decoder.decode(list[list.len() - 1]).unwrap().len(), 0);
    }

    #[test]
    fn uncompressed_packets() {
        let mut decoder = Decoder::new(config(CFG_352));
        let samples: Vec<i16> = (0..352 * 2).map(|i| (i as i16).wrapping_mul(97).wrapping_sub(5000)).collect();
        assert_eq!(decoder.decode(&raw_packet(1, None, &samples)).unwrap(), samples);
        assert_eq!(decoder.decode(&raw_packet(1, Some(3), &[1, -2, 3, -4, 32767, -32768])).unwrap(), [1, -2, 3, -4, 32767, -32768]);

        let mono = Config::from_fmtp(&[352, 0, 16, 40, 10, 14, 1, 255, 1412, 564838, 44100]).unwrap();
        let mut decoder = Decoder::new(mono);
        assert_eq!(decoder.decode(&raw_packet(0, Some(4), &[9, -9, 300, -300])).unwrap(), [9, -9, 300, -300]);
        assert_eq!(decoder.decode(&raw_packet(1, Some(1), &[1, 2])), Err(AlacError::Unsupported));
    }

    #[test]
    fn fmtp_checks() {
        for cfg in [CFG_352, CFG_4096] {
            config(cfg);
        }
        let base = [352u32, 0, 16, 40, 10, 14, 2, 255, 1412, 564838, 44100];
        let with = |i: usize, v: u32| {
            let mut n = base;
            n[i] = v;
            Config::from_fmtp(&n)
        };
        assert_eq!(with(2, 24), Err(AlacError::Unsupported));
        assert_eq!(with(6, 3), Err(AlacError::Unsupported));
        assert_eq!(with(0, 0), Err(AlacError::Unsupported));
        assert_eq!(with(0, 100000), Err(AlacError::Unsupported));
        assert_eq!(with(5, 0), Err(AlacError::Unsupported));
        assert_eq!(with(3, 300), Err(AlacError::Malformed));
        assert!(Config::from_fmtp(&base[..10]).is_err());
        assert!(Config::from_fmtp(&[0; 12]).is_err());
    }

    #[test]
    fn truncations_do_not_panic() {
        for (cfg, alac) in [(CFG_352, ALAC_352), (CFG_4096, ALAC_4096)] {
            let mut decoder = Decoder::new(config(cfg));
            for p in packets(alac).into_iter().take(3) {
                // The big packets are cut at fewer places, to keep the test short.
                for len in (0..=p.len()).step_by(if p.len() > 2000 { 13 } else { 1 }) {
                    let _ = decoder.decode(&p[..len]);
                }
            }
        }
    }

    #[test]
    fn bit_flips_do_not_panic() {
        let mut decoder = Decoder::new(config(CFG_352));
        for p in packets(ALAC_352).into_iter().take(3) {
            for bit in 0..p.len() * 8 {
                let mut copy = p.to_vec();
                copy[bit / 8] ^= 0x80 >> (bit % 8);
                let _ = decoder.decode(&copy);
            }
        }
    }

    #[test]
    fn random_packets_do_not_panic() {
        let mut state: u64 = 0x2545_F491_4F6C_DD1D;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        let mut decoders = [Decoder::new(config(CFG_352)), Decoder::new(config(CFG_4096))];
        for i in 0..6000 {
            let len = (next() % 1501) as usize;
            let mut p: Vec<u8> = (0..len).map(|_| next() as u8).collect();
            // Make most packets start like an audio element so the decoding paths are reached.
            if i % 4 != 0 && len >= 4 {
                p[0] = 0x20 | (p[0] & 0x0f);
                p[1] &= 0xf0;
                p[2] = 0;
            }
            let _ = decoders[i % 2].decode(&p);
        }
    }

    #[test]
    fn extreme_packets_do_not_panic() {
        let mut decoder = Decoder::new(config(CFG_4096));
        let _ = decoder.decode(&[0xff; 1500]);
        let _ = decoder.decode(&[0x00; 1500]);
        let mut w = Writer::new();
        w.put(1, 3);
        w.put(0, 16);
        w.put(1, 1);
        w.put(0, 3);
        w.put(0xffff_ffff, 32);
        w.put(0, 32);
        w.put(0, 32);
        assert_eq!(decoder.decode(&w.bytes), Err(AlacError::Malformed));
    }

    #[test]
    fn usable_after_error() {
        let mut decoder = Decoder::new(config(CFG_352));
        let list = packets(ALAC_352);
        let want = pcm(PCM_352);
        let _ = decoder.decode(&[0xff; 700]);
        let _ = decoder.decode(&list[1][..list[1].len() / 2]);
        assert_eq!(decoder.decode(list[0]).unwrap(), want[..704]);
    }
}
