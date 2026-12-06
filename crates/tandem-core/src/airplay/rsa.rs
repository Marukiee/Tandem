//! The little RSA an AirPlay speaker of the first kind needs: answering the challenge a sender puts in OPTIONS, and unpacking the key
//! of the sound that comes in the ANNOUNCE.
//!
//! The one key this is meant for (the one of the old base station) has been public knowledge since 2011, so there is no secret to
//! protect and this code may be simple: no constant time arithmetic, no blinding. It is not a general purpose RSA and must not be used
//! with a key that is secret.

use std::net::IpAddr;

use aes::Aes128;
use cbc::cipher::{BlockModeDecrypt, KeyIvInit, block_padding::NoPadding};
use ring::digest::{SHA1_FOR_LEGACY_USE_ONLY, digest};

const LIMBS: usize = 32;
const BYTES: usize = 256;
const SHA1_LEN: usize = 20;

type Num = [u64; LIMBS];

/// An RSA private key: the modulus and the private exponent.
pub struct Key {
    n: Num,
    d: Num,
    /// minus the inverse of the lowest limb of n modulo 2^64, what Montgomery multiplication needs.
    n0inv: u64,
    /// 2^4096 mod n, to bring a number into Montgomery form.
    r2: Num,
}

fn num_from_hex(hex: &str) -> Option<Num> {
    if hex.len() != BYTES * 2 || !hex.is_ascii() {
        return None;
    }
    let mut bytes = [0u8; BYTES];
    for (i, pair) in hex.as_bytes().chunks_exact(2).enumerate() {
        let hi = (pair[0] as char).to_digit(16)?;
        let lo = (pair[1] as char).to_digit(16)?;
        bytes[i] = (hi * 16 + lo) as u8;
    }
    Some(num_from_bytes(&bytes))
}

fn num_from_bytes(bytes: &[u8; BYTES]) -> Num {
    let mut out = [0u64; LIMBS];
    for (i, chunk) in bytes.chunks_exact(8).enumerate() {
        let mut limb = [0u8; 8];
        limb.copy_from_slice(chunk);
        out[LIMBS - 1 - i] = u64::from_be_bytes(limb);
    }
    out
}

fn num_to_bytes(num: &Num) -> [u8; BYTES] {
    let mut out = [0u8; BYTES];
    for (i, chunk) in out.chunks_exact_mut(8).enumerate() {
        chunk.copy_from_slice(&num[LIMBS - 1 - i].to_be_bytes());
    }
    out
}

/// a >= b
fn at_least(a: &Num, b: &Num) -> bool {
    for i in (0..LIMBS).rev() {
        if a[i] != b[i] {
            return a[i] > b[i];
        }
    }
    true
}

/// a - b, the borrow thrown away: the caller knows it is not needed or is cancelled by a carry.
fn sub_in_place(a: &mut Num, b: &Num) {
    let mut borrow = 0u64;
    for i in 0..LIMBS {
        let (x, b1) = a[i].overflowing_sub(b[i]);
        let (y, b2) = x.overflowing_sub(borrow);
        a[i] = y;
        borrow = u64::from(b1 | b2);
    }
}

impl Key {
    /// From the two numbers in hex (big endian, 512 hex digits each, leading zeros allowed). None when they are not that.
    pub fn from_hex(n: &str, d: &str) -> Option<Key> {
        let n = num_from_hex(n)?;
        let d = num_from_hex(d)?;
        // An even modulus has no Montgomery form, and 0 or 1 is no modulus.
        if n[0] & 1 == 0 || n[1..].iter().all(|l| *l == 0) && n[0] == 1 {
            return None;
        }
        // Newton's iteration for the inverse of an odd number modulo 2^64: each step doubles the right bits (3 are right from the start).
        let mut inv = n[0];
        for _ in 0..5 {
            inv = inv.wrapping_mul(2u64.wrapping_sub(n[0].wrapping_mul(inv)));
        }
        let n0inv = inv.wrapping_neg();
        // 2^4096 mod n by doubling 1 that many times: slow looking, but 4096 passes over 32 limbs is nothing.
        let mut r2 = [0u64; LIMBS];
        r2[0] = 1;
        for _ in 0..(2 * LIMBS * 64) {
            let mut carry = 0u64;
            for limb in r2.iter_mut() {
                let next = *limb >> 63;
                *limb = (*limb << 1) | carry;
                carry = next;
            }
            if carry == 1 || at_least(&r2, &n) {
                sub_in_place(&mut r2, &n);
            }
        }
        Some(Key { n, d, n0inv, r2 })
    }

