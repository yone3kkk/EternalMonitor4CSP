# Fork Phase 2 Long-Session Review

Scope reviewed: fork-added code across `host/src/input/`, `host/src/window_move/`, `host/src/transport/mod.rs`, `host/src/gui/page_fingers.rs`, `host/src/settings.rs`, `proto/src/v2/control.rs`, `proto/testdata/v2_vectors.txt`, and `ios/EternalMonitor/` (`Input/`, `Core/`, `App/`, `Network/`), focusing on issues that surface over 2–3 hour drawing sessions.

## Findings

### 1. 100% CPU busy-spin on `input-inject` during finger gesture ease-wait, slow catch-up, and single-finger taps
- **Severity**: high
- **Location**: `host/src/input/fingers.rs:334-343`, `host/src/input/fingers.rs:555-560`, `host/src/input/injector.rs:519-525`, `host/src/input/injector.rs:581-594`
- **How it breaks**:
  1. When a two-finger gesture starts, `FingerMachine` enters `Stage::Gesture` with `ease_from = Some(t0)` and `last_frame = Some(t0)`.
  2. `FingerMachine::due()` (line 339) sets `moving = self.catching_up(last) || self.fingers.iter().any(|f| f.lifted)`. Because `self.share(t0) == 0.0 < 1.0`, `catching_up` is `true`, so `due()` returns `Some(t0 + 8ms)`.
  3. At `t0 + 8ms`, `injector::run` wakes (`due <= now` -> `Next::Due`) and calls `sink.keep_alive()` -> `fingers.tick(now)` -> `fingers.gesture(now)`.
  4. Inside `gesture(now)`, `now` is still within `ease_wait_ms` (default 200 ms, up to 400 ms), so `share(now) == 0.0`, `lerp` produces the unchanged anchor (`changed == false`), and `now < last + 50ms` (`refresh == false`). Consequently, `self.last_frame` is **not** updated (line 558).
  5. On the next iteration of `injector::run`, `sink.spaced_until()` returns the exact same `t0 + 8ms <= now`, so `run` immediately loops back to `Next::Due` with zero sleep—spinning a full CPU core and acquiring `shared.state.lock()` three times per iteration (contending with the transport loop queuing input) for 42 ms out of every 50 ms throughout `ease_wait_ms`, during any slow/stationary interval of `ease_ramp_ms` where `lerp` rounds to the same pixel, and during the 8–16 ms window of every single-finger tap (`MIN_CONTACT = 16ms`).
- **Suggested fix**: Compute `due()` from the actual next state transition (e.g., `ease_from + ease_wait_ms` while waiting, `sent.since + MIN_CONTACT` for lifted contacts, `last_frame + KEEPALIVE` when stationary) or track a `last_tick: Option<Instant>` updated on every `tick(now)` so `due()` always advances past `now`.

### 2. Lost finger release packet leaves Windows touch contacts stuck down indefinitely (or leaves a ghost finger in `Pending`)
- **Severity**: high
- **Location**: `host/src/input/fingers.rs:180-185`, `host/src/input/fingers.rs:334-343`, `host/src/input/fingers.rs:379-384`, `host/src/input/fingers.rs:459-462`, `host/src/input/fingers.rs:555-560`
- **How it breaks**:
  - Over Wi-Fi, each finger `Ended`/`Cancelled` edge is sent twice. If a short Wi-Fi burst drops both copies:
    - **In `Stage::Gesture`**: `FingerMachine` has no contact inactivity timeout. `due()` keeps scheduling `KEEPALIVE` every 50 ms and `gesture()` keeps refreshing the contact in Windows forever. With `single_finger == false` (default), `land()` (line 380) pushes every new finger to `self.ignored` while `Stage::Gesture` is active, so all finger gestures stop working until the pen hovers/touches or the session disconnects. With `single_finger == true`, the stuck contact stays held down in Windows and turns the next single finger into an unintended two-finger pinch.
    - **In `Stage::Pending`**: If a single finger's `Ended` is lost while `single_finger == false`, `tap_possible` becomes `false` after `tap_ms`, but `down == 1` does not enter `Stage::Gesture` (line 459). The ghost finger stays in `self.fingers` indefinitely; the next single finger down starts a two-finger gesture anchored to the old ghost position (jumping the canvas), or a two-finger tap sees `most == 3` with `tap_possible == false` and is dropped.
