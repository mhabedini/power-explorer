# Watch Together: plan and protocol

You and your friends watch the same film in sync, each on a device of your own, with chat on the side. Up to eight people. No server
of ours, no account.

**Since 31 December 2026 only in one network, such as the Wi-Fi at home.** Over the internet it did not work when it was tried, also not between two
phones: many networks, above all mobile ones, do not let two devices reach each other directly, and there is no relay. So the search in the DHT is switched off:
`INTERNET` in `src/together/mod.rs`, and `overInternet` in the phone app (`flutter build apk --dart-define=INTERNET=true` turns it on). With it off, addresses on the
internet are neither called nor heard, and IPv6 is not used. What is written below about the DHT, routers and IPv6 holds only with it on. Before it is turned on
again it needs a relay, and a try with two devices in two real networks.

| Where | What |
|---|---|
| Windows | In the video player: `src/together/` (the room) and `src/pages/player/together.rs` (its panel) |
| Android, iPhone, iPad, Mac | One Flutter app in `apps/watch_together/` |

All of them speak the protocol below. The numbers in it are tested on both sides against the same examples
(`apps/watch_together/test/vectors.json`).

## What it does

* Someone opens a room and sends its link to the others in any messenger. The link holds a secret key. Whoever has
  the link can join, and nobody else.
* Each person plays the film on their own device. The film itself does not go from one to the other, unless they are in the same home and who has it allows that (see "Films inside the home").
  * **A file:** each opens their own copy. Length and fingerprint are compared, and it warns when they differ.
  * **A web link,** also of YouTube and Instagram: each fetches it from the site.
  * **A torrent:** everyone gets the same torrent and the same file in it, and plays while it downloads.
* Play, pause, jumps and speed go to everyone. Anyone may press.
* When someone's download is behind, the others see it. The film waits for them, or goes on when somebody
  presses **Go on without them**. That person catches up when they can.
* Chat at the side. Who comes later sees the last 50 lines.

## How they find each other

Three ways at once, and the first that works is used:

1. **The local network.** A knock goes to the multicast address 239.255.77.87, ports 21877 and 38877 (two, as Windows keeps whole ranges of ports to itself on some computers). Devices in the same home answer in a second.
   The knock goes out in every network of the device, not only in the one of a VPN. The phone app also knocks at the addresses ending in 1 and 2 of its
   network: there is the computer when the phone is only imitated on it (BlueStacks and others), or the phone whose hotspot it is.
   Such an imitated phone cannot be called from outside, and knocks do not get out of it. So the link also names the addresses of the
   maker at home, and whoever joins tries them first.
2. **The public network of torrents (Mainline DHT).** From the secret key a number of 20 bytes is made. Both look it up there
   and leave their internet address under it. Nobody can get from this number to the key.
3. **Each other.** Who is connected tells the addresses of the rest.

The room uses one UDP port for the search and for the talk. So the address that the DHT sees is the very one at which the router
lets answers in. Both sides send to each other at the same moment, and each router takes the other's packets for
answers ("hole punching"). Nothing is opened in the router. IPv6 is tried beside IPv4.

If two people cannot reach each other but both reach a third, the third passes everything on.

### Where it cannot connect

* Both sit behind a router that uses a new port for every partner ("symmetric NAT"): some companies, hotels,
  mobile networks and VPNs. The program notices this and says so. One of them can change the network, or both use the same VPN.
* A network that blocks UDP or the DHT. In the same home it still works.
* The first time, Windows may ask whether Windows Toolbox may use the network. For the same home, choose Allow.
* On iPhone and iPad, multicast needs a permission that Apple gives to developers on request. Without it, two people in one home
  meet through the internet instead.

It would take a relay server to connect those too. There is none, and the program never claims to be connected when it
is not.

### What others can see

People in a room see each other's internet address, as in a video call. Computers of the DHT see that an address looks
for a number, but not for what. With a torrent, those who share it see the address too, as always.

## Protocol, version 1

Numbers are big-endian. Text is UTF-8. Times are milliseconds of a clock of one's own that only goes forward, from any start.

### The room link

`watchtogether://join/1/KEY`: `1` is the version, `KEY` are 16 random bytes in base64url without padding (22 characters).

It may go on with `?at=192.168.1.5:50123,10.0.0.2:50123`: up to 6 addresses of the maker in home networks (10/8, 172.16/12, 192.168/16, port 1024 or
more). Others are ignored, so a link cannot send anybody elsewhere. Older versions do not look at this part.

Keys, by HKDF-SHA256 with the 16 bytes as input and `watch-together 1` as salt:

| Info | Bytes | For |
|---|---|---|
| `place` | 20 | the number looked up in the DHT |
| `hello` | 32 | sealing hello packets |
| `mix` | 32 | salt for the keys between two people |