    /// a * b / 2^2048 mod n, for a and b below n.
    fn mont_mul(&self, a: &Num, b: &Num) -> Num {
        // Every sum below is at most 2^128 - 1 (a limb, a product of two limbs and a carry), so nothing wraps; the wrapping calls only
        // make sure a debug build can never panic on it. Plain casts keep a debug build fast enough.
        let mut t = [0u64; LIMBS + 2];
        for &bi in b.iter() {
            let bi = bi as u128;
            let mut carry = 0u128;
            for (tj, aj) in t.iter_mut().zip(a.iter()) {
                let s = (*tj as u128).wrapping_add((*aj as u128).wrapping_mul(bi)).wrapping_add(carry);
                *tj = s as u64;
                carry = s >> 64;
            }
            let s = (t[LIMBS] as u128).wrapping_add(carry);
            t[LIMBS] = s as u64;
            t[LIMBS + 1] = (s >> 64) as u64;

            let m = t[0].wrapping_mul(self.n0inv) as u128;
            let s = (t[0] as u128).wrapping_add(m.wrapping_mul(self.n[0] as u128));
            let mut carry = s >> 64;
            for j in 1..LIMBS {
                let s = (t[j] as u128).wrapping_add(m.wrapping_mul(self.n[j] as u128)).wrapping_add(carry);
                t[j - 1] = s as u64;
                carry = s >> 64;
            }
            let s = (t[LIMBS] as u128).wrapping_add(carry);
            t[LIMBS - 1] = s as u64;
            t[LIMBS] = t[LIMBS + 1].wrapping_add((s >> 64) as u64);
        }
        let mut out = [0u64; LIMBS];
        out.copy_from_slice(&t[..LIMBS]);
        if t[LIMBS] != 0 || at_least(&out, &self.n) {
            sub_in_place(&mut out, &self.n);
        }
        out
    }

    /// The bare operation, input^d mod n, on 256 bytes big endian. None when the input is not below n.
    pub fn private(&self, input: &[u8; 256]) -> Option<[u8; 256]> {
        let x = num_from_bytes(input);
        if at_least(&x, &self.n) {
            return None;
        }
        let mut one = [0u64; LIMBS];
        one[0] = 1;
        let one_m = self.mont_mul(&one, &self.r2);
        // Four bits of d at a time, from the top: 16 powers of the input first, then 4 squarings and one multiplication per nibble.
        // Not constant time, see the top of this file.
        let mut powers = [one_m; 16];
        powers[1] = self.mont_mul(&x, &self.r2);
        for i in 2..16 {
            powers[i] = self.mont_mul(&powers[i - 1], &powers[1]);
        }
        let mut acc = one_m;
        let mut started = false;
        for limb in self.d.iter().rev() {
            for shift in (0..16).rev() {
                let nibble = ((limb >> (shift * 4)) & 15) as usize;
                if started {
                    for _ in 0..4 {
                        acc = self.mont_mul(&acc, &acc);
                    }
                }
                if nibble != 0 {
                    acc = if started { self.mont_mul(&acc, &powers[nibble]) } else { powers[nibble] };
                    started = true;
                }
            }
        }
        Some(num_to_bytes(&self.mont_mul(&acc, &one)))
    }

    /// The key of the sound as a sender packs it: RSA-OAEP with SHA-1 (MGF1 with SHA-1, empty label). None when `packed` is not
    /// 256 bytes, does not unpack, or does not hold exactly 16 bytes.
    pub fn unwrap_key(&self, packed: &[u8]) -> Option<[u8; 16]> {
        let input: &[u8; BYTES] = packed.try_into().ok()?;
        let em = self.private(input)?;
        if em[0] != 0 {
            return None;
        }
        let mut seed: [u8; SHA1_LEN] = em[1..1 + SHA1_LEN].try_into().ok()?;
        let mut db: Vec<u8> = em[1 + SHA1_LEN..].to_vec();
        let mask = mgf1(&db, SHA1_LEN);
        seed.iter_mut().zip(mask).for_each(|(s, m)| *s ^= m);
        let mask = mgf1(&seed, db.len());
        db.iter_mut().zip(mask).for_each(|(b, m)| *b ^= m);

        let (label, rest) = db.split_at(SHA1_LEN);
        if label != digest(&SHA1_FOR_LEGACY_USE_ONLY, b"").as_ref() {
            return None;
        }
        let one = rest.iter().position(|b| *b != 0)?;
        if rest[one] != 1 {
            return None;
        }
        rest[one + 1..].try_into().ok()
    }

