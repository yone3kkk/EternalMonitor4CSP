# EternalMonitor technical decisions

## Language choices

### Rust for the Windows host

- Good fit for a multi-stage capture/encode/transport pipeline
- Works well with `tokio`, `windows`, and `ffmpeg-next`
- Keeps the host codebase native and low-level without switching to C++

Rejected: C++ (more binding and build overhead for this repo shape), C#
(wrong fit for the native graphics and transport path).

### Swift for the iPad app

Direct access to VideoToolbox, Metal, Network, and UIKit/SwiftUI.

Rejected: React Native / Flutter. Wrong fit for this decode/render stack.

## Capture

### DXGI Desktop Duplication, CPU readback

The practical Windows desktop-capture API. The pipeline does one full-frame
copy (staging-texture readback into a recycled `Arc` buffer) and composites
the cursor on the CPU. Dirty-rect metadata is queried but not yet used for
partial encode. A zero-copy GPU path (capture texture straight into the
encoder) remains future work; measure first, because after the v0.2.0
hot-path work the readback is no longer the dominant cost at 1080p60.

## Encoder

### `ffmpeg-next` pinned to FFmpeg 7.1, multi-vendor hardware encode

The host detects the GPU vendor via DXGI adapter enumeration and walks a
vendor-preferred chain (NVENC / AMF / QSV, then libx264) with per-encoder
low-latency options. FFmpeg is pinned to 7.1 everywhere: the Windows DLLs,
CI's downloaded SDK, and Homebrew `ffmpeg@7`. The bytes tested are the bytes
shipped. Upgrading to 8.x is deliberately a separate change now that the E2E
harness exists to validate it.

AMF is the fragile path (startup keyframes without parameter sets, strict
VideoToolbox level requirements). Its guards were developed against real
hardware and get preserved verbatim through refactors.

### H.264 baseline default, HEVC opt-in

Baseline H.264 is the simplest compatibility target for VideoToolbox
startup. HEVC ships behind a host setting ("Prefer HEVC") until it has been
proven on each hardware encoder. Negotiation requires both the setting and
the client's advertised decode capability, and any HEVC open failure falls
back to H.264 silently.

### Encoder reconfiguration = session reopen

Hardware encoders ignore bitrate pokes on an open context, so every real
change (ABR rung, slider, codec switch) reopens the encoder session (50 to
200 ms, same stream epoch) and forces an IDR. The old per-frame
`apply_bitrate` call, which silently did nothing on NVENC and AMF, is gone.
The GUI value is now the ABR ceiling and is labeled accordingly.

## Transport & protocol

### Protocol v2: raw Annex B over custom UDP framing, one socket for media and control

v2 replaced the v1 format (FlatBuffers `FramePacket`, a 16-byte fragment
header, and a fire-and-forget `ETERNALHELLO`) as a clean break. Both sides
ship together, and each side recognizes the other's legacy traffic well
enough to say "update the other half". The break was the point: v1 had no
version field, no session identity, and no back channel, so compatible
evolution wasn't possible.

- FlatBuffers removed. The only dynamic field was the frame payload itself;
  width, height, and codec belong in the control plane (STREAM_CONFIG). So
  media is a fixed 32-byte header plus raw Annex B. One less serialization
  layer on the per-frame hot path, one less parser to fuzz.
- No app-layer checksum. UDP's checksum plus magic/version/session checks
  and strict length validation catch stray and truncated datagrams. A
  corrupted-but-valid datagram costs at most an artifact until the next
  keyframe, which the recovery path requests anyway. A CRC would tax every
  packet to protect against the rarest failure with the mildest
  consequence.
- FEC deferred. Consumer-WiFi loss is bursty, which single-XOR parity
  handles poorly. Pacing, keyframe recovery, and ABR carry v0.2.0; packet
  types and flag bits stay reserved for FEC if measurement ever justifies
  it.
- Client liveness is its receiver reports (500 ms cadence) rather than a
  dedicated heartbeat message. The reports must flow anyway to drive ABR.

Rejected: TCP (head-of-line blocking), WebRTC (too heavy), RTP/RTCP (we
would use a fraction of it and still need custom extensions for input and
config).

### Adaptive bitrate on the host, signals from the client

The host owns the ladder because it owns the encoder; the client just
reports what it sees. Loss or keyframe-request pressure steps down,
sustained clean reports step up, and the GUI slider caps the ladder.

## Discovery

### mDNS/DNS-SD, best effort, manual IP as the guaranteed path

The host advertises `_eternaldisplay._udp` (TXT: `version`, `proto=2`,
`platform`), re-upserting every 60 s. The v0.1.x refresh unregistered
first, which created a periodic discovery hole. Exit sends goodbye packets.
Multicast-filtering networks still exist, so manual IP and the QR code stay
first-class.

## Virtual display

### Bundled third-party Indirect Display Driver, managed on demand