### Packets (UDP, at most 1200 bytes)

The first byte tells the kind. `d` (0x64) begins the packets of the DHT.

**Hello (0x01):** `01 | nonce 12 | sealed`. ChaCha20-Poly1305 with the key `hello`, the byte `01` as extra data. Inside, 81 bytes:
`version 1 | member 8 | public key 32 | echo 32 | zero 8`.

* `member` is random for each time somebody joins.
* `public key` is a new X25519 key for each address that is tried. All zeros is a **knock**: "I am here, say hello to me". It is what goes to
  the local network.
* `echo` is the public key last had from the other, or zeros.
* A hello is answered with a hello, unless its echo is already right. It is repeated every second for 30 seconds, then every 10.
* Two connections to the same person: both sides keep the one whose smaller tag is the smaller, and close the other with `bye`, `twice`.
  While one way to somebody works (it answers, or is younger than 5 seconds), nothing is sent on others that are not open yet: a phone
  that is imitated on a computer hears only answers from where it sent its last packet to.
* A hello alone opens nothing: a copy of an old one could be sent by anybody. The connection counts once a data
  packet can be opened.

Keys of two people: HKDF-SHA256 with X25519 as input, `mix` as salt, and `keys | smaller public key | larger public key` as info, 72 bytes: `smaller to larger 32 | larger to smaller 32 | tag 4 | tag 4`. The first
tag marks packets to the larger, the second those to the smaller. A link that leaks later does not open what was said before.

**Data (0x02):** `02 | tag 4 | counter 8 | sealed`. ChaCha20-Poly1305 with the key of that direction, nonce `00000000 | counter`, the
first 13 bytes as extra data. The counter starts at 1 and is never used twice; repeated ones are dropped (window of 64). When a packet that opens comes from a new address, that is where the
answers go from then on.

Inside: `next 4 | later 4 | parts…`. `next` is the number of the next stream piece that is expected, bit *i* of `later` says that
`next + 1 + i` is here already. Parts: `kind 1 | length 2 | bytes`.

* Kind 1: a loose message. May be lost.
* Kind 2: a piece of the stream: `number 4 | last 1 | bytes`. Numbers start at 0. Pieces up to one with `last = 1` are one message. Sent again until confirmed.
  At most 32 are under way.
* Kind 3: a piece of the call, see there. Loose. Older versions skip it.

### Messages (JSON, `t` is the kind)

| `t` | Stream | Fields |
|---|---|---|
| `ping` | loose | `a`: my clock |
| `pong` | loose | `a` as it came, `b`: my clock |
| `hi` | yes | `v`: 1, `app`: text. The first message |
| `say` | yes | `e`: an event, below |
| `peers` | yes | `list`: addresses `"1.2.3.4:5678"` of others |
| `bye` | yes, and loose | `why`: `left`, `full` or `twice` |

**Clocks.** `ping` goes out five times fast, then every 2 seconds. The difference to the other's clock is `b - (a + now) / 2`, from the quickest of the last 8 answers. A time in an event
is always in the clock of the one who sends it *on this connection*. Who passes it on writes it in their own clock. So nobody needs a common clock.

**Events** have `by` (who made it, 16 hex digits), `n` (its number, growing for each person) and `k`. Whoever gets a new
one passes it on to all others. What was seen before is dropped.

* `here`, every 4 seconds and at every change: `name`, `film` (id of the film that is open, or empty), `fit` (`same`, `like`, `other` or empty),
  `late` (true while the film cannot go on there), `why` (`choose`, `load`, `net`, `no` or empty), `got` (percent of the download, or -1), `pos`. Who is silent for 20 seconds is gone.
* `chat`: `name`, `text`, `at` (when it was written).
* `left`: this person leaves.
* `room`: how things stand. `rev`, `film`, `play`, `speed`, `pos` (milliseconds in the film), `at` (when it was there), `hold`, `skip` (lists of people), `wait`, `what` (the reason, for the notice).

**The room** has one state, and the larger `(rev, by)` wins. Who changes something sends all of it with `rev + 1`. When a state that a device made by itself (`hold`, `ready`, `length`) wins against something that the user here did within
the last 2 seconds (play, jump, speed), that is done again on top of it, so that a person never loses to a program. The place in the film is `pos + (now - at) * speed` while `play` is on, `hold` is empty
and `at` has passed, and else `pos`.

**The film:** `id` (8 hex digits), `kind` (`file`, `web`, `torrent`), `name`, `len` (seconds), `size`, `print`, `link`, `by`. A link to a torrent is
`magnet:?xt=urn:btih:HASH&so=INDEX&dn=NAME` with up to 8 `tr=`.