- **Suggested fix**: Track `last_seen: Instant` per `Finger` (updated on `Began`/`Moved`) and expire/cancel contacts that have had no event for a bounded timeout (e.g., a few seconds), or have the iPad send a periodic active-contact sync while fingers are down.

### 3. Failed `InjectSyntheticPointerInput` on `Up`/`Cancel` strands a Windows touch contact with no recovery
- **Severity**: high
- **Location**: `host/src/input/windows_touch.rs:23-28`, `host/src/input/windows_touch.rs:64-114`
- **How it breaks**:
  1. Unlike `PenDevice` (`pen_contact.rs`/`pen_device.rs`), `TouchDevice` does not retry `ERROR_NOT_READY`, does not track which slots Windows accepted, and never destroys/recreates its `HSYNTHETICPOINTERDEVICE` on failure or `InputRelay::reset()`.
  2. If `InjectSyntheticPointerInput` fails on a `TouchEdge::Up` or `TouchEdge::Cancel` frame (e.g., `ERROR_NOT_READY` during display reconfiguration, UAC prompt/secure desktop, or an elevated window taking focus), `TouchDevice::inject` drops the error while `FingerMachine` removes the contact.
  3. Windows' synthetic touch device still holds that pointer slot down, so later `TouchEdge::Down` frames on the same slot (0 or 1) can be rejected as invalid state transitions. Because `refused_logged` is a one-shot boolean for the host's lifetime, all subsequent failures are silent.
- **Suggested fix**: Add bounded `ERROR_NOT_READY` retry, recreate the synthetic touch device on `InputRelay::reset()` or persistent refusal, and use `RefusalLog` (rate-limited logging) instead of a one-shot flag.

### 4. Synchronous `AttachThreadInput` + `SetForegroundWindow` on `input-inject` can freeze all input on a hung or busy app
- **Severity**: medium
- **Location**: `host/src/input/windows_inject.rs:304-319`, `host/src/input/mod.rs:348-363`, `host/src/input/mod.rs:950`, `host/src/input/mod.rs:1032`
- **How it breaks**:
  - Every two/three-finger tap (`focus_for_tap`) and every Pencil double-tap/squeeze that presses a key (`relay_pencil_action`) runs on the single `input-inject` thread and calls `activate_app_window(window)`.
  - `activate_app_window` calls `AttachThreadInput(ours, theirs, true)` and `SetForegroundWindow` without checking `IsHungAppWindow` on either the foreground window or the target window.
  - If the foreground app (or CSP while saving a large file) is hung or busy, `AttachThreadInput`/`SetForegroundWindow` synchronously blocks `input-inject`, freezing all Apple Pencil, mouse, keyboard, and touch input until the app responds (and causing queued events to exceed `INPUT_LATE` and be dropped).
- **Suggested fix**: Check `IsHungAppWindow` on both the foreground window and target window before attaching thread input or activating; skip activation if either is hung.

### 5. `CursorReturn::saved` survives disconnect/reconnect and hijacks the PC mouse after a session ends
- **Severity**: medium
- **Location**: `host/src/input/cursor_return.rs:42-47`, `host/src/input/cursor_return.rs:175-180`, `host/src/input/mod.rs:1084-1090`
- **How it breaks**:
  1. While drawing on the iPad, `cursor_return::STATE.saved` records the PC cursor position from before the pen came near.
  2. When the session disconnects (or the stream stops), `InputRelay::reset()` calls `cursor_return::pen(false)`, which sets `pen_near = false` but leaves `saved` populated.
  3. Because the global `WH_MOUSE_LL` hook stays installed for the host's lifetime, the user's next real mouse move—minutes or hours later, or after the virtual display was disabled and monitor coordinates changed—is intercepted and walks the cursor to the stale `saved` coordinate from the ended session. Likewise, reconnecting without touching the PC mouse carries the previous session's `saved` position into the new session.
