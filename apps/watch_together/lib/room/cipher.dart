/// ChaCha20-Poly1305 (RFC 8439), X25519 (RFC 7748) and HKDF-SHA256 (RFC 5869), in plain Dart. The tests hold the
/// examples of those papers. Every X25519 key serves for one connection only.
library;

import 'dart:math';
import 'dart:typed_data';

import 'package:crypto/crypto.dart';

final _dice = Random.secure();

Uint8List randomBytes(int n) => Uint8List.fromList(List.generate(n, (_) => _dice.nextInt(256)));

Uint8List hkdf(List<int> salt, List<int> from, List<int> info, int length) {
  final key = Hmac(sha256, Hmac(sha256, salt).convert(from).bytes);
  final out = BytesBuilder();
  var last = <int>[];
  for (var i = 1; out.length < length; i++) {
    last = key.convert([...last, ...info, i]).bytes;
    out.add(last);
  }
  return Uint8List.sublistView(out.toBytes(), 0, length);
}

const _all = 0xFFFFFFFF;

/// The stream of ChaCha20 from block [counter] on, laid over [bytes], whose length is a multiple of 64. The numbers have
/// names of their own, as in a list they would be many times slower, and whole films go through here.
void _lay(Uint8List key, int counter, Uint8List nonce, Uint8List bytes) {
  final k = ByteData.sublistView(key), n = ByteData.sublistView(nonce);
  final words = [for (var i = 0; i < 8; i++) k.getUint32(4 * i, Endian.little), counter, for (var i = 0; i < 3; i++) n.getUint32(4 * i, Endian.little)];
  final s = Uint32List.fromList([0x61707865, 0x3320646e, 0x79622d32, 0x6b206574, ...words]);
  final out = ByteData.sublistView(bytes);
  for (var at = 0; at < bytes.length; at += 64) {
    var x0 = s[0];
    var x1 = s[1];
    var x2 = s[2];
    var x3 = s[3];
    var x4 = s[4];
    var x5 = s[5];
    var x6 = s[6];
    var x7 = s[7];
    var x8 = s[8];
    var x9 = s[9];
    var x10 = s[10];
    var x11 = s[11];
    var x12 = s[12];
    var x13 = s[13];
    var x14 = s[14];
    var x15 = s[15];
    for (var round = 0; round < 10; round++) {
      x0 = (x0 + x4) & _all;
      x12 ^= x0;
      x12 = ((x12 << 16) | (x12 >>> 16)) & _all;
      x8 = (x8 + x12) & _all;
      x4 ^= x8;
      x4 = ((x4 << 12) | (x4 >>> 20)) & _all;
      x0 = (x0 + x4) & _all;
      x12 ^= x0;
      x12 = ((x12 << 8) | (x12 >>> 24)) & _all;
      x8 = (x8 + x12) & _all;
      x4 ^= x8;
      x4 = ((x4 << 7) | (x4 >>> 25)) & _all;
      x1 = (x1 + x5) & _all;
      x13 ^= x1;
      x13 = ((x13 << 16) | (x13 >>> 16)) & _all;
      x9 = (x9 + x13) & _all;
      x5 ^= x9;
      x5 = ((x5 << 12) | (x5 >>> 20)) & _all;
      x1 = (x1 + x5) & _all;
      x13 ^= x1;
      x13 = ((x13 << 8) | (x13 >>> 24)) & _all;
      x9 = (x9 + x13) & _all;
      x5 ^= x9;
      x5 = ((x5 << 7) | (x5 >>> 25)) & _all;
      x2 = (x2 + x6) & _all;
      x14 ^= x2;
      x14 = ((x14 << 16) | (x14 >>> 16)) & _all;
      x10 = (x10 + x14) & _all;
      x6 ^= x10;
      x6 = ((x6 << 12) | (x6 >>> 20)) & _all;
      x2 = (x2 + x6) & _all;
      x14 ^= x2;
      x14 = ((x14 << 8) | (x14 >>> 24)) & _all;
      x10 = (x10 + x14) & _all;
      x6 ^= x10;
      x6 = ((x6 << 7) | (x6 >>> 25)) & _all;
      x3 = (x3 + x7) & _all;
      x15 ^= x3;
      x15 = ((x15 << 16) | (x15 >>> 16)) & _all;
      x11 = (x11 + x15) & _all;
      x7 ^= x11;
      x7 = ((x7 << 12) | (x7 >>> 20)) & _all;
      x3 = (x3 + x7) & _all;
      x15 ^= x3;
      x15 = ((x15 << 8) | (x15 >>> 24)) & _all;
      x11 = (x11 + x15) & _all;
      x7 ^= x11;
      x7 = ((x7 << 7) | (x7 >>> 25)) & _all;
      x0 = (x0 + x5) & _all;
      x15 ^= x0;
      x15 = ((x15 << 16) | (x15 >>> 16)) & _all;
      x10 = (x10 + x15) & _all;
      x5 ^= x10;
      x5 = ((x5 << 12) | (x5 >>> 20)) & _all;
      x0 = (x0 + x5) & _all;
      x15 ^= x0;
      x15 = ((x15 << 8) | (x15 >>> 24)) & _all;
      x10 = (x10 + x15) & _all;
      x5 ^= x10;
      x5 = ((x5 << 7) | (x5 >>> 25)) & _all;
      x1 = (x1 + x6) & _all;
      x12 ^= x1;
      x12 = ((x12 << 16) | (x12 >>> 16)) & _all;
      x11 = (x11 + x12) & _all;
      x6 ^= x11;
      x6 = ((x6 << 12) | (x6 >>> 20)) & _all;
      x1 = (x1 + x6) & _all;
      x12 ^= x1;
      x12 = ((x12 << 8) | (x12 >>> 24)) & _all;
      x11 = (x11 + x12) & _all;
      x6 ^= x11;
      x6 = ((x6 << 7) | (x6 >>> 25)) & _all;
      x2 = (x2 + x7) & _all;
      x13 ^= x2;
      x13 = ((x13 << 16) | (x13 >>> 16)) & _all;
      x8 = (x8 + x13) & _all;
      x7 ^= x8;
      x7 = ((x7 << 12) | (x7 >>> 20)) & _all;
      x2 = (x2 + x7) & _all;
      x13 ^= x2;
      x13 = ((x13 << 8) | (x13 >>> 24)) & _all;
      x8 = (x8 + x13) & _all;
      x7 ^= x8;
      x7 = ((x7 << 7) | (x7 >>> 25)) & _all;
      x3 = (x3 + x4) & _all;
      x14 ^= x3;
      x14 = ((x14 << 16) | (x14 >>> 16)) & _all;
      x9 = (x9 + x14) & _all;
      x4 ^= x9;
      x4 = ((x4 << 12) | (x4 >>> 20)) & _all;
      x3 = (x3 + x4) & _all;
      x14 ^= x3;
      x14 = ((x14 << 8) | (x14 >>> 24)) & _all;
      x9 = (x9 + x14) & _all;
      x4 ^= x9;
      x4 = ((x4 << 7) | (x4 >>> 25)) & _all;
    }
    out.setUint32(at + 0, out.getUint32(at + 0, Endian.little) ^ ((x0 + s[0]) & _all), Endian.little);
    out.setUint32(at + 4, out.getUint32(at + 4, Endian.little) ^ ((x1 + s[1]) & _all), Endian.little);
    out.setUint32(at + 8, out.getUint32(at + 8, Endian.little) ^ ((x2 + s[2]) & _all), Endian.little);
    out.setUint32(at + 12, out.getUint32(at + 12, Endian.little) ^ ((x3 + s[3]) & _all), Endian.little);
    out.setUint32(at + 16, out.getUint32(at + 16, Endian.little) ^ ((x4 + s[4]) & _all), Endian.little);
    out.setUint32(at + 20, out.getUint32(at + 20, Endian.little) ^ ((x5 + s[5]) & _all), Endian.little);
    out.setUint32(at + 24, out.getUint32(at + 24, Endian.little) ^ ((x6 + s[6]) & _all), Endian.little);
    out.setUint32(at + 28, out.getUint32(at + 28, Endian.little) ^ ((x7 + s[7]) & _all), Endian.little);
    out.setUint32(at + 32, out.getUint32(at + 32, Endian.little) ^ ((x8 + s[8]) & _all), Endian.little);
    out.setUint32(at + 36, out.getUint32(at + 36, Endian.little) ^ ((x9 + s[9]) & _all), Endian.little);
    out.setUint32(at + 40, out.getUint32(at + 40, Endian.little) ^ ((x10 + s[10]) & _all), Endian.little);
    out.setUint32(at + 44, out.getUint32(at + 44, Endian.little) ^ ((x11 + s[11]) & _all), Endian.little);
    out.setUint32(at + 48, out.getUint32(at + 48, Endian.little) ^ ((x12 + s[12]) & _all), Endian.little);
    out.setUint32(at + 52, out.getUint32(at + 52, Endian.little) ^ ((x13 + s[13]) & _all), Endian.little);
    out.setUint32(at + 56, out.getUint32(at + 56, Endian.little) ^ ((x14 + s[14]) & _all), Endian.little);
    out.setUint32(at + 60, out.getUint32(at + 60, Endian.little) ^ ((x15 + s[15]) & _all), Endian.little);
    s[12]++;
  }
}