    /// The answer to an Apple-Challenge: the challenge, then the address the sender connected to (4 bytes for IPv4, 16 for IPv6),
    /// then the six bytes of the hardware id, filled with zeros up to 32 bytes when shorter; that message gets PKCS#1 v1.5
    /// signature padding (00 01 FF..FF 00 message, 256 bytes in all, no hash and no DigestInfo) and the private operation.
    /// None when the challenge is empty or longer than 32 bytes.
    pub fn sign_challenge(&self, challenge: &[u8], address: IpAddr, hardware: [u8; 6]) -> Option<[u8; 256]> {
        if challenge.is_empty() || challenge.len() > 32 {
            return None;
        }
        let mut message = challenge.to_vec();
        match address {
            IpAddr::V4(a) => message.extend_from_slice(&a.octets()),
            IpAddr::V6(a) => message.extend_from_slice(&a.octets()),
        }
        message.extend_from_slice(&hardware);
        if message.len() < 32 {
            message.resize(32, 0);
        }
        let mut block = [0xFFu8; BYTES];
        block[0] = 0;
        block[1] = 1;
        let start = BYTES.checked_sub(message.len())?;
        block[start - 1] = 0;
        block[start..].copy_from_slice(&message);
        self.private(&block)
    }
}

/// MGF1 with SHA-1: the hash of the seed and a counter, for counter 0, 1, ..., joined and cut to `len`.
fn mgf1(seed: &[u8], len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(len + SHA1_LEN);
    let mut counter = 0u32;
    while out.len() < len {
        let mut input = seed.to_vec();
        input.extend_from_slice(&counter.to_be_bytes());
        out.extend_from_slice(digest(&SHA1_FOR_LEGACY_USE_ONLY, &input).as_ref());
        counter = counter.wrapping_add(1);
    }
    out.truncate(len);
    out
}

/// The private key of the first AirPort Express, as the modulus and the private exponent. It was taken out of the firmware of that
/// base station in 2011 and has been public ever since: every open AirPlay speaker of the first kind carries it. A sender from Apple
/// refuses a speaker that offers no way to prove itself ("No supported authentication types" on a Mac), and this is the one way that
/// needs no licensed chip. It keeps nothing secret, for the reason above: the sound it protects can be read by anyone who has it.
const AIRPORT_N: &str = concat!(
    "e7d744f2a2e2788b6c1f55a08eb70544a8fa7945aa8be6c62ce5f51cbdd4dc6842fe3d1083dd2edec1bfd4252dc02e6f398bdf0e6148ea84855e2e442da6d626",
    "64f674a1f304929ade4f6893ef2df6e711a8c77a0d91c9d980822e50d12922afea40ea9f0e14c0f76938c5f3882fc0323dd9fe55155f51bb5921c201629fd733",
    "52d5e2efaabf9ba048d7b813a2b6767f6c3ccf1eb4ce673d037b0d2ea30c5fffeb06f8d08adde409571a9c689fef10728855dd8cfb9a8bef5c8943ef3b5faa15",
    "dde698beddf3599603eb3e6f61372bb628f6559f599a78bf500687aa7f4976c0562d412956f8989e18a6355bd81597825e0fc875343ec782117625cdbf98447b",
);
const AIRPORT_D: &str = concat!(
    "e5f00c72f577d604b9a4ce4122aa84b01743ec995acfcc7f4ab27c0b187f90665be359df1259818deeed79d3b1ef845e4ddddac9a155373b5e270d8e1315001a",
    "2e527d54cdf9000a5768bc98d4446b37bbbd00b29dd8b53062133b2a6e77f4ee32505622904da720fb1c12c03996da713a0506098edbedecf936d0fa9cbd5929",
    "abb0eda35799502f9894dcb8fc569a892d17780324a2b6c3166e346709134b854041b867706b58fef2a0db922b77628b68e69693c7af43bf2a73d0b732377a0b",
    "a17b44f051e9bf79849dcb3332571fd8a70933c2d60bdec479934a3daca40bb6f2f37c0a9d07106eadc8b369a03f2f41c880098e8add46240dac68cc5354f361",
);