The extended display drives the bundled
[VirtualDrivers/Virtual-Display-Driver](https://github.com/VirtualDrivers/Virtual-Display-Driver).
Its MIT license is verified, and its license text ships in the installer
next to the driver. The host doesn't run elevated, so the installer
registers two SYSTEM scheduled tasks (enable/disable) that the host
triggers via `schtasks`, avoiding a per-toggle UAC prompt.

- Enabled only while an iPad is connected. Disabled on exit, target change,
  startup, panic, and 10 s after client loss (the v2 liveness signal finally
  made idle teardown possible; the grace period lets a quick reconnect keep it).
- The iPad mirrors the primary display while the virtual display starts, and
  the stream restarts onto it once it attaches. That capture must deliver a
  real image within 5 s; a display that fails to duplicate or only times out
  goes back to the mirror and counts as a failed start. The 5 s run from the
  switch, across any pipeline restart meanwhile. Capture never waits for the
  driver: one worker thread makes every change, in order, and quitting stops
  it before its final Disable. The iPad gives up 10 s after
  the handshake without a frame, which a slow Enable task plus the attach wait
  could exceed. With the mirror showing meanwhile, the display has 30 s to
  attach after the Enable instead of 10 s. A start that fails is remembered
  until the user clicks Try again, restarts the stream or changes the mode,
  so reconnects mirror instead of toggling the driver again. The host changes the driver at most
  once per 10 s on its own.
- Before enabling, the host writes `vdd_settings.xml` so the virtual
  display offers the iPad's native landscape resolution and refresh. There
  is an opt-out in Settings. The worker also names the main screen's
  graphics card there just before each Enable, the driver's only way to pick
  a card, and replaces only a name it may: on a driver Setup installed, an
  empty or `default` one, or its own last one. A start that fails, and a
  second screen that shows no picture, log a display snapshot while the
  display is still on, with the card the driver rendered on.
- A first-party signed display driver remains a long-term goal.

## Input relay

### Normalized coordinates on the wire, a pure gesture machine on the client, `SendInput` on the host

Touches are normalized over the displayed video (letterbox-corrected), which
makes the wire format resolution-independent. Tap-vs-drag-vs-scroll
disambiguation is a pure state machine: tap clicks on release, a drag
commits after slop, and the Pencil presses immediately because ink can't
wait out a disambiguation window. Edges are sent twice with one event id and
deduped host-side, which buys loss tolerance without retransmit machinery.
Injection maps through the captured output's desktop rectangle, so
multi-monitor and virtual-display layouts land clicks on the right screen.

## Versioning & release

- One version, single-sourced from `host/Cargo.toml` (`env!` into the
  banner and the mDNS TXT), matched by the iOS `MARKETING_VERSION`.
- CI builds releases from a `v*` tag: pinned FFmpeg, and the bundled driver
  pinned by tag AND by the asset's SHA-256 with a hard fail on mismatch.
  (Upstream ships the setup wrapper unsigned — the driver files inside are
  the signed part — so exact-bytes pinning is the supply-chain gate, and
  the workflow reports the Authenticode status informationally in case
  upstream starts signing.) The installer's SHA-256 is published in the
  release body, where the website reads it.

## v0.3.0 decisions

### Keep v2 and negotiate additions

The existing prefix, session-id gate, nonce replay and codec behavior stay intact.
NACK, audio, keyboard and pairing additions use capability bits and append-only
control tails. Old parsers can ignore optional tails; matching release builds are
still the supported combination. v0.1 used a different protocol and cannot stream
with v2.

### Repair missing fragments before requesting an IDR

A bounded NACK history repairs the specific lost fragments within a short delay.
This avoids multiplying WiFi fragment loss into keyframe storms. FEC remains
reserved: it would spend bandwidth on clean links and needs separate device
measurements. Keyframe recovery remains available when repair expires.

### Let the repair window follow real WiFi timing

The first repair window held at most three frames for 8–25 ms and asked for a
frame's missing fragments once, retrying once. A physical iPad on the LAN, with
the PC wired, showed why that failed on real WiFi even without injected loss.
Fragments arrived a few milliseconds out of order, so most repairs were filled
by the late original. Stalls released several frames at once, and the
three-frame bound evicted frames milliseconds before their last fragment. A
second loss in the same frame waited for the retry. A packet capture on the PC
showed the iPad's repair requests sometimes arriving about 100 ms late, while
the host answered each within 0.1 ms.

The iPad now holds up to eight frames, requests each missing fragment as soon as
it is seen, and pauses the 25 ms deadline while media or repairs stop flowing,
by at most 100 ms per frame. The host resends a fragment again after 5 ms rather
than 20 ms, so a retry can replace a lost resend. On the physical iPad over WiFi
with 3% injected loss and 1% reordering, keyframe requests fell from 5–22 to 0–1
per 20 s; the clean and 40 Mbps burst rows had no drops. A frame that is truly
lost waits up to 100 ms longer before its keyframe request when nothing else is
flowing. Marking the socket as interactive voice did not change the request
delay, so the default service class stays.

WiFi also delivered some one-datagram frames after their successor. Handing the
successor to the decoder first made the HEVC decoder reject the late frame and
every frame that referred to it. The same bitstream decoded cleanly on the iPad
offline and over USB. A complete frame that skips a sequence number now waits up
to half a frame period for the missing one; keyframes do not wait. When a stall
expires several frames together, the iPad sends one keyframe request per 500 ms,
the host's own grant interval, instead of one per frame. With both changes the
3% loss row passed three runs in a row with at most one drop and one keyframe
request each.

A frame with more than 64 missing fragments used to request a keyframe at once,
because one NACK names at most 64. At 40 Mbps a 3440×1440 frame is 72
fragments, so over Tailscale a short stall made that rule fire, and 13 of 15
such frames then completed from late or repaired fragments. The iPad now
requests a wide gap in several NACKs and asks for a keyframe only when a frame
is dropped. Evidence: `EternalMonitor-Handoff/evidence/rc-hardware-20260924/`.

### Repair a keyframe until it completes

On WiFi with 4-22% loss, iPads held a frozen picture for 1-4 s and then
reconnected. The PC answered every keyframe request at once, but each
replacement keyframe arrived incomplete. A keyframe at 1080p is 80-300
fragments, so at 10% loss one round of requests and repairs leaves some
missing. The iPad asked again once, and dropped the keyframe at its 25 ms
deadline because the small frames sent after it were already complete. Those
frames need the keyframe, so the decoder held the picture and asked for
another, which failed the same way.

A keyframe now keeps its place while the frames after it complete. At its
deadline it is held, like a frame with nothing behind it, until it completes,
a newer keyframe completes, a second has passed, or the 32 frames the
assembler holds are full. The hold only moves its deadline. The keyframe's
requests follow one schedule: after its first retry it asks again every RTT +
5 ms, sooner than which no repair can return, and only once something has
arrived since its last request. The repair simulation
(`proto/tests/wifi_repair_sim.rs`, 10% loss each way, 150-fragment keyframes
at 60 fps) completed 148 of 390 keyframes before, with 35 freezes over a
second and the longest 3.4 s. After, it completes 394 of 399, the longest
freeze is 0.61 s, and no freeze lasts a second. The 1% loss rows also lost
fewer frames.

Delta frames keep the 25 ms rule and their single retry. Holding them too,
for at most 100 ms, with every frame asking again, removed nearly every
remaining drop in the simulation, but raised the p50 latency at 10% loss from
6.6 to 10.7 ms. It would also undo the repair-window rules above, which were
tuned on a physical iPad, so it waits for a device run.

### Answer a loss after a recovery at once

With keyframes repaired, the first run on real encoders under loss (NVENC and
AMF, headless hosts with synthetic capture and the fake iPad, 1-10% loss and
300 ms outages) put the longest recoveries somewhere else. The PC's IDR began
to arrive 15-130 ms after a request (medians), AMF's reopen included. But at
10% loss the next frame was often lost within half a second of a recovery
landing. The iPad sends one keyframe request per 500 ms and the PC grants one
per 500 ms, so that loss waited for the decoder's next try 600 ms later. Most
recoveries over half a second began that way. Keyframe size was not the cause:
a P-frame was 20-30 KB, an IDR 30-100 KB, sent within one frame interval.

A loss after a recovery now gets its own IDR at once. When a keyframe has
arrived since the iPad's last request, its next GapLoss request goes inside
the 500 ms spacing, once per keyframe, without moving that spacing. The PC
grants it inside its own window when the frame the request names is at or
past the first keyframe the PC sent since its last grant, because then the
iPad already had that recovery. That grant doesn't move the window either. A
request that names an older frame, or none, as the decoder's requests do,
waits as before, so one loss still gets one IDR. A PC that does this sets
`HOSTCAP_KEYFRAME_PER_LOSS`, and the iPad asks early only such a PC. An older
PC moves its window for any grant, so an early request it granted could push
the iPad's next one out of its window.

AMF still reopens for each forced keyframe, at most once per 500 ms, so on
AMF the IDR for such a loss can still wait for that limit. The 300 ms outage
rows, which end with one request after the outage, are unchanged.

### Use Apple's usbmuxd tunnel for USB

Apple's installed device service handles the cable/trust relationship. EMLINK
wraps existing v2 datagrams, so the session, pairing, media and input machinery
stay shared with UDP. The iPad listener is loopback-only. Host frame queues are
bounded and drop whole access units with an IDR request. On 2026-09-23, the
reference PC streamed a moving 2732×2048 extended desktop to the physical iPad
for 642.9 seconds at 57.2 decoded FPS with zero drops. Rear USB-C with a C-to-C
data cable also charged the battery during that run. Timed cable takeover,
fallback and first-install trust still require their own device checks.

### Use libopus on simulator and device

The AudioToolbox experiment created a converter but produced 840 frames for the
first 960-frame packet and no useful concealment from a missing packet. The
source-built, pinned libopus package gives one tested 960-frame/PLC path. The
FFmpeg low-delay encoder uses CELT, which has no SILK in-band FEC; unavailable DTX
options are not reported as active. Compact reset silence packets cover quiet
periods. See `docs/audio-codec.md` for the probes, pins and license notices.

### Pairing controls access; encryption is deferred

A CSPRNG host token, rotating six-digit code, IP cooldown and Keychain persistence
prevent an unauthenticated LAN peer from casually taking control. USB trusts
physical access. This model does not hide the code, token or stream from a network
observer. Adding encryption requires a separate authenticated key-exchange design;
the current app is for trusted local networks.

### Keep Network.framework as the default UDP backend

The bounded BSD receive path remains selectable for device comparisons. Local
1440p/40 Mbps burst runs reached about 60 fps with zero drops on both paths, so
there was no measured gain to justify changing the existing default. Software
simulator results do not settle device behavior.

### Give ordinary users permission to run the VDD tasks

The installer owns privileged driver setup. A normal host launch needs read and
execute access to the SYSTEM enable/disable tasks, not a UAC prompt for every
connection. Their ACL grants that access to BUILTIN\Users; the host reports the
actual scheduler error. The 2026-09-23 campaign verified these tasks from a
Limited user token, including attach, disconnect and host-exit cleanup. The
installed host also attaches the physical iPad's extended display without
elevating the host. The final campaign on main remains required.

### Keep YUV420P after the native input-format comparison

Keep YUV420P as the default. On the reference Windows PC on 2026-09-23,
NVIDIA H.264 accepted BGRA for 601.347 seconds at 58.27 decoded fps.
The four quadrant mean channel errors against YUV420P were 0, 0, 0.33,
and 1 out of 255, below the 12/255 limit.

The pinned FFmpeg SDK's AMD H.264 encoder did not advertise BGRA or BGR0
input. The explicit BGRA run therefore fell back to libx264 and failed the
AMD hardware assertion. Its ten minutes of software streaming do not count
as an AMD BGRA pass. AMD YUV420P passed at 58.50 decoded fps with no dropped
frames, and the SDK decoded the captured 120-packet stream without errors.
Auto and BGRA remain opt-in because the required native BGRA gate did not
pass on both GPUs. Private campaign evidence is in
`EternalMonitor-Handoff/evidence/windows-colors-a0823cc/`.

### Give NVIDIA's encoders BGRA by default

NVIDIA's encoders take BGRA under Encoder input's new Automatic. With
YUV420P input, the Windows host copied every captured frame and converted it
with single-threaded swscale before NVENC. At an iPad Pro 12.9-inch's
2732x2048 Second screen that took about 10 ms of each 16.7 ms frame on the
development Mac, and about 9% of captured frames never reached the encoder
on the reference PC. With BGRA, NVENC converts on the graphics card. NVIDIA
BGRA already passed the 2026-09-23 comparison above. AMD, Quick Sync and x264
keep YUV420P (NV12 on Quick Sync), because AMD's encoder takes no BGRA in the
pinned SDK. A BGRA open that fails opens YUV420P at once. YUV420, Auto and
BGRA stay available, and a picked one wins.

Automatic applies to fresh settings and to a pick. Every earlier version saved
yuv420 whether or not anyone picked it, so a saved yuv420 can't tell a
default from a choice made to fix wrong colours. Working PCs keep today's
behaviour, so settings from an earlier version keep the input they name, and
Troubleshooting says Automatic is faster on NVIDIA. Automatic is saved as
`yuv420` with `encoder_input_automatic`. After a downgrade, 0.3.2 and 0.3.3
ignore the marker and stream their default YUV420, instead of resetting every
setting or reading Auto, which gives BGRA to any encoder that advertises it,
Quick Sync HEVC included, with no fallback. Their save drops the marker, so
the PC stays on YUV420 after the next upgrade. A picked Auto is saved as plain
`auto`.

### Gate streaming FPS on reference hardware, not hosted VMs

GitHub's free three-vCPU macOS VM cannot run the software x264/x265 encoder and
the simulator's software decoder at 55 FPS together. In retained runs the host
itself encoded 33-52 FPS there while the app decoded every frame it received,
and only about one hosted streaming job in six passed. Hosted CI therefore
records simulator FPS but still fails on missing frames, drops, repairs, pixels,
resolution, link and audio checks. The 55 FPS gate is enforced by the full local
matrix and the 30-minute soak on the Apple silicon development Mac, and each
phase PR records those results.

### Archive without credentials, upload only with signing configured

The TestFlight job always compiles an unsigned Release archive for PRs and missing
secrets. Signed runs use a team API key and an optional temporary distribution
keychain. Build numbers increase with workflow runs; tags must match the marketing
version. External-group setup, Beta App Review and the public link remain manual
App Store Connect steps. A dry archive is not an installable TestFlight build.

## v0.3.4 decisions

### Hold a silent client's session, and say goodbye when the host ends it

A Wi-Fi uplink can stall for seconds while the downlink still works: the iPad
keeps decoding, but the PC hears nothing from it. Ending the session 3 s into
such a silence cut the picture of an iPad that was fine, and because the host
said nothing, the iPad only reconnected once its own check gave up, about 8 s
later.

After 3 s of silence (`LIVENESS_TIMEOUT`), a client that had a picture now
keeps its session and its stream: video, audio and heartbeats go on. Its held
keys, mouse buttons and pen are released then, and another iPad may take the
slot, as when the session ended. Anything from the client before 10 s
(`HOLD_LIMIT`) carries the session on, with one IDR under the usual keyframe
limit. At 10 s, or when another iPad takes the slot, the session ends with
`end=liveness` and the host sends `BYE(error)`. Late packets of that session get
it again, at most once a second for a minute. Every 0.3.x iPad reconnects at
once on `error`, and ignores a BYE for a session id that isn't its own.

- HELLO_ACK still advertises 3000 ms. Every iPad's own check of the PC runs on
  it, so a larger value would slow down noticing a PC that is really gone.
- A client that never counted a frame still ends at 3 s, so startup failures
  keep their `no_video` diagnostics.
- The second screen counts a held session as gone, so the virtual display still
  goes 13 s after the iPad's last packet.
- The stream goes on during the hold rather than pausing, because a pause would
  freeze an iPad whose downlink is fine. For an iPad that is really gone, that
  costs up to 7 s of video sent to nowhere.
- Input that waited in a stalled uplink is dropped rather than landing seconds
  late, perhaps in another window. Every 0.3.x iPad stamps input and pings with
  one monotonic clock (`client_time_us`, `t1_us`). The session keeps the
  smallest difference between host time and that stamp: the clocks' offset plus
  the quickest trip, allowed to rise 1 ms a second so a slow iPad clock never
  looks late. Input over 1 s (`INPUT_LATE`) past it is late. The relay drops it,
  except a release of a key, button or Pencil contact the PC still holds, which
  lands where the PC last saw it. A dropped press also drops its release, and a
  Pencil stroke whose start was dropped is dropped to its end. Unstamped input
  is never late.
- Logs: `Client silent — holding the session` (WARN), `Client heard again —
  session kept` (INFO, with `silent_ms`, `held_ms` and `heard`), and `Dropped
  input that arrived late` (INFO, `late_input` and `max_late_ms`, a second after
  a burst of late input ends). The expiry WARN adds `silent_ms`, `held_ms`,
  `last_heard` and the session's `late_input`. The `session_summary` line is
  unchanged.
- With auto-reconnect off, an iPad whose session ends this way says the PC
  ended the session, and its own summary says `end=goodbye`.

Rejected: a longer liveness timeout, because held input and the device slot
would wait for it too, and pausing the stream during the hold.

## Deferred

- Physical iPad and full reference-PC campaign results: tracked in the hardware runbook.
- FEC, encryption, zero-copy GPU capture and dirty-rectangle encoding.
- Native macOS screen capture via ScreenCaptureKit; macOS currently supplies synthetic capture.
- A first-party signed display driver.
- Public App Store distribution; testers use TestFlight or source builds.

## Fork decisions

EternalMonitor4CSP（fork）固有の設計判断。本家の判断ではない。

### 2026-12-16 指のジェスチャーは Windows のタッチとして送る（方式A）。やり直しだけキーで送る

- 指のジェスチャーは、iPad の指の位置を Windows のタッチ入力（`CreateSyntheticPointerDevice(PT_TOUCH)`）として PC に送り、移動・拡大縮小・回転・2本指タップの取り消しは、PC 版クリスタのタッチジェスチャー機能に任せる。
- やり直し（3本指タップ）だけは、iPad 側で判定して Ctrl+Y を送る。
- 試作（`fork/probes/csp-gesture-probe/`）で、クリスタの画面を全フレーム数値で測って比べた（結果は同フォルダの README）。
  - 方式A では、移動・ピンチ・回転・2本指タップの取り消しが、クリスタの初期設定のまま動いた。1本指のドラッグも、環境設定の「シングルスワイプ」が「指とペンで異なるツールを使用」なので描画されない。合成したペンと合成したタッチを交互に使っても問題なかった。
  - 方式B（ショートカットとマウスのドラッグ）は、移動と回転はできたが、拡大（Ctrl+Space＋ドラッグ）は 240px のドラッグで 25%→1374% と急すぎて、ピンチの代わりにならなかった。
  - 3本指タップは、クリスタ側で「やり直し」が割り当て済みでも届かなかった。Windows 11 の「3本指と4本指のタッチ ジェスチャ」（[設定] → [Bluetooth とデバイス] → [タッチ]、初期値オン）がオンの間は、3本指・4本指の操作をアプリが受け取れないため。オーナーはこの Windows 標準の3本指ジェスチャーを使うことがあり、利用者に設定の変更を求めたくないので、やり直しは Ctrl+Y で送る。
- 方式A で残る課題と、本実装での対策：
  - 2本の指が同じフレームで置かれると、動き始めの数フレームでキャンバスの形が崩れる。iPad 側で、同時に置かれた指を時間差で送る（16ms では少し残り、80ms では消えた）。
  - クリスタは2本目の指が来てから約 150〜200ms、ジェスチャーを判定するあいだキャンバスを動かさず、判定後にそのあいだの動きを1フレームで反映する（移動で約 70〜80px の飛び）。判定中は指を置いた位置のまま送り、判定後に実際の指の位置まで数フレームかけて近づける（試作の `--ease 200,150` で飛びが数フレームに分かれた）。指を離すときにも残りを少しずつ送る。
  - 時間差・待ち時間・追いつく時間は、実機の指で調整できるようホスト側の設定にする。

Rejected: 方式B を全面的に使うこと（拡大縮小を滑らかに再現できず、ジェスチャー判定をすべて自前で作る工数もかかるため）。3本指タップを Windows のタッチとして送ること（Windows の設定の変更を利用者に求めることになるため）。

### 2026-12-16 1本指は初期値では PC に送らない

- 指が1本だけ置かれている間は PC に何も送らず、2本目の指が来てからタッチとして送る。ホストの設定で「1本指も送る」に切り替えられるようにする。
- 送る場合の1本指の意味（キャンバス移動、長押しでスポイトなど）はクリスタの設定に任せ、ホスト側では長押しなどを判定しない。PC 版クリスタは初期設定で、1本指ドラッグがキャンバス移動、0.6〜0.75 秒の長押しがスポイトになる（`fork/probes/csp-gesture-probe/README.md`）。
- ペンのホバー中・接触中に置かれた指は、ペンが離れたあとも、その指を一度離すまで送らない。
- 理由：初期値で1本指を送ると、小さく読まれた手のひらでキャンバスが動いたりスポイトが働いたりする。2本指のジェスチャーだけなら、そのおそれが小さい。

Rejected: 1本指の長押しスポイトをホスト側で判定すること（クリスタに同じ機能があり、設定もクリスタ側でできるため）。描画中に別の指でタップしてその線を取り消すこと（ペンの使用中に置かれた指を無視する方針と相反し、手のひらの誤判定で線が消えるおそれがあるため。取り消しは2本指タップで行う）。

### 2026-12-16 指の判定はホストで行い、タップはホストがキーで送る

- iPad は「ペンで描画」がオンで、ホストが `HOSTCAP_FINGERS`（`1 << 15`）を示したときだけ、指を生データのまま送る（入力種別 7。30 バイトの input_ver 1 の形のまま、`keycode` に接触の ID、`pressure_x1000` に接触半径を 0.1pt 単位で、`scroll_dx` に半径の誤差を入れる）。手のひらの判定、モード、ペンが近いときの無視、指の時間差、追いつく処理、タップの判定は、すべてホストの `host/src/input/fingers.rs` で行う。
- 理由：Windows では Swift をビルドもテストもできないが、Rust なら時計を注入した状態機械を cargo test で確かめられる。閾値や時間も、iPad アプリを作り直さずにホストの設定画面で変えられる。iPad 側の変更は、指を番号付けして送るだけに抑えた。
- capability bit は、本家が下から順に使うのと衝突しないよう、最上位の bit にした。本家へ提案するときは本家と番号を相談する。
- 指は、どれかが一定以上（初期値 24px）動くか、タップの時間（初期値 250ms）を超えて置かれたときに初めて Windows に送る。それより前に離れれば、2本指なら Ctrl+Z、3本指なら Ctrl+Y をホストが送る（割り当てはホストで変更できる）。
  - 前の判断（2本指タップの取り消しはクリスタのタッチ機能に任せる）から変えた。タップの指をクリスタに届けないことで、タップとジェスチャーをはっきり分けられる。2本指タップの途中で3本目が来たときに、取り消しとやり直しが両方起きることもない。
- 仕様にあったモード「なし」（指をマウスとして使う）はホストに作らない。iPad の「ペンで描画」をオフにすれば、本家どおり指がマウスになるため。モードは「キャンバス」「ホバー」「ペンのみ」の3つ。

Rejected: iPad 側で判定すること（Windows では Swift を試せず、閾値の調整のたびに Actions のビルドが要るため）。2本指タップをクリスタのタッチ機能に任せること（上記の理由）。

### 2026-12-16 ペンのあと、マウスは最初に動いたときに元の位置へ戻す（フェーズ1.5）

- 拡張画面で iPad のペンを使うと、Windows のカーソル（ペンとマウスで共有）が iPad の画面に残る。手元のマウスをメインモニターまで引き戻す手間がかかる。オーナーは iPad 画面上をマウスで操作することもある。
- ペンが触れるか近づいた瞬間のマウス位置をホストが覚える。ペンのあと、実物のマウス（マウスフックで注入の印がない入力）が最初に動いたときだけ、カーソルをその位置へ戻す。ホストの設定でオン・オフでき、初期値はオン。
- 戻すときは、その最初のマウスの動き自体は捨てる（通すと iPad 側の位置から動いてしまう）。ペンを浮かせて次の画へ移るあいだに覚え直さないよう、マウスが動くまでは最初に覚えた位置を保つ。ペンが近いあいだにマウスを動かしたら、手がマウスを選んだとみなして何も戻さない。実物のマウスは、注入の印（`LLMHF_INJECTED`）もペン・タッチ由来の印（`MI_WP_SIGNATURE`）もない動きとする。

- 戻し方（2026-12-17 の実機確認とプローブ `fork/probes/csp-gesture-probe/src/bin/cursor_clamp.rs`）：`SetCursorPos` で1回置き直すと、オーナーが使う LittleBigMouse（モニター間のカーソル移動を補正するツール）が、次のマウス移動を「モニターの境目を越えた」と取り違え、途中のモニターの端でカーソルを止めた（x が 4480 に張り付く）。LittleBigMouse を止めると `SetCursorPos` で戻った。絶対座標のマウス移動（`SendInput`）を、着くまで繰り返すと、LittleBigMouse を動かしたままでも戻った。
- ただし実機では、戻り先へまっすぐ引いた線がどの画面も通らない区間を含むと、LittleBigMouse がそこで止めた（Windows の配置で iPad が Dell の上にあるとき、iPad から Dell の右の HGC へ戻すと iPad の右下の角で止まる。オーナーの仮説、2026-12-17）。ホストは、隣り合うモニターを順にたどって戻す。今いるモニターから戻し先のモニターまで、境目を越える回数が最も少ない道順を Windows の配置から求め、次のモニターと接している辺の中央を少し越えた点へ動かす（長方形の中から自分の辺の上の点への線は、そのモニターの外に出ない）。毎回、実際にカーソルが着いた位置から次を決める。最大8回、15ms おき。戻している約 15〜120ms のあいだの手元のマウスの動きは捨てる。
- 前提：Windows の配置と LittleBigMouse の配置がそろっていること（オーナーは Windows の配置を LittleBigMouse に合わせた。ホストは仮想ディスプレイの位置を変えず、Windows が組み合わせごとに配置を覚えるので、再接続しても保たれた）。

Rejected（戻し方）：LittleBigMouse を戻すあいだだけ止めること（外から止める公式の手段がなく、ほかのアプリを操作することになる）。LittleBigMouse の設定ファイルを読んで道順を決めること（内部の形式に依存する）。行けるところまでで止めること（完了条件を満たさない）。

Rejected: iPad の映像にカーソルを描かないこと（見た目だけで、引き戻す手間が残る）。カーソルをメインモニターに閉じ込めること（ClipCursor。iPad 側をマウスで操作できなくなり、他のアプリにも解除される）。ペンが離れたらすぐ戻すこと（ペンを少し浮かせただけでカーソルが飛ぶ）。

### 2026-12-16 ペンのダブルタップでの消しゴム切り替えは、E の押しっぱなしで行う（フェーズ1.6）

- PC 版クリスタには「直前のツールに戻る」コマンドがない（ショートカットキー設定のメインメニュー・オプション・ツールを確認）。代わりに、ツールのショートカットを押している間だけそのツールになり、離すと元に戻る機能を使う。ホストは1回目のダブルタップで E を押したままにし、2回目で離す。
- 測定（`fork/probes/csp-gesture-probe/README.md`）：押していた時間が 0.6 秒以上なら離したときに元のツールへ戻り、0.5 秒以下だと消しゴムのまま残る。押したままでも Ctrl+Z は効く。ホストは押してから 1 秒たつまで離さない。接続が切れたとき・終了するときは必ず離す。
- ダブルタップとスクイーズの割り当てはホストの設定で変えられる。初期値は、iPadOS とクリスタ iPad 版に合わせて、ダブルタップ＝消しゴムとの切り替え、スクイーズ＝クイックアクセスのポップアップ。

Rejected: E と戻り先のツールのキーを交互に送ること（戻り先が設定した1つのツールに固定され、筆などから切り替えたときに元へ戻れない）。

### 2026-12-16 指のタップのキーは、指の下のウィンドウを前面にしてから送る

- ホストが2本指・3本指タップで送る Ctrl+Z / Ctrl+Y は、Windows で前面のウィンドウに届く。実機確認で、メインモニターのブラウザをクリックした直後に iPad で2本指タップすると、ブラウザで取り消しが起きた。
- ホストはタップの指の位置にあるウィンドウ（フローティングのパレットなら持ち主のメインウィンドウ）を調べ、前面でなければ前面にしてから送る。Windows が前面にするのを拒んだら送らない。指の下がデスクトップやタスクバーなら送らない（Explorer でファイル操作が取り消されるのを避ける）。
- 理由：タップしたのは iPad 上のクリスタなので、その意図どおりに届けるのが自然。前面にできないときに送らないのは、別のアプリで取り消しが起きるより、何も起きないほうが害が小さいため。

Rejected: 前面のウィンドウがクリスタのときだけ送ること（プロセス名で判定すると、ほかのお絵描きアプリで使えなくなる）。前面が違えば常に送らないこと（メインモニターを触るたびに、ペンで一度クリスタを触り直す手間が増える）。

### 2026-12-16 ペンの入りは、iPadOS が測った筆圧が届くまで待ってから送る

- 測定（`ETERNAL4CSP_MEASURE=1` のホストのログ、49画）で、どの画も筆圧 67（0〜1000）の同じ値で始まり、最初の 12〜30ms 続いた。iPadOS はペンが触れた直後の筆圧を推定値で渡し、測った値をあとから `touchesEstimatedPropertiesUpdated` で届けるが、本家はこれを受け取らず推定値のまま送っていた。そっと入った線ほど、描き始めに 67 のこぶができる。
- iPad アプリ（`PencilForceHold`）が、筆圧が推定値のサンプルを手元に置き、測った値が届いたらその値で送る。後ろのサンプル・ペンを離した知らせ・ホバーも順番を守って待つ。50ms たっても届かなければ推定値のまま送る。
- 理由：Windows は一度描いた線を取り消せないので、あとから直せない。オーナーは遅れより入りの忠実さを選んだ（描き始めの最大 50ms、測定ではおよそ 30ms 遅れる）。

Rejected: 推定値のあいだは弱い筆圧で送ること（遅れは増えないが、最初から強く押した線の頭が細くなる）。

### 2026-12-17 本家へ出す機能は、ホストで試作して挙動を固め、Swift へは移すだけにする

- 本家は、指のジェスチャーの判定を iPad 側に置き、ホストは届いた入力を Windows へ送るだけ、という分担を取っている（この文書の「Normalized coordinates on the wire, a pure gesture machine on the client, `SendInput` on the host」）。fork の方式A は判定をホストで行っているので、そのままでは本家の設計と逆向きになる。
- 一方、この機械では iOS アプリをビルドできず、Swift の変更は Actions のビルドと実機確認の往復が要るので、開発費が高い。オーナーはこの機能を本家に取り入れてほしいと考えている。
- 決めたこと：
  - 試作と閾値の調整はホスト（Rust）で行う。手戻りで高くつくのは「探る」部分なので、そこを速い側で済ませる。
  - 挙動を、入力の列と期待する出力の組（言語に依存しない形、例：JSON）で固定する。Rust と Swift の両方のテストが同じ組を読み、移植が正しいことを機械的に確かめられるようにする。
  - Swift 側の判定は UIKit に依存しない純粋なロジックとして書き、Windows 用の Swift ツールチェーンでビルドとテストができるようにする（できるかはフェーズ1.6 の前に確かめる）。Actions と実機が要るのは UIKit とつなぐ薄い部分だけにする。
  - Swift へ移す前に、本家に issue で方針を相談する。断られたら fork はホストの実装のまま使う。
  - これから作る機能（フェーズ1.6・1.7）は、最初から本家の分担（iPad が受け取って判定し、ホストが実行する）に合わせて設計する。
  - 本家へ出せそうな変更は、fork 固有の変更と混ぜずに単独の commit にする。
- 設定の置き場所（本家流なら iPad アプリの設定画面になりそうで、CLAUDE.md 5.3 の「切り替えはホスト側」と食い違う）は、本家へ出すときに決める。

Rejected: 最初から Swift で作ること（試行錯誤のたびに Actions のビルドが要り、遅すぎる）。ホストだけで作り、本家へは出さないこと（オーナーは本家への提案を望んでいる）。

### 2026-12-19 UIKit に依存しない Swift は、この機械でビルドとテストができる

- 確かめた結果：Windows 用 Swift 6.4.4（winget の `Swift.Toolchain`）で、本家の `ios/EternalMonitor/Input/` の純粋なロジック（`PencilForceHold`・`FingerRelay`・`PencilRelay`・`TouchRelay`・`KeyboardRelay`・`PointerRelay`）と `Network/WireProtocol.swift` を、本家のファイルを変えずにビルドでき、本家の XCTest 4本（33件）がすべて通った。
- やり方（`fork/scripts/check-swift.ps1` がまとめて行う）：ファイルを SwiftPM のパッケージにコピーし、Windows にない `CoreGraphics` の代わりに、同じ名前で `@_exported import Foundation` だけを持つ代用モジュールを置く（Windows の Foundation が `CGFloat`・`CGPoint` などを持つ）。VS BuildTools の開発者シェルと環境変数 `SDKROOT` が要る。`swift build` / `swift test` は `--build-system native` を付ける（既定のビルドシステムは C ヘッダー `stdlib.h` を見つけられず失敗する）。
- 決めたこと：フェーズ1.6 の iPad 側の判定（ダブルタップ・スクイーズを何として送るかなど）は、`UIPencilInteraction` から受け取る薄い部分と、UIKit に依存しない状態機械に分け、状態機械はこの機械でテストしてから Actions に送る。
- 限界：UIKit を使うテスト（`PencilRelayTests` の `UITouch` を使う部分、`KeyboardCollapseTests`）や、UIKit とつなぐ部分は、今までどおり Actions と実機でしか確かめられない。

Rejected: 本家のファイルに `#if canImport(CoreGraphics)` を足すこと（本家のファイルを fork の都合で変えたくない。代用モジュールで足りる）。

### 2026-12-19 Apple Pencil のダブルタップ・スクイーズはホストでキーに変える（バレルロールは送らない）
- 分担：iPad は `UIPencilInteraction` で受けた操作の種類とペンの位置だけを送り（入力の種類 8、`keycode` 1＝ダブルタップ・2＝スクイーズ、`buttons` の bit 0 が立てば `x_norm`/`y_norm` がペンの位置）、何をするかはホストの設定で決める。iPad に UI を足さずに割り当てを変えられ、本家の「判断はホスト」という分担にも合う。ホストは `HOSTCAP_PENCIL_ACTIONS`（1<<14）で受け取れることを示す。
- スクイーズは握り終わりで1回だけ送る（握っている間に送るとキーが繰り返し押される）。iPadOS の設定でオフにされた操作は送らない。
- ツールの切り替え（消しゴム・スポイト・手のひら）は、キーを次の同じ操作まで押したままにする。クリスタは押している間だけツールを替え、離すと元に戻すため。0.5 秒以下で離すと替えたツールのまま残るので、押してから 1 秒（`MIN_HOLD`）たつまでは離さない。別の切り替えが来たら前のキーはすぐ離す（2つ同時に押さない）。接続が切れたときは、ほかの押したままのキーと一緒に離す。
- クイックアクセスは PC 版クリスタに初期のキーがないので、初期値は空いている Ctrl+Shift+Q とし、オーナーがクリスタで同じキーを割り当てる。ポップアップはカーソルの位置に開くので、ペンが浮いていないときは先にカーソルをペンの位置へ動かす。
- バレルロール：送らない（2026-12-20 に変更）。最初は input_ver 3（`roll_deg_x10`）として送り、ホストが Windows のペン入力の回転（`PEN_MASK_ROTATION`）に入れる形で実装した。しかし iPad Air（M3）と Apple Pencil Pro では、このアプリが受け取る `rollAngle` が常に 0 だった（2026-12-20、調査用ビルドで、タッチ・まとめられたタッチ・あとから届く測定値・ホバーのすべてを記録して確認。同じ iPad のメモアプリでは回転が効いた）。そのうえ PC 版クリスタでは、ブラシ先端の「向き」の影響元を「ペンの傾き」にすると、傾けた方向で先端の向きが変わり、オーナーが狙っていた描き味になった（`pen-tilt` の測定で、傾けた方向 0°・45°・90° の太さが 40・28・8px）。傾きは本家がすでに送っている（input_ver 2）ので、確かめられないコードを残さないよう、回転の 3 つの commit を取り消した。
- 名前：コードの名前は汎用（`pencil_actions`、`PencilAction::Eraser` など）にし、クリスタ専用の決め打ち（E・I・Space、Ctrl+Shift+Q）は設定の初期値にだけ置く（2026-12-17「本家へ出す機能は…」に従う）。

Rejected: バレルロールを送ること（上記。この機種では 0 しか届かず、傾きで代わりになる）。iPad 側で割り当てを決めること（iPad に設定の UI が要る。5.3 に反する）。スクイーズを握り始めで送ること（握り始めで送ると、握り続ける間の phase ごとに扱いを決める必要があり、1回の操作として扱うには握り終わりが単純）。


### 2026-12-20 開いているウィンドウを iPad の画面へ移す操作は、iPad が一覧を取り寄せてホストが移す（フェーズ1.7）
- 分担：iPad は操作パネルのボタン（`macwindow.on.rectangle`）でシートを開くたびに一覧を取り寄せ、選ばれた番号を送るだけにする。どのウィンドウを並べ、どう移すかはホスト（`host/src/window_move.rs`）が決める。ホストは `HOSTCAP_WINDOWS`（1<<13）で受け取れることを示す。対象のアプリは決め打ちにしない（2026-12-17 にオーナーと決定）。
- 通信：iPad → ホストは入力の種類 9（`keycode` 1＝一覧・2＝移す、`x_norm`＝iPad が決める一覧の番号、`y_norm`＝選んだ番号）。ホスト → iPad は新しいパケット種別 `WindowList`（0x60。本家が次に使う番号から離した）で、ウィンドウ1つを1データグラムにする（アプリ名 64 バイト・タイトル 160 バイトまで、64 個まで）。移した結果（移した・閉じられていた・管理者権限で動いている・失敗・画面がない）も同じ種別で返す。
- 取りこぼし：一覧の番号ごとにホストが一覧を覚え、同じ番号でもう一度頼まれたら同じ一覧を送り直す。iPad は 0.5 秒ごとに頼み直し、4 回頼んでもそろわなければあきらめる（移す操作も同じ）。番号が変わらないので、取り直しの途中で並びがずれて別のウィンドウを移すことがない。HWND は iPad に送らない（番号だけで指せる）。
- 並べるウィンドウ：表示中・クローク（別の仮想デスクトップなど）でない・ツールウィンドウでない・タイトルがある・一辺 40px 以上のもの。持ち主のあるウィンドウ（ダイアログ）も並べるが、iPad の画面にないものだけを、一覧の上の「この画面にないダイアログ」の節に分けて出す（下の自動で移す仕組みが効かなかったときの逃げ道）。ないときは節ごと出さないので、普段はアプリだけの一覧になる。上に置くのは、見えない場所のモーダルダイアログが本体の操作を止めるため。タブ分けは採らない（ほとんどの時間空のタブになり、普段使う一覧への手間が増える。オーナーと決定）。クリスタが持つ 1×1 の補助ウィンドウは大きさで外れる。タイトルはウィンドウに問い合わせない `InternalGetWindowText` で読む（応答しないアプリで止まらない）。
- ダイアログは自動でついてくる：クリスタ本体を別のモニターへ移しても、新規作成と環境設定のダイアログは家のモニター側に開いた（2026-12-20、この機械で本体を移してから開き、出た場所をスクリプトで記録。環境設定は前の位置を覚え、新規作成は覚えない。Windows 標準の「開く」だけは本体についてきた）。さらにクリスタは、表示した 0.2 秒ほどあとにダイアログを別のモニターへ動かし直すことがあった。そこでホストは、iPad から移したアプリ（プロセス）を覚えておき、そのアプリのダイアログが新しく表示され、本体が iPad の画面にあるのにダイアログが別のモニターにあれば、iPad の画面の中央へ移す（`SetWinEventHook` の `EVENT_OBJECT_SHOW`）。表示後 0.15・0.4・1 秒にも見直す。同じ測り方で、新規作成と環境設定の両方が iPad 側（測定ではほかのモニター）に移り、そのまま残ることを確かめた。iPad から移していないアプリは触らないので、家で PC の前にいるときの動きは変わらない。本体を移すときに、その時点で開いているダイアログを一緒に動かす案は採らない（ダイアログは本体を移したあとで新しく作られるので効かない）。
- 移し方：最大化・最小化していたら元に戻し、拡張画面の作業領域の中央へ（大きければ縮めて）`SetWindowPos` で動かし、最大化していたものは最大化し直す。`SetWindowPlacement` の作業領域座標を使わずに済む。応答しないウィンドウ（`IsHungAppWindow`）は動かさない。移したかどうかは呼び出しの戻り値でなく、そのあとウィンドウがどのモニターにあるかで判定する。移せず、相手が管理者権限で動いていてホストがそうでなければ「管理者権限」と返す。
- ウィンドウの操作は応答しないアプリで待たされることがあるので、ホストの通信ループではなく専用のスレッドで行う。
- ログ：タイトルは文書名を含むので書かない（CLAUDE.md 5.2 の考え方）。移した結果だけを書く。
- 表示：一覧と結果はシートの中だけに出す。常時表示の UI は足さない（操作パネルへの追加はオーナー承認済み、CLAUDE.md 5.3）。文言は英語と日本語だけ足した（ほかの言語は英語で出る。本家へ出すときに足す）。

Rejected: すべてのアプリのダイアログを自動で移す（家で PC を使う人が置いた場所を勝手に変える）。PowerToys の起動時の配置（新しく開くウィンドウにしか効かず、入れていない人もいる）。iPad に HWND を送ってそのまま指させる（番号が再利用されると別のウィンドウを動かしうる。一覧の番号とプロセス ID で確かめる方が安全）。一覧をまとめて1つのデータを分割して送る（どこが欠けたか分からず、まとめて送り直すことになる。1データグラム1ウィンドウなら、どれが届いたかが分かる）。

### 2026-12-20 iPad の設定シートから PC のアプリの設定画面を開く（フェーズ2の前、トレイに届かない件）
- 困りごと：拡張画面で iPad だけを見ていると、トレイ（PC の主モニターにしか出ない）に届かず、ホストの設定を変えられない。fork ではモードや閾値をホストで切り替えるので、本家の利用者より困る回数が多い。
- 決定（オーナーの依頼）：iPad の歯車のシートの左上に「PC のアプリの設定を開く」を置く。押すと、ホストが自分のウィンドウ（トレイに隠れていても）を拡張画面へ移して前面にする。成功したらシートを閉じる。前回開いていたページのまま出す。iPad に出た設定画面は、指がジェスチャー専用なのでペンで操作する（オーナー了承）。シートを開いたときだけ見えるので、常時表示の UI は増えない（CLAUDE.md 5.3）。
- 通信：フェーズ1.7 の入力の種類 9 に `keycode` 3（`WINDOW_ACTION_OPEN_HOST`）を足しただけで、新しいパケットは作らない。返事は 1.7 と同じ `Moved`（`x_norm` の番号、番号 0）。iPad は 0x8000 以上の番号を使い、1.7 の一覧の番号（1 から）と取り違えない。頼み直しは 1.7 と同じ（0.5 秒ごと、4 回まで）。もう一度頼まれても前面にし直すだけなので、取りこぼしても害がない。
- ホスト：自分のプロセスの、持ち主のない「EternalMonitor」という題のトップレベルウィンドウを探し（`single_instance` が二重起動のときに探すのと同じ手がかり）、1.7 の移し方で動かす。トレイは隠す前に最小化しているので元に戻すと表示されるが、それに頼らず、見えていなければ表示する。ダイアログを追いかける仕組み（1.7）の対象にはしない。
- 失敗の表示：シートの一番上に、失敗したときだけ理由を出す（画面がない／出せなかった／返事がない）。

Rejected: 本家へ issue だけ出して fork では待つ（スタートメニューから開き直せば届くため、本家には急がない要望になる。fork では回数が多く、その手間が重い）。iPad から PC のスタートメニューを開く（ウィンドウは前回の位置に出るので、結局移す手間が残る）。1.7 の「PC のウィンドウ」の一覧の一番上に固定で置く（オーナーが歯車のシートを選んだ。設定は歯車という思い込みに合う）。

### 2026-12-20 本家の更新は、ホストの「Update now」から fork の update.ps1 を走らせて取り込み、iPad アプリは AltStore のソースで配る（最終フェーズの前）
- 困りごと：本家が新しい版を出すたびに、Claude Code と会話して取り込み、ビルドし、.ipa を iPad へ送るのが手間。fork のホストで「Update now」を押しても、本家のダウンロードページが開くだけだった（Setup が置き換えるのは Program Files に入れた本家のコピーだけ。`updates.rs` の `installs_in_place`）。
- ホスト：fork のリリースビルド（`<repo>/target/release/`）で、そのリポジトリに `fork/scripts/update.ps1` があれば、「Update now」はこのスクリプトを別の窓で起動し、ホストは終了する（`host/src/fork_update.rs`、fork 専用）。スクリプトはホストの終了を待ち、案内された版のタグ（`v0.3.8` など。本家の版は本家の main にまだ入っていないことがある）を取り込み、点検とリリースビルドのあと、成功しても失敗してもホストを起動し直す（失敗しても前の exe が残る）。衝突や失敗は窓に理由を残して止まり、そのときだけ Claude Code を呼ぶ。デバッグビルドとテストでは本家の動きのまま（本家の GUI テストが文言を確かめるため）。
- iPad：fork の .ipa はビルド設定 `ETERNAL_DISTRIBUTION=Sideload` で作り、本家の TestFlight の案内（接続画面の帯、設定の「更新」の節、バージョン違いのときの「Open TestFlight」）を出さない（`Distribution.sideload`）。押すと本家のアプリが入り、紛らわしいため（オーナーと決定）。
- iPad の配り方：`update.ps1` は、本家が `ios/` か `proto/` を変えたときだけ .ipa を作り、GitHub の Release（`ipa-<ビルド番号>`）に置き、固定の Release `altstore` の `source.json`（AltStore のソース）をその版に向ける。AltStore に一度このソースを登録すれば、AltStore の中で「更新」を押すだけで入る。ビルド番号は Actions の実行番号から作るので、毎回上がる。ソースとアプリの説明には、非公式の fork で本家の Sideband Studio とは関係ないことを書く（CLAUDE.md 5.1）。.ipa の横に LICENSE も置く。
- push まで自動で行う（オーナーと決定）。push の前に必ず `check-secrets.ps1` を通す。

Rejected: 本家のインストーラーで更新する（fork が上書きされず、本家のコピーだけが新しくなる）。iPad は今のまま .ipa を手で送る（毎回 .ipa を送って AltStore の「＋」から入れるのが手間。オーナーが AltStore のソースを選んだ）。TestFlight の案内を fork でも残す（押すと本家のアプリが入る）。