Uint8List _block(Uint8List key, int counter, Uint8List nonce) {
  final out = Uint8List(64);
  _lay(key, counter, nonce, out);
  return out;
}

Uint8List _stream(Uint8List key, Uint8List nonce, Uint8List text) {
  final out = Uint8List((text.length + 63) & ~63)..setRange(0, text.length, text);
  _lay(key, 1, nonce, out);
  return Uint8List.sublistView(out, 0, text.length);
}

BigInt _little(List<int> bytes) {
  var n = BigInt.zero;
  for (final b in bytes.reversed) {
    n = (n << 8) | BigInt.from(b);
  }
  return n;
}

Uint8List _bytes(BigInt n, int length) {
  final out = Uint8List(length);
  final low = BigInt.from(0xFF);
  for (var i = 0; i < length; i++) {
    out[i] = (n & low).toInt();
    n >>= 8;
  }
  return out;
}

/// In five parts of 26 bits, so that every product fits into a number.
Uint8List poly1305(Uint8List key, Uint8List text) {
  const low = 0x3FFFFFF;
  final k = ByteData.sublistView(key);
  final t0 = k.getUint32(0, Endian.little), t1 = k.getUint32(4, Endian.little), t2 = k.getUint32(8, Endian.little), t3 = k.getUint32(12, Endian.little);
  final r0 = t0 & 0x3FFFFFF, r1 = ((t0 >>> 26) | (t1 << 6)) & 0x3FFFF03, r2 = ((t1 >>> 20) | (t2 << 12)) & 0x3FFC0FF;
  final r3 = ((t2 >>> 14) | (t3 << 18)) & 0x3F03FFF, r4 = (t3 >>> 8) & 0x00FFFFF;
  final s1 = r1 * 5, s2 = r2 * 5, s3 = r3 * 5, s4 = r4 * 5;
  var h0 = 0, h1 = 0, h2 = 0, h3 = 0, h4 = 0;
  var part = ByteData.sublistView(text);
  final whole = text.length & ~15;
  for (var at = 0; at < text.length; at += 16) {
    var top = 1 << 24, from = at;
    if (at == whole) {
      // The last part ends with a one, and then zeros.
      final last = Uint8List(16)..setRange(0, text.length - at, text, at);
      last[text.length - at] = 1;
      part = ByteData.sublistView(last);
      (top, from) = (0, 0);
    }
    final a = part.getUint32(from, Endian.little), b = part.getUint32(from + 4, Endian.little), c = part.getUint32(from + 8, Endian.little), d = part.getUint32(from + 12, Endian.little);
    h0 += a & low;
    h1 += ((a >>> 26) | (b << 6)) & low;
    h2 += ((b >>> 20) | (c << 12)) & low;
    h3 += ((c >>> 14) | (d << 18)) & low;
    h4 += (d >>> 8) | top;
    final d0 = h0 * r0 + h1 * s4 + h2 * s3 + h3 * s2 + h4 * s1;
    var d1 = h0 * r1 + h1 * r0 + h2 * s4 + h3 * s3 + h4 * s2;
    var d2 = h0 * r2 + h1 * r1 + h2 * r0 + h3 * s4 + h4 * s3;
    var d3 = h0 * r3 + h1 * r2 + h2 * r1 + h3 * r0 + h4 * s4;
    var d4 = h0 * r4 + h1 * r3 + h2 * r2 + h3 * r1 + h4 * r0;
    h0 = d0 & low;
    d1 += d0 >>> 26;
    h1 = d1 & low;
    d2 += d1 >>> 26;
    h2 = d2 & low;
    d3 += d2 >>> 26;
    h3 = d3 & low;
    d4 += d3 >>> 26;
    h4 = d4 & low;
    h0 += (d4 >>> 26) * 5;
    h1 += h0 >>> 26;
    h0 &= low;
  }
  var sum = BigInt.zero;
  for (final h in [h4, h3, h2, h1, h0]) {
    sum = (sum << 26) + BigInt.from(h);
  }
  return _bytes(sum % _p1305 + _little(key.sublist(16, 32)), 16);
}