/// The key of the old base station, which senders expect an AirPlay speaker of the first kind to have.
pub fn airport() -> Option<&'static Key> {
    static KEY: std::sync::OnceLock<Option<Key>> = std::sync::OnceLock::new();
    KEY.get_or_init(|| Key::from_hex(AIRPORT_N, AIRPORT_D)).as_ref()
}

/// One packet of sound: the whole blocks of 16 bytes are AES-128-CBC, with the same iv for every packet; what is left over at the end
/// is not encrypted.
pub fn decrypt_sound(key: &[u8; 16], iv: &[u8; 16], payload: &[u8]) -> Vec<u8> {
    let whole = payload.len() & !15;
    let mut out = payload.to_vec();
    let plain = cbc::Decryptor::<Aes128>::new(key.into(), iv.into()).decrypt_padded_vec::<NoPadding>(&payload[..whole]);
    // Whole blocks cannot fail to decrypt; if it ever does, the packet is handed on as it is and will not decode.
    if let Ok(plain) = plain {
        out[..whole].copy_from_slice(&plain);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const VECTORS: &str = include_str!("../../tests/data/airplay/rsa-test-vectors.txt");

    fn vector(name: &str) -> Vec<u8> {
        let line = VECTORS.lines().find(|l| l.split(' ').next() == Some(name)).unwrap_or_else(|| panic!("no vector {name}"));
        let hex = line.split_once(' ').unwrap().1.trim();
        data_encoding::HEXLOWER.decode(hex.as_bytes()).unwrap()
    }

    fn vector_text(name: &str) -> String {
        let line = VECTORS.lines().find(|l| l.split(' ').next() == Some(name)).unwrap();
        line.split_once(' ').unwrap().1.trim().to_string()
    }

    fn key() -> Key {
        Key::from_hex(&vector_text("n"), &vector_text("d")).expect("the vector key loads")
    }

    fn array<const N: usize>(v: &[u8]) -> [u8; N] {
        v.try_into().unwrap()
    }

    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self) -> u8 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (self.0 >> 33) as u8
        }
    }

    #[test]
    fn the_bare_operation_matches_openssl() {
        let out = key().private(&array(&vector("raw_in"))).unwrap();
        assert_eq!(out.to_vec(), vector("raw_out"));
    }

    #[test]
    fn from_hex_refuses_what_is_not_a_key() {
        let (n, d) = (vector_text("n"), vector_text("d"));
        assert!(Key::from_hex(&n, &d).is_some());
        assert!(Key::from_hex(&n[1..], &d).is_none());
        assert!(Key::from_hex(&n, &d[1..]).is_none());
        assert!(Key::from_hex(&format!("{n}0"), &d).is_none());
        assert!(Key::from_hex(&n, &format!("{d}0")).is_none());
        assert!(Key::from_hex("", "").is_none());
        let mut bad = n.clone();
        bad.replace_range(10..11, "g");
        assert!(Key::from_hex(&bad, &d).is_none());
        let mut bad = d.clone();
        bad.replace_range(10..11, " ");
        assert!(Key::from_hex(&n, &bad).is_none());
        // leading zeros are fine, and an even or zero modulus is no modulus
        assert!(Key::from_hex(&"0".repeat(512), &d).is_none());
        let even = format!("{}0", &n[..511]);
        assert!(Key::from_hex(&even, &d).is_none());
    }

    #[test]
    fn private_refuses_an_input_that_is_not_below_n() {
        let k = key();
        let n: [u8; 256] = array(&data_encoding::HEXLOWER.decode(vector_text("n").as_bytes()).unwrap());
        assert!(k.private(&n).is_none());
        assert!(k.private(&[0xFF; 256]).is_none());
        let mut below = n;
        below[255] ^= 0x02;
        assert!(k.private(&below).is_some());
        assert!(k.private(&[0; 256]).is_some());
    }

    #[test]
    fn the_key_of_the_sound_is_unpacked() {
        assert_eq!(key().unwrap_key(&vector("oaep_packed")), Some(array(&vector("oaep_key"))));
    }

    #[test]
    fn unwrap_key_gives_none_for_everything_else() {
        let k = key();
        let mut rng = Lcg(42);
        for _ in 0..60 {
            let mut input = [0u8; 256];
            input.iter_mut().for_each(|b| *b = rng.next());
            assert_eq!(k.unwrap_key(&input), None);
        }
        let packed = vector("oaep_packed");
        for len in [0, 1, 16, 255, 257, 512] {
            assert_eq!(k.unwrap_key(&vec![7u8; len]), None, "length {len}");
        }
        assert_eq!(k.unwrap_key(&packed[..255]), None);
        let mut longer = packed.clone();
        longer.push(0);
        assert_eq!(k.unwrap_key(&longer), None);
        for i in 0..40 {
            let at = (i * 7) % 256;
            let mut changed = packed.clone();
            changed[at] ^= 1 << (i % 8);
            assert_eq!(k.unwrap_key(&changed), None, "byte {at}");
        }
    }

    #[test]
    fn the_challenge_is_answered_like_openssl_does() {
        let ip = vector("challenge_ip");
        let address = IpAddr::from(<[u8; 4]>::try_from(ip.as_slice()).unwrap());
        let out = key().sign_challenge(&vector("challenge"), address, array(&vector("challenge_hw"))).unwrap();
        assert_eq!(out.to_vec(), vector("response"));
    }

    #[test]
    fn the_challenge_of_the_wrong_size_is_refused() {
        let k = key();
        let ip: IpAddr = "10.0.0.1".parse().unwrap();
        assert!(k.sign_challenge(&[], ip, [1; 6]).is_none());
        assert!(k.sign_challenge(&[1; 33], ip, [1; 6]).is_none());
        assert!(k.sign_challenge(&[1; 1], ip, [1; 6]).is_some());
        assert!(k.sign_challenge(&[1; 32], ip, [1; 6]).is_some());
    }

    #[test]
    fn an_ipv6_address_puts_its_16_bytes_in_the_message() {
        let k = key();
        let challenge = vector("challenge");
        let hardware: [u8; 6] = array(&vector("challenge_hw"));
        let address: IpAddr = "2001:db8::1234:5678".parse().unwrap();
        let IpAddr::V6(v6) = address else { unreachable!() };
        let mut message = challenge.clone();
        message.extend_from_slice(&v6.octets());
        message.extend_from_slice(&hardware);
        assert_eq!(message.len(), 38);
        let mut block = vec![0u8, 1];
        block.extend(std::iter::repeat_n(0xFFu8, 256 - 3 - message.len()));
        block.push(0);
        block.extend_from_slice(&message);
        let expected = k.private(&array(&block)).unwrap();
        assert_eq!(k.sign_challenge(&challenge, address, hardware).unwrap(), expected);
    }

    #[test]
    fn a_packet_of_sound_is_decrypted() {
        let out = decrypt_sound(&array(&vector("oaep_key")), &array(&vector("aes_iv")), &vector("aes_packet"));
        assert_eq!(out, vector("aes_plain"));
    }

    #[test]
    fn decrypt_sound_keeps_the_length_and_the_tail() {
        let (key, iv) = ([9u8; 16], [3u8; 16]);
        for len in [0usize, 1, 15, 16, 17, 31, 32, 100] {
            let payload: Vec<u8> = (0..len).map(|i| i as u8 ^ 0x5A).collect();
            let out = decrypt_sound(&key, &iv, &payload);
            assert_eq!(out.len(), len);
            let whole = len & !15;
            assert_eq!(out[whole..], payload[whole..], "tail of {len}");
            if whole > 0 {
                assert_ne!(out[..whole], payload[..whole]);
            }
        }
    }

    #[test]
    fn the_built_in_key_is_whole() {
        // What the same numbers give outside this code (python's pow), so a digit lost in the source is noticed.
        let key = airport().expect("the key parses");
        let mut input = [0u8; 256];
        for (i, b) in input.iter_mut().enumerate() {
            *b = ((i * 29 + 5) & 255) as u8;
        }
        let out = key.private(&input).expect("below n");
        let hex: String = out.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(&hex[..64], "cd3d3f266d9ac099a1cfadcad043c1b6e986b96e1a8d4e5ed6ea0370c9fe8372");
        assert_eq!(&hex[448..], "375f4d82200c8c5201f89fb4dabbf0d723695e1e42bf4c69be70dd2e4e70bf11");
    }
}
