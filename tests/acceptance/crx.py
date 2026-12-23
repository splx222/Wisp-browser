"""Makes signed extension packages (CRX3) for the tests, with a throwaway key made from a fixed seed.

    python crx.py FILES.zip OUT.crx
"""
import hashlib, random, sys


def prime(r, bits=512):
    while True:
        n = r.getrandbits(bits) | 3 << bits - 2 | 1; d = n - 1; s = (d & -d).bit_length() - 1
        if any(n % p == 0 for p in (3, 5, 7, 11, 13, 17, 19, 23)) or (n - 1) % 65537 == 0: continue
        def ok(a):
            x = pow(a, d >> s, n)
            return x in (1, n - 1) or any((x := x * x % n) == n - 1 for _ in range(s))
        if all(ok(r.randrange(2, n)) for _ in range(24)): return n


r = random.Random(7); P, Q = prime(r), prime(r); N, E = P * Q, 65537; D = pow(E, -1, (P - 1) * (Q - 1))


def der(tag, d):
    n = len(d); return bytes([tag]) + (bytes([n]) if n < 128 else bytes([128 + (n.bit_length() + 7) // 8]) + n.to_bytes((n.bit_length() + 7) // 8, "big")) + d


num = lambda v: der(2, v.to_bytes(v.bit_length() // 8 + 1, "big"))
KEY = der(0x30, bytes.fromhex("300d06092a864886f70d0101010500") + der(3, b"\0" + der(0x30, num(N) + num(E))))
ID = "".join(chr(97 + int(c, 16)) for c in hashlib.sha256(KEY).hexdigest()[:32])


def sign(data):
    t = bytes.fromhex("3031300d060960864801650304020105000420") + hashlib.sha256(data).digest()
    return pow(int.from_bytes(b"\0\1" + b"\xff" * (125 - len(t)) + b"\0" + t, "big"), D, N).to_bytes(128, "big")


def package(files):
    var = lambda n: bytes([n & 127 | 128]) + var(n >> 7) if n > 127 else bytes([n])
    part = lambda f, d: var(f << 3 | 2) + var(len(d)) + d
    said = part(1, hashlib.sha256(KEY).digest()[:16])
    sig = sign(b"CRX3 SignedData\0" + len(said).to_bytes(4, "little") + said + files)
    head = part(2, part(1, b"the store's key") + part(2, b"its signature")) + part(2, part(1, KEY) + part(2, sig)) + part(10000, said)
    return b"Cr24" + (3).to_bytes(4, "little") + len(head).to_bytes(4, "little") + head + files


if __name__ == "__main__":
    open(sys.argv[2], "wb").write(package(open(sys.argv[1], "rb").read()))