final _p1305 = (BigInt.one << 130) - BigInt.from(5);

Uint8List _tag(Uint8List key, Uint8List nonce, List<int> extra, Uint8List sealed) {
  int whole(int n) => (n + 15) & ~15;
  final at = whole(extra.length), end = at + whole(sealed.length);
  final text = Uint8List(end + 16)
    ..setRange(0, extra.length, extra)
    ..setRange(at, at + sealed.length, sealed);
  ByteData.sublistView(text)
    ..setUint64(end, extra.length, Endian.little)
    ..setUint64(end + 8, sealed.length, Endian.little);
  return poly1305(Uint8List.sublistView(_block(key, 0, nonce), 0, 32), text);
}

Uint8List seal(Uint8List key, Uint8List nonce, List<int> extra, Uint8List text) {
  final sealed = _stream(key, nonce, text);
  return Uint8List(sealed.length + 16)
    ..setRange(0, sealed.length, sealed)
    ..setRange(sealed.length, sealed.length + 16, _tag(key, nonce, extra, sealed));
}

/// `null` when it was not sealed with this key, or was changed on the way.
Uint8List? unseal(Uint8List key, Uint8List nonce, List<int> extra, Uint8List packet) {
  if (packet.length < 16) return null;
  final sealed = Uint8List.sublistView(packet, 0, packet.length - 16);
  final tag = _tag(key, nonce, extra, sealed);
  var differs = 0;
  for (var i = 0; i < 16; i++) {
    differs |= tag[i] ^ packet[sealed.length + i];
  }
  return differs == 0 ? _stream(key, nonce, sealed) : null;
}