**The fingerprint** of a file: the first 16 bytes, in hex, of SHA-256 over its size (8 bytes) and three pieces of up to 64 KB:
from the start, from the middle (`size / 2`) and from the end (`size - 64 KB`). A file under 192 KB is taken whole instead.
`same`: equal fingerprints. `like`: the lengths differ by at most 2 seconds. Otherwise `other`, with a warning.

**Waiting.** A new film begins with everybody else in `hold`. Who is ready takes themselves out. Who was ready for this film once and falls behind for more than 0.7 seconds
puts themselves in, unless `wait` is off or they are in `skip`. **Go on without them** moves people from `hold` to `skip`. The first friend who comes is put in `hold` by the one whose film it is, so that a film that was opened before does not run away. Who comes later never stops the film. When somebody in `hold`
is gone, the person with the smallest id takes them out, and after 2 seconds anyone does.

**In step.** Each device compares its film with the room. Under 40 ms: nothing. Up to 1.5 seconds: up to 5% faster or slower
until it fits. More: a jump, and not again for 3 seconds.

### Films inside the home

Off at first. Who has the film (a file, a torrent, or a web film that is one file) turns on "Send it to devices at home". Then a TCP port listens,
and `here` gets one more field, `give`: up to 6 addresses like `192.168.1.5:50123` (home networks only, port 1024 or higher), left out when empty. Older versions do not
look at it. Only devices in the same home network are shown the button "Get it from …". A film that was got this way is not passed on again.

Each frame on TCP is `length 4 (big end first) | bytes`, at most 64 KB + 64. One request for each connection:

1. The one who wants it sends a hello packet (as above, with a new key, echo zeros). The other answers with a hello whose echo is that key. Both make their keys as for a room.
2. Sealed: `film id 4 | from 8 | to 8`. `to` is not included. Both 0 ask only for the size.
3. Sealed: `0 | size 8`, or `1` when it is not given (any more).
4. Sealed pieces of at most 64 KB up to `to`. An empty one every 4 seconds means "still here, it is being fetched".

The player reads the film from an address of its own computer, `http://127.0.0.1:port/<24 random hex digits>/<name>`, with ranges. After a break it is asked for again
for 45 seconds.

### Rooms that can be found

Off at first. With "Others at home can find this room" a device answers questions in its own network. These packets go to and from the same UDP sockets, all begin with
`WT`, and only addresses of home networks are heard. `tag` is 8 random bytes, new each time the room is shown.

| Packet | From | What follows |
|---|---|---|
| `WTQ1` | who looks, every 1.5 s to the multicast group | zeros up to 160 bytes |
| `WTR1` | the room | `tag`, how many are in it (1 byte), name of who answers. Nothing about the film |
| `WTA1` | who wants to come in, every 0.7 s | `tag`, new public key 32, name |
| `WTW1` | the room | `tag`, its public key 32. Now both show a number: the mark of the connection (the smaller tag, as a number) modulo 10000 |
| `WTY1` | the room, after somebody pressed a button | `tag`, then a data packet with `1` and the 16 bytes of the room, or `0` |

The keys are made as in a room, with 16 zeros in place of the secret, as the two have none yet. So the number is there to compare: a stranger in the same network could
otherwise pretend to be a friend. It stops mix-ups and simple tricks, not somebody who computes many keys until the number fits. At most three can wait at once, and
who was refused is not heard for a minute.

### The call

Whoever can talk says so in `here` with `call`: `mic`, `cam` and `see` (is the microphone on, is the camera on, does this person look at
the faces). Without `call` an older version or an Apple device is there, and nothing is sent to it. Microphone and camera are off when
a room is entered, and nobody else can turn them on.

A piece (kind 3): `what 1 | how 1 | number 4 | piece 1 | pieces 1 | time 4 | bytes`, at most 1000 bytes and 200 pieces.

* `what`: 1 a sound, 2 a picture, 3 a whole picture (key). A single byte 9 asks for a whole picture.
* `how`: the low four bits are the kind of packing: 1 is AAC-LC, raw, one channel, 48000 Hz, 1024 samples; 2 is H.264 Annex B, with SPS and
  PPS in each key. The next bits are the quarter turns clockwise until it stands upright.
* Pictures: 15 a second, up to 640x480, for 420, 260 or 160 kbit/s, fewer the more people look. A key comes every 4 seconds, for each
  new person who looks, and when it is asked for, at most twice a second. The voice takes 48 kbit/s.
* Nothing is sent again. A sound waits for up to three later ones and then counts as lost. After a lost picture the last one stays until the
  next key, which is asked for.
