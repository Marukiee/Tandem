#!/usr/bin/env python3
"""Makes the test vectors for the encrypted kind of AirPlay sound: a throwaway RSA key (made here, used nowhere else) and what
openssl gives for the three things the receiver does with a key. Run: python3 make-rsa-vectors.py <folder>. Needs openssl."""
import os, re, subprocess, sys

def run(*args, data=None):
    return subprocess.run(args, input=data, capture_output=True, check=True).stdout

def numbers(pem_path):
    text = run("openssl", "rsa", "-in", pem_path, "-noout", "-text").decode()
    def block(name, stop):
        part = text.split(name + ":")[1].split(stop + ":")[0]
        return re.sub(r"[^0-9a-f]", "", part.lower()).lstrip("0")
    n = block("modulus", "publicExponent")
    d = block("privateExponent", "prime1")
    return n.rjust(512, "0"), d.rjust(512, "0")

folder = sys.argv[1]
os.makedirs(folder, exist_ok=True)
key = os.path.join(folder, "key.pem")
pub = os.path.join(folder, "pub.pem")
run("openssl", "genrsa", "-out", key, "2048")
run("openssl", "rsa", "-in", key, "-pubout", "-out", pub)
n, d = numbers(key)
N, D = int(n, 16), int(d, 16)

lines = ["# A throwaway RSA key of 2048 bits made for these tests only, and what openssl gives for it. See make-rsa-vectors.py.",
         "n " + n, "d " + d]

# 1. the bare operation: c^d mod n
c = int.from_bytes(bytes((i * 37 + 11) % 256 for i in range(256)), "big") % N
lines += ["raw_in " + format(c, "0512x"), "raw_out " + format(pow(c, D, N), "0512x")]

# 2. the key of the sound, packed the way a sender does it (OAEP with SHA-1)
aes_key = bytes(range(0x10, 0x20))
packed = run("openssl", "pkeyutl", "-encrypt", "-pubin", "-inkey", pub, "-pkeyopt", "rsa_padding_mode:oaep", data=aes_key)
assert len(packed) == 256
lines += ["oaep_packed " + packed.hex(), "oaep_key " + aes_key.hex()]

# 3. the answer to a challenge: the challenge, the address and the hardware id, filled up to 32 bytes, signed without a hash
challenge = bytes(range(0xA0, 0xB0))
ip = bytes([192, 168, 1, 20])
hw = bytes([0x26, 0x77, 0x63, 0x96, 0x56, 0x4A])
message = (challenge + ip + hw).ljust(32, b"\0")
signed = run("openssl", "pkeyutl", "-sign", "-inkey", key, "-pkeyopt", "rsa_padding_mode:pkcs1", data=message)
padded = b"\x00\x01" + b"\xff" * (256 - 3 - len(message)) + b"\x00" + message
assert signed == pow(int.from_bytes(padded, "big"), D, N).to_bytes(256, "big")
lines += ["challenge " + challenge.hex(), "challenge_ip " + ip.hex(), "challenge_hw " + hw.hex(), "response " + signed.hex()]

# 4. a packet of sound: whole blocks of 16 bytes are AES-128-CBC with the same iv for every packet, the rest is left as it is
iv = bytes(range(0x30, 0x40))
plain = bytes((i * 7 + 3) % 256 for i in range(100))
whole = len(plain) & ~15
cipher = run("openssl", "enc", "-aes-128-cbc", "-nopad", "-K", aes_key.hex(), "-iv", iv.hex(), data=plain[:whole])
lines += ["aes_iv " + iv.hex(), "aes_plain " + plain.hex(), "aes_packet " + (cipher + plain[whole:]).hex()]

open(os.path.join(folder, "rsa-test-vectors.txt"), "w").write("\n".join(lines) + "\n")
os.remove(key); os.remove(pub)
print("written", os.path.join(folder, "rsa-test-vectors.txt"))