final _p = (BigInt.one << 255) - BigInt.from(19);
final _a24 = BigInt.from(121665);

/// `null` when the other key is one that gives nothing.
Uint8List? x25519(Uint8List private, Uint8List public) {
  final k = Uint8List.fromList(private);
  k[0] &= 248;
  k[31] = (k[31] & 127) | 64;
  final u = Uint8List.fromList(public);
  u[31] &= 127;
  final x1 = _little(u) % _p;
  var (x2, z2, x3, z3) = (BigInt.one, BigInt.zero, x1, BigInt.one);
  var swap = 0;
  for (var t = 254; t >= 0; t--) {
    final bit = (k[t >> 3] >> (t & 7)) & 1;
    if (swap != bit) (x2, z2, x3, z3) = (x3, z3, x2, z2);
    swap = bit;
    final a = x2 + z2, b = x2 - z2;
    final aa = a * a % _p, bb = b * b % _p;
    final e = aa - bb;
    final da = (x3 - z3) * a % _p, cb = (x3 + z3) * b % _p;
    final sum = da + cb, less = da - cb;
    x3 = sum * sum % _p;
    z3 = x1 * (less * less % _p) % _p;
    x2 = aa * bb % _p;
    z2 = e * (aa + _a24 * e % _p) % _p;
  }
  if (swap == 1) (x2, z2) = (x3, z3);
  if (z2 == BigInt.zero) return null;
  final out = x2 * z2.modPow(_p - BigInt.two, _p) % _p;
  return out == BigInt.zero ? null : _bytes(out, 32);
}

final _base = Uint8List.fromList([9, ...Uint8List(31)]);

Uint8List publicOf(Uint8List private) => x25519(private, _base)!;
