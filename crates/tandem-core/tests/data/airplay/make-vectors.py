#!/usr/bin/env python3
"""Makes the ALAC test vectors of the AirPlay receiver: sound with a known content, packed by afconvert of macOS.

ALAC is lossless, so what the decoder gives back must be the source, sample for sample. Run on a Mac:
    python3 make-vectors.py <folder to write into>
Each vector is three files: NAME.pcm (the source, 16 bit little endian, left and right in turn), NAME.alac (every packet as
a 16 bit big endian length followed by its bytes) and NAME.cfg (the eleven numbers of the fmtp line in an AirPlay announcement).
"""
import math, os, struct, subprocess, sys, tempfile, wave

RATE = 44100

def source(frames_wanted):
    """Stereo frames that walk through what a decoder has to cope with: tones, noise, silence, full scale, equal channels."""
    out = []
    seed = 0x1234ABCD
    def noise():
        nonlocal seed
        seed = (seed * 1103515245 + 12345) & 0x7FFFFFFF
        return (seed >> 15) - 32768
    n = frames_wanted // 6
    for i in range(n):  # two tones that slide, a different one on each side
        t = i / RATE
        out.append((int(12000 * math.sin(2 * math.pi * (220 + 900 * t) * t)), int(9000 * math.sin(2 * math.pi * (330 + 400 * t) * t))))
    for i in range(n):  # noise, which does not pack and comes out as a packet without compression
        out.append((noise(), noise()))
    for i in range(n):  # silence
        out.append((0, 0))
    for i in range(n):  # full scale, both ends of the range
        v = 32767 if (i // 37) % 2 == 0 else -32768
        out.append((v, -v - 1))
    for i in range(n):  # the same on both sides, with harmonics that fade
        t = i / RATE
        v = int(15000 * math.exp(-6 * t) * (math.sin(2 * math.pi * 440 * t) + 0.5 * math.sin(2 * math.pi * 880 * t) + 0.25 * math.sin(2 * math.pi * 1320 * t)))
        v = max(-32768, min(32767, v))
        out.append((v, v))
    while len(out) < frames_wanted:  # quiet noise on a tone: small numbers with a pattern under them
        i = len(out)
        t = i / RATE
        out.append((int(3000 * math.sin(2 * math.pi * 1000 * t)) + (noise() >> 9), int(2500 * math.sin(2 * math.pi * 1500 * t)) + (noise() >> 10)))
    return out[:frames_wanted]

def chunks(caf):
    assert caf[:4] == b"caff", "not a CAF file"
    at = 8
    found = {}
    while at + 12 <= len(caf):
        kind = caf[at:at + 4]
        size = struct.unpack(">q", caf[at + 4:at + 12])[0]
        body = caf[at + 12:] if size < 0 else caf[at + 12:at + 12 + size]
        found[kind] = body
        if size < 0:
            break
        at += 12 + size
    return found

def varint(data, at):
    value = 0
    while True:
        byte = data[at]
        at += 1
        value = (value << 7) | (byte & 0x7F)
        if not byte & 0x80:
            return value, at

def make(folder, name, frames, per_packet):
    pcm = source(frames)
    raw = b"".join(struct.pack("<hh", l, r) for l, r in pcm)
    with tempfile.TemporaryDirectory() as tmp:
        wav = os.path.join(tmp, "in.wav")
        caf = os.path.join(tmp, "out.caf")
        with wave.open(wav, "wb") as w:
            w.setnchannels(2); w.setsampwidth(2); w.setframerate(RATE); w.writeframes(raw)
        fmt = "alac" if per_packet is None else f"alac#{per_packet}"
        subprocess.run(["afconvert", "-f", "caff", "-d", fmt, wav, caf], check=True)
        found = chunks(open(caf, "rb").read())
    cookie = found[b"kuki"]
    if b"alac" in cookie:  # wrapped in the atoms of an MPEG-4 file: the configuration follows the atom's header
        at = cookie.index(b"alac") + 8
        cookie = cookie[at:at + 24]
    assert len(cookie) == 24, len(cookie)
    frame_length, version, depth, pb, mb, kb, channels, max_run, max_frame, bit_rate, rate = struct.unpack(">IBBBBBBHIII", cookie)
    pakt = found[b"pakt"]
    packets, valid_frames = struct.unpack(">qq", pakt[:16])
    at = 24
    sizes = []
    for _ in range(packets):
        size, at = varint(pakt, at)
        sizes.append(size)
    data = found[b"data"][4:]
    packed = b""
    offset = 0
    for size in sizes:
        packed += struct.pack(">H", size) + data[offset:offset + size]
        offset += size
    assert valid_frames == frames, (valid_frames, frames)
    open(os.path.join(folder, name + ".pcm"), "wb").write(raw)
    open(os.path.join(folder, name + ".alac"), "wb").write(packed)
    open(os.path.join(folder, name + ".cfg"), "w").write(f"{frame_length} {version} {depth} {pb} {mb} {kb} {channels} {max_run} {max_frame} {bit_rate} {rate}\n")
    print(name, "frames", frames, "packets", packets, "bytes", len(packed), "cfg", frame_length, version, depth, pb, mb, kb, channels, max_run, max_frame, bit_rate, rate)

if __name__ == "__main__":
    folder = sys.argv[1]
    os.makedirs(folder, exist_ok=True)
    make(folder, "airplay-352", 352 * 60, 352)   # the packet size AirPlay uses
    make(folder, "default-4096", 4096 * 4 + 1000, None)  # what afconvert picks, with a last packet that is not full