- **Suggested fix**: Add `cursor_return::reset()` that clears both `saved = None` and `pen_near = false`, and call it from `InputRelay::reset()`.

### 6. `window_move::FOLLOWED` grows unboundedly and is vulnerable to Windows PID reuse
- **Severity**: medium
- **Location**: `host/src/window_move/mod.rs:95-113`, `host/src/window_move/mod.rs:181-183`
- **How it breaks**:
  - `FOLLOWED` is a process-global `Mutex<BTreeSet<u32>>` that inserts PIDs on every successful `WINDOW_ACTION_MOVE` and never removes them.
  - Over hours or days of the host running in the tray, exited PIDs accumulate without bound. When Windows recycles an exited PID for a new unrelated process whose owner window happens to be on the captured monitor (e.g., after switching to Mirror mode), `Follower` matches the recycled PID and moves that unrelated app's dialogs.
- **Suggested fix**: Key `FOLLOWED` by `(pid, process_creation_time)` (via `GetProcessTimes`) and prune exited processes periodically (e.g., on `WINDOW_ACTION_LIST` or session reset).

### 7. Synchronous `ShowWindow` and `SetWindowPos` can stall `window-move` and `window-follow` threads on busy/newly-hung windows
- **Severity**: medium
- **Location**: `host/src/window_move/windows.rs:139-175`, `host/src/window_move/windows.rs:184-199`, `host/src/window_move/windows.rs:528-534`
- **How it breaks**:
  - `WindowsDesktop::move_to()` and `follow_one()` guard against hung windows with `IsHungAppWindow`, which only returns `true` after 5 seconds of unresponsiveness.
  - A window that is busy for 1–4 seconds (or hangs right after the check) will block `ShowWindow`, `SetWindowPos` (called without `SWP_ASYNCWINDOWPOS`), and `activate_app_window` synchronously on the single `window-move` thread or `window-follow` thread.
  - While `window-move` is blocked, all subsequent window-list, window-move, and `WINDOW_ACTION_OPEN_HOST` requests queue up and time out as `.unanswered` on the iPad (the transport loop itself stays responsive).
- **Suggested fix**: Use `SWP_ASYNCWINDOWPOS` in `SetWindowPos` and `ShowWindowAsync` where synchronous completion is not required (especially in `follow_one`), and check `IsHungAppWindow` before `activate_app_window`.

### 8. Spawning an OS thread and acquiring mutexes inside `WH_MOUSE_LL` risks permanent hook removal
- **Severity**: medium
- **Location**: `host/src/input/cursor_return.rs:180`, `host/src/input/cursor_return.rs:256-282`
- **How it breaks**:
  - Inside the `WH_MOUSE_LL` callback `hook()`, every real mouse move locks `fingers::CURRENT` and `STATE`, and every cursor return calls `std::thread::Builder::new().spawn(...)`.
  - If mutex contention or OS thread creation under heavy drawing/encoding load exceeds Windows' `LowLevelHooksTimeout` (~300 ms), Windows silently uninstalls the hook for the remainder of the process. Because `HOOK` is a `std::sync::Once`, it is never reinstalled, silently breaking cursor return for the rest of the session.
- **Suggested fix**: Store `return_cursor_after_pen` in an `AtomicBool` and use a single persistent worker thread woken via a non-blocking channel/condvar instead of spawning a new OS thread inside `hook()`.

### 9. `FingerMachine::ignored` grows unboundedly within a session when ignored-contact releases are lost
- **Severity**: medium
- **Location**: `host/src/input/fingers.rs:183`, `host/src/input/fingers.rs:252`, `host/src/input/fingers.rs:276-280`, `host/src/input/fingers.rs:381`, `host/src/input/fingers.rs:412`, `host/src/input/fingers.rs:466`, `host/src/input/fingers.rs:578`
- **How it breaks**:
  - Every palm contact or finger landing while the pen hovers/draws is pushed into `ignored: Vec<u16>` and only removed when `Ended`/`Cancelled` for that ID arrives (or on `InputRelay::reset()`).
  - Over a 2–3 hour Wi-Fi session, any dropped `Ended`/`Cancelled` packet for a palm or pen-near finger leaks an entry in `self.ignored` for the rest of the session, linearly scanned on every finger event.