* What is heard is kept about 85 milliseconds, and played a little faster or slower so that it stays so.
* Only the member at the other end of a connection counts as the sender. Nothing is passed on, so each sends to each.
* Who hides the faces is sent no pictures. Nothing is drawn over YouTube's player: there the faces stand beside or under it.
* On a phone microphone and camera go off as soon as the app is out of sight.

### Limits

What others send is never trusted:

| | |
|---|---|
| Packets | 1200 bytes, 300 a second for each connection; what cannot be opened is dropped without an answer |
| Message | 32 KB, 64 pieces ahead |
| People | 8, and 24 connections |
| Name, chat line, film name, link | 40, 1000, 200 and 8000 characters, without control characters |
| Chat | 5 lines at once from a person, then one a second; besides these, 50 old ones for each connection |
| Addresses from others | 30, public or local ones only |
| `rev` | at most 10,000 above one's own |

* No message can name a file of this device. The name of a film is only shown.
* A link or torrent from someone else opens only after a click, with its address in sight. An address inside one's own network is pointed out.
* Before one's own link is shared, a name and password in it are taken out.
* Someone with the link can annoy a room (pause, write) but nothing more. Then open a new room.

## When something goes wrong

* **Lost connection:** after 15 seconds of silence a person is shown as gone, and the film goes on. Both keep trying, and
  when they are back, the state and the chat are brought up to date.
* **Slow line:** see Waiting.
* **Leaving,** also by closing the window: the film of the others goes on. One's own film stays open and plays alone.
* **Different versions:** other hello versions are dropped, with a notice that one side needs an update.

## The phone and Mac app

One Flutter app, so that the rules exist only twice (Rust, Dart). Only packages of the Flutter team itself are used, among them its web view for YouTube;
encryption, DHT and torrents are written in Dart, and the player is a small native part for each system:

| | Player | Plays |
|---|---|---|
| Android | mpv with FFmpeg | MP4, MKV, WebM, AVI, WMV, FLV, TS, MOV, with H.264, H.265, VP9, AV1 and others |
| iPhone, iPad, Mac | AVPlayer | MP4, MOV, HLS. **Not** MKV or WebM, as Apple's player does not know them |

* Torrents: a small client that only fetches (magnet links, pieces in order, checked against their hashes) and hands them to the player on the device itself.
* Web links: direct links to films and HLS. Of Instagram, the phone app cannot look up the film, and says so.
* YouTube: its official player for other pages, in a web view. YouTube wants nothing drawn over it, so our buttons stand
  under it. A touch on the film itself counts for everybody. During an advertisement the others wait. It has no speeds in
  between, so the app jumps when it is more than half a second off, and learns how much the player loses with a jump.
  Films whose owner does not allow other pages do not play, and the app says so.

* On Android the film is played by mpv with FFmpeg (`dev.jdtech.mpv:libmpv`, GPL 3), so what can be played does not depend on
  the phone. Its own decoders are asked first, as they need less battery. When they give nothing, and always on an imitated
  phone such as BlueStacks, FFmpeg decodes. mpv draws ordinary pictures itself, as the pictures of a decoder can stay black
  where Flutter draws with Vulkan. Only `http`, `https` and chosen files are opened. Subtitles are not shown.

## Trying it on a real Android

Google's emulator works well for this, as it is behind a wall of its own like BlueStacks. The computer opens a room with

    TOOLBOX_ORDERS=orders.txt cargo test --profile quick holds_a_room_for_a_phone -- --ignored --nocapture

and prints its link. It then does what is written into `orders.txt`, a line for each (`film <link>`, `play`, `pause`,
`jump <milliseconds>`, `say <text>`, `talk` with a made-up camera and voice, `end`), and prints what it hears from the phone. With `TOOLBOX_ROOM_LINK` it joins a
room of the phone instead. The link goes into the app with
`adb shell am start -a android.intent.action.VIEW -d '<link>'`. A film on this computer is `http://10.0.2.2:<port>/…` for the emulator.

If the emulator finds no web names (some VPNs block plain lookups), it needs a proxy on the computer, set with
`adb shell settings put global http_proxy 10.0.2.2:<port>`.

**The call without a real camera:** `flutter build apk --release -t tool/talk.dart` makes an app with a made-up camera and voice. It writes each second to
the log what it sent and got (`TALK …`). Started alone, a made-up friend sends everything back; started with a link, it joins that room. A
copy of the Windows program with `--apart` and `TOOLBOX_ROOM=1` does the same with `cam on` and `mic on` in its `do.txt`. As such a copy stays on
its own computer, the emulator needs its address in the link: `?at=10.0.2.2:21880`. Tried on 25 December 2026: the emulator with the Windows program
beside a film, and a phone with Android 9 with the Windows program through the internet: 15 pictures a second both ways.
