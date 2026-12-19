# Soak テスト検証結果

## 検出された問題

### 1. `FingerMachine::ignored` がリフト欠損時に上限なく増加する (`host/src/input/fingers.rs`)

- **対象テスト**: `input::fingers::tests::soak_finger_machine_ignored_bounded`（`#[ignore = "ignored grows unboundedly when lifts are lost"]`）
- **破られた不変条件**: リフト欠損および `u16` 接点 ID の折り返しが発生する長時間利用でも、`ignored` の要素数が有界（64 未満）に保たれること。
- **原因**:
  - パーム着地（`FingerMode::Canvas` で `radius_pt > palm_radius_pt`）、ペン接近中の着地、`PenOnly` モード中の着地、`cancel_all` / `ignore_round` / ペア解消時の `lift` で `self.ignored` に接点 ID が追加される。
  - `self.ignored` から要素が削除されるのは、同一 ID の `Ended` / `Cancelled` を受信したとき、または同一 ID が再び `Began` で使われたときのみである。
  - `reset_round`・`cancel_all`・`end_silent_round` のいずれでも `self.ignored` はクリア・上限管理されていないため、Wi-Fi 欠損等でリフト（`Ended` / `Cancelled`）が 2 通とも失われると、その ID が `u16` カウンタが一周（65,536 回）して再利用されるまで `self.ignored` に残り続ける。
- **最小再現手順**:
  1. `FingerMachine::default()` を作成する（`FingerMode::Canvas`, `palm_radius_pt = 80.0`）。
  2. `id = 1..=65` について、`FingerEvent { id, phase: FingerPhase::Began, at: (500, 500), radius_pt: 95.0 }` を順に渡す（`Ended` / `Cancelled` は送らない）。
  3. 64 回目の時点で `ignored.len() == 64`、65 回目で `65` となり、上限 64 を超える。`cancel_all` や 11 秒以上の無入力タイムアウトを挟んでも減少しない。

## 問題が検出されなかった項目

- `host/src/input/fingers.rs` (`soak_finger_machine_invariants`):
  - `tick(t)` 後に `due()` が必ず `None` または `> t` であること（ビジースピンなし）
  - Windows タッチ接点モデル（最大 2 スロット、状態遷移、1 フレーム内重複なし）
  - 11 秒の無入力後にダウン中スロットが残らず `touching() == false` となること
- `host/src/input/cursor_return.rs` (`soak_cursor_return`):
  - ペン接近中は位置を返さないこと、1 回の保存に対して 2 回返さないこと、保存した位置のみ返すこと
- `host/src/window_move/mod.rs` (`soak_broker`):
  - 応答された move / open-host がリクエストの `list_id` を返すこと
  - move が同一セッション・同一 `list_id` で提示したリスト内のウィンドウのみを操作すること
  - `Broker` が保持するリストが高々 1 つであること
- `host/src/input/pencil_actions.rs` (`soak_pencil_machine`):
  - `forget()` 後にキーが保持されないこと
  - 保持中キーが解放される前に同じキーが再度押されないこと

## 対応（2026-12-20、Claude Code）
- 上の問題は直した：`ignored` は最新の 32 件（`IGNORED_MAX`）だけを持つ。外れた ID の指は「知らない指」として扱われ、もともと無視されるので、外しても害はない（新しい組を始めるのは `Began` だけ）。`soak_finger_machine_ignored_bounded` の `#[ignore]` を外し、上限を `IGNORED_MAX` に合わせた。
- テストのコメントと失敗時の文言は、本家の書き方に合わせて英語にした。clippy の指摘（`is_multiple_of`）も直した。
- 5 件の soak テストはすべて通る。普段の点検（`check-host.ps1`）にそのまま入る（lib のテスト全体で約 32 秒）。