- **Suggested fix**: Bound `ignored` (e.g., a `VecDeque` capped at 32–64 recent IDs, or evict entries after a timeout) since at most a handful of physical contacts can exist simultaneously.

### 10. Single-slot deduplication in `window_move::Broker` lets reordered Wi-Fi duplicates run twice
- **Severity**: medium
- **Location**: `host/src/window_move/mod.rs:131`, `host/src/window_move/mod.rs:154-156`
- **How it breaks**:
  - Over Wi-Fi, `InputEventSequencer` sends every `KIND_WINDOW` (`phase == 0`) request twice with the same `event_id`.
  - `Broker` only remembers one `last_event: Option<u32>`. If two requests interleave (`10, 11, 10, 11`), `last_event` walks `10 -> 11 -> 10 -> 11` and executes the replayed copies (e.g., moving window A again after window B, or re-sending a full window list). `EventDeduper` (`host/src/input/mod.rs:263`) already solved this exact issue with an 8-slot ring.
- **Suggested fix**: Use `EventDeduper` (or an 8-entry recent `event_id` ring) in `Broker`.

### 11. Uncancelled `forceTimer` on iOS cancel/resize and unreset measurement state on host disconnect
- **Severity**: low
- **Location**: `ios/EternalMonitor/Input/TouchRelayView.swift:253-279`, `host/src/input/mod.rs:1076-1097`
- **How it breaks**:
  - `RelayTouchUIView.cancelInput()` and `pictureMoved()` call `forceHold.flush()` without cancelling `forceTimer`, leaving a pending timer callback scheduled up to 50 ms after cancel/disconnect (mostly benign since `release` on an empty queue is a no-op).
  - `InputRelay::reset()` does not reset `self.stroke_start` or `self.finger_sizes`. When `ETERNAL4CSP_MEASURE=1` is enabled and a session drops mid-stroke or mid-finger, the next session's first stroke is appended to the previous session's `StrokeStart` with bogus elapsed timestamps.
- **Suggested fix**: Cancel and nil `forceTimer` in `cancelInput()` and `pictureMoved()`; reset `self.stroke_start` and `self.finger_sizes` in `InputRelay::reset()`.

### 12. Minor `CONTRIBUTING.md` departures, missing tests, and per-gesture log noise
- **Severity**: low
- **Location**: `host/src/window_move/windows.rs:475, 488`, `host/src/input/mod.rs:1022, 1043`, `host/src/input/cursor_return.rs:236`, `host/src/settings.rs`, `ios/EternalMonitor/Network/ControlChannel.swift:468`
- **How it breaks**:
  - **Injected clock convention**: `window_move::windows::Follower` (`on_show`/`recheck_due`) and `InputRelay::relay_pencil_action` call `Instant::now()` directly instead of taking an injected clock, departing from `CONTRIBUTING.md` and leaving their timer behavior untested.
  - **Channel capability gate**: `ControlChannel.sendInputs` (`ControlChannel.swift:468`) gates `kind >= 4` (including fork kinds 7, 8, 9) on `hostCapKeyboard` rather than their own `hostCapFingers` / `hostCapPencilActions` / `hostCapWindows` bits (currently masked because the Windows host always sets `HOSTCAP_KEYBOARD` and UI views gate them separately).
  - **Missing tests**:
    - `host/src/input/fingers.rs`: no test verifying `due()` advances past `now` after `tick(now)` during `ease_wait_ms` (would have caught Finding 1).
    - `host/src/window_move/mod.rs`: no test for interleaved duplicate `event_id`s in `Broker` (would have caught Finding 10).
    - `host/src/settings.rs`: no test verifying malformed `fingers` or `pencil` JSON falls back to defaults without losing `auth_token_hex`.
    - `host/src/input/mod.rs`: no `InputRelay`-level test exercising `KIND_FINGER` / `KIND_PENCIL_ACTION` through `relay()` + `keep_pen_alive()` + `reset()`.
    - iOS unit test coverage for `FingerRelay`, `PencilForceHold`, `PencilActionRelay`, `WindowPicker`, and `HostWindowOpener`: **unverified** (test target files were not inspected).
  - **Session log volume**: `relay_pencil_action` (`input/mod.rs:1022`) and `cursor_return::walk` (`cursor_return.rs:236`) log at `info!` on every Pencil gesture and every pen-to-mouse return, adding hundreds to thousands of lines over a 2–3 hour session.
