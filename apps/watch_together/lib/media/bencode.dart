/// The format of torrents and of the DHT.
library;

import 'dart:convert';
import 'dart:typed_data';

/// Bytes, numbers, lists and maps with text as names. `null` for anything damaged.
Object? decode(Uint8List bytes) => _Reader(bytes).start();

/// Also gives where a value of the outer map stands, as the hash of a torrent is made from its bytes.
(Map<String, Object?>, Uint8List?)? decodeWith(Uint8List bytes, String name) {
  final reader = _Reader(bytes, wanted: name);
  final all = reader.start(whole: false);
  if (all is! Map<String, Object?>) return null;
  return (all, reader.found);
}

class _Bad implements Exception {}

class _Reader {
  _Reader(this.b, {this.wanted});
  final Uint8List b;
  final String? wanted;
  Uint8List? found;
  int at = 0;

  Object? start({bool whole = false}) {
    try {
      return _part(0);
    } on _Bad {
      return null;
    }
  }

  int get _here => at < b.length ? b[at] : throw _Bad();

  int _number(int end, int most) {
    final from = at;
    while (_here != end) {
      if (at - from > most) throw _Bad();
      at++;
    }
    final n = int.tryParse(latin1.decode(b.sublist(from, at)));
    at++;
    return n ?? (throw _Bad());
  }

  Object _part(int deep) {
    if (deep > 12) throw _Bad();
    final c = _here;
    if (c == 0x69) {
      at++;
      return _number(0x65, 22);
    }
    if (c == 0x6c) {
      at++;
      final list = <Object>[];
      while (_here != 0x65) {
        list.add(_part(deep + 1));
      }
      at++;
      return list;
    }
    if (c == 0x64) {
      at++;
      final map = <String, Object?>{};
      while (_here != 0x65) {
        final name = _part(deep + 1);
        if (name is! Uint8List) throw _Bad();
        final text = latin1.decode(name), from = at;
        map[text] = _part(deep + 1);
        if (deep == 0 && text == wanted) found = b.sublist(from, at);
      }
      at++;
      return map;
    }
    if (c < 0x30 || c > 0x39) throw _Bad();
    final length = _number(0x3a, 8);
    if (length < 0 || at + length > b.length) throw _Bad();
    at += length;
    return b.sublist(at - length, at);
  }
}

/// How many bytes the value at the start takes, as of an answer that other bytes follow.
int lengthOf(Uint8List bytes) {
  final reader = _Reader(bytes);
  return reader.start() == null ? 0 : reader.at;
}

Uint8List encode(Object? v) {
  final out = BytesBuilder();
  void put(Object? v) {
    switch (v) {
      case int():
        out.add(ascii.encode('i${v}e'));
      case String():
        put(utf8.encode(v));
      case List<int>():
        out.add(ascii.encode('${v.length}:'));
        out.add(v);
      case List():
        out.addByte(0x6c);
        v.forEach(put);
        out.addByte(0x65);
      case Map():
        out.addByte(0x64);
        for (final k in v.keys.cast<String>().toList()..sort()) {
          put(k);
          put(v[k]);
        }
        out.addByte(0x65);
    }
  }

  put(v);
  return out.toBytes();
}