- **Suggested fix**: Add the missing unit tests, inject clocks into `Follower` recheck logic, gate kinds 7/8/9 on their own capability bits in `ControlChannel.sendInputs`, and downgrade routine per-gesture/per-return logs to `debug!`.

## Checked and fine

- **Secrets in logs**: Verified all fork logging in `host/src/window_move/`, `host/src/input/`, `host/src/settings.rs`, and the iOS fork files. Window titles, pairing codes, and device names are never logged.
- **Wire protocol parity and golden vectors**: `proto/src/v2/control.rs`, `ios/EternalMonitor/Network/WireProtocol.swift`, and `proto/testdata/v2_vectors.txt` match byte-for-byte for `WindowList` (`0x60`), `KIND_FINGER` (7), `KIND_PENCIL_ACTION` (8), `KIND_WINDOW` (9), and capability bits (`HOSTCAP_FINGERS`, `HOSTCAP_PENCIL_ACTIONS`, `HOSTCAP_WINDOWS`).
- **Transport loop isolation**: `host/src/transport/mod.rs` offloads `KIND_WINDOW` requests to `window_move::Worker` without blocking the async loop, and `send_window_answer` checks `session_id` before sending each reply.
- **iOS retry timers and disconnect teardown**: `WindowPicker` and `HostWindowOpener` use monotonic `ControlChannel.clientNowUs()` (`CLOCK_UPTIME_RAW`), bound retries to `maxAsks = 4`, exit their `Task` loops when `waiting` becomes `false`, and are cancelled/reset in `ConnectionManager.disconnect()`. `ContentView` tears down `DisplayView` (and `WindowListSheet` / `TouchRelayView`) on disconnect.
- **`PencilForceHold` ordering and timeout**: Uses monotonic `CLOCK_UPTIME_RAW`, caps wait at 50 ms (`limitUs`), keeps `began`/`moved`/`ended`/`hover` strictly FIFO, and substitutes `lastPressure` on mid-stroke timeout.
- **Held Pencil tool keys on disconnect and settings change**: `InputRelay::reset()` calls `self.pencil.forget()` and `self.held.release()` (injecting `KeyUp` for held `E`/`I`/`Space`), and `sync_pencil_settings()` releases any held key no longer assigned to a gesture.
- **`FingerEdges` replay protection**: Bounded to `LIFTED_FINGERS = 32`, handles `u32` wraparound, and resets on `InputRelay::reset()`.
- **Non-blocking window enumeration**: `WindowsDesktop::windows()` uses `InternalGetWindowText` and kernel-side queries rather than `WM_GETTEXT`, so hung apps do not stall window listing.

## 確認結果（Claude Code、2026-12-20）
上の指摘は agy-neon が書いたもの。それぞれをコードで確かめた結果と、直すかどうかの見立て。

| # | 判定 | 見立て |
|---|---|---|
| 1 | 本当 | `due()` が `last_frame + 8ms` を返し続け、`gesture()` が変化なし・50ms 未満では `last_frame` を更新しないため、入力スレッドが待たずに回る（`pen_spaced_until` が `fingers.due()` を起床時刻に使う）。2本指の待ち（初期値 200ms）の間、50ms ごとに約 42ms。**直す** |
| 2 | 本当だが影響は小さめ | 指が離れた合図が2回とも落ちると残る。ただしペンが近づくと `cancel_all` で消えるので、描き始めれば直る。**直す（期限を付ける）** |
| 3 | 本当 | 指のタッチ注入にはやり直しがなく、断られたときのログもホストの起動中に1回だけ。**直す** |
| 4 | ありうる（未確認） | 前面のアプリが応答しないときだけ。`AttachThreadInput` の前に `IsHungAppWindow` を見るのは安いので、**ついでに直す** |
| 5 | 仕様どおり | 切断後のマウスの移動で描く前の位置へ戻るのは、1.5 の狙いどおり。直さない |
| 6 | 本当だが軽い | 増えるのは移したアプリ1つにつき1件。PID の再利用で別アプリのダイアログを動かすには、そのアプリの持ち主のウィンドウが iPad の画面にある必要がある。低 |
| 7 | 本当だが軽い | 固まるのは window-move のスレッドだけで、iPad 側は「返事がない」と出す。通信ループは止まらない。低 |
| 8 | 本当だが起きにくい | フックの中でスレッドを作るのは、ペンのあとマウスを戻すときに1回だけ。スレッドの優先度は最高。300ms を超えるおそれは小さい。低 |
| 9 | 本当だが軽い | 漏れるのは落ちた合図の分だけで、同じ ID の指が置かれると `Began` で消える。低 |
| 10 | 本当だが無害 | 2回送りは同じ送信で続けて出るので、入れ替わるのはネットワークが順番を変えたときだけ。もう一度実行しても、同じ一覧の再送か前面に出し直すだけ。直さない |
| 11 | 本当だが無害 | タイマーは空のキューに対して何もしない。測定の状態は `ETERNAL4CSP_MEASURE=1` のときだけ。低 |
| 12 | 本当 | `relay_pencil_action` と `cursor_return::walk` は、そのたびに info で出す。iPad の送信の能力の判定（`kind >= 4` をキーボードの能力で見る）は、今のホストでは表に出ない。テストは 1 の再現テストを足す。低 |

## 修正（2026-12-20、未コミット）
- 1：`gesture()` が見た時刻（`last_look`）を覚え、次の起床をそこから1フレーム後にする。再現テスト `each_tick_moves_the_next_wake_up_ahead`（直す前は失敗）。
- 2：指の知らせが 10 秒（`SILENT_LIMIT`）ない組を、離したものとして終える。iPad は止まった指の位置を送らないので、指ごとの期限にはしない（止めたまま押さえた本物の指を消してしまう）。テスト `a_round_whose_lift_was_lost_ends_after_a_long_silence`。
- 3：タッチの注入を `ERROR_NOT_READY` のあいだ少しやり直し、それでも断られたらタッチデバイスを壊して（Windows が押さえている接点がすべて終わる）その組を捨てる。デバイスは次に指が置かれたときに作り直す。ログは 1・10・100 回目に出す。
- 4：前面のウィンドウか対象のウィンドウが応答しないときは、前面にする操作をしない。
- 12：ペンの操作とマウスを戻すたびのログを debug に下げた。
- 2 回目のレビュー（agy-neon）の指摘4件も直した：手のひらなど組に入っていない指の知らせでは期限を延ばさない／10 秒の期限を `due()` に入れない（ペンの 50ms の更新を止めてしまうため。期限は指の知らせと組の起床のときに見る）／タッチデバイスを作れなかったときも、指が置かれたときにやり直す／指が Windows に届く前に離れたときの空回り。確認のレビューで出た1件（デバイスがないときは組を捨てる）も直した。直す途中で、新しい組の最初の指が前の組の古い時刻で消される不具合をテストで見つけて直した。

## 低の残りへの対応（2026-12-20、オーナーと決定）
- 6：追いかけるアプリをプロセスの開始時刻と組で覚え、終わったアプリや ID を受け継いだ別のアプリは追いかけない。新しい一覧を作るときに、終わったアプリを消す。
- 9：耐久テスト（`fork/soak-findings.md`）で見つかったので直した（無視する指は最新 32 件まで）。
- 11（ホスト側）：切断のときに測定の状態も消す。
- 残すもの：5・10（直さない）、7・8（影響が広く、起きても戻るかまず起きない。本家へ出す前のレビューで考え直す）、11 の iPad 側と 12 の iPad の送信の判定（次に iPad 側を触るときにまとめて直す）、12 の時計の注入。
