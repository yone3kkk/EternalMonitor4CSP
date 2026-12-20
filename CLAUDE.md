# CLAUDE.md — EternalMonitor4CSP（EternalMonitor の fork）

## 0. このドキュメントについて
- 読み手は Claude Code。ここには毎回必要なことだけを書く。詳しい資料は `fork/` にあり、下の「詳しい資料」に書いた作業のときだけ読む。
- オーナーは大学3年のエンジニア志望。実装は Claude Code が主導するが、判断理由は短く日本語で説明すること。
- 不明点や方針変更が必要な点は、勝手に決めずにオーナーへ質問すること。
- 本家のドキュメント（README.md / CONTRIBUTING.md / ARCHITECTURE.md / docs/）は英語のまま書き換えない。fork 固有の説明は、この CLAUDE.md、`fork/`、`docs/decisions.md` 末尾の「Fork decisions」節にまとめる（`docs/` は本家の公開サイトなので fork の資料を置かない）。

## 1. 目的
[EternalMonitor](https://github.com/sidebandstudio/EternalMonitor)（MIT、Sideband Studio）の fork として、Windows 版 CLIP STUDIO PAINT PRO（以下クリスタ）を iPad と Apple Pencil で液タブのように使うための目玉機能を足す。

- 目玉機能：**パームリジェクションと指ジェスチャー**。ペンは描画専用、指はキャンバス操作専用（移動・拡大縮小・回転・取り消し）。手のひらの誤入力は出さない。モード・閾値・割り当てはホスト側で切り替える。
- 配信、ペン入力（筆圧・傾き・ホバー）、ペアリング、拡張画面などは本家の実装をそのまま使う。
- 画面占有を避けるため、iPad 画面上に常時表示の UI は置かない（5.3）。
- 左手のショートカットは、PC のキーボードと、iPad につないだキーボード（左手デバイスを含む）の両方で使えるようにする。どちらも本家の機能で動く見込みなので、まず実機で確かめる。
- 長時間（数時間）の作業でも、切断や遅延の悪化なく安定して動くこと。
- できれば：外出先から Tailscale 経由で使う。無線は遅延が厳しいので、叶わなくてもよい。

## 2. 環境
| 項目 | 内容 |
|---|---|
| メイン機 | Windows 11 Pro、RTX 3060。Claude Code はこの機械で動かす |
| サブ機 | Windows 11 Home（フェーズ2で確認） |
| iPad | iPad Air 11 インチ（M3、60Hz）と Apple Pencil Pro。iPad Pro・Apple Pencil 第2世代は持っていない |
| Mac | なし（購入予定なし）。iOS のビルドは GitHub Actions の macOS ランナーで行う |
| iPad へのインストール | AltStore Classic ＋ Windows の AltServer（無料 Apple ID、7日ごとに再署名。同じ Wi-Fi で AltServer が動いていれば自動更新） |
| 仮想ディスプレイ | 既存の Virtual Display Driver（MikeTheTech、`C:\VirtualDisplayDriver`）を EternalMonitor と共有 |
| GitHub | `yone3kkk/EternalMonitor4CSP`（公開）。upstream は `sidebandstudio/EternalMonitor` |

注意：Apple Pencil（USB-C）は筆圧に非対応なので、検証には使わないこと。

## 3. 現在のフェーズ
**フェーズ2：Home 機での確認、拡張画面の不具合調査、長時間の安定性。** フェーズ0・1・1.5・1.6・1.65・1.7は完了（結果は `fork/phases.md`）。方針と完了条件は `fork/phases.md` のフェーズ2を参照。拡張画面の失敗は起きたときだけ調べる。トレイに届かない件は本家へ出さず、iPad の歯車のシートから PC のアプリの設定を開けるようにした（実機確認済み）。fork で足した部分全体のレビューは済み（`fork/review-phase2.md`）。残りは Home 機での確認と長時間の安定性。

全体：0 ビルドとインストール → 1 方式A/Bの試作と本実装（メイン機）→ 1.5 ペンのあとマウスを元の位置に戻す（メイン機）→ 1.6 Apple Pencil のダブルタップ・スクイーズ（メイン機）→ 1.65 本家の新しいリリースの取り込みと突き合わせ → 1.7 開いているウィンドウを iPad の拡張画面へ移す（メイン機）→ 2 Home 機での確認、拡張画面の不具合調査、長時間の安定性 → 最終：本家へ出す形への整形と提案（できれば Tailscale 経由も試す）。各フェーズの完了条件を満たしてから次へ進む。フェーズが進んだらこの節を書き換える。

## 4. 詳しい資料（必要なときだけ読む）
| 読むとき | ファイル |
|---|---|
| ジェスチャー・入力・プロトコルに触る前（本家の現状、モード、方式A/B、本家の作法） | `fork/feature-spec.md` |
| フェーズを進める・完了を判断するとき、未決事項を確かめるとき | `fork/phases.md` |
| 本家を取り込むとき、本家へ PR を出すとき | `fork/upstream-sync.md` |
| 過去の設計判断 | `docs/decisions.md` の「Fork decisions」節 |

定型作業は手で打たず `fork/scripts/` のスクリプトを使う（使い方は各ファイルの冒頭。成功時は要約だけ出し、詳細は `fork/out/logs/` に残る）：
- `get-ipa.ps1`：.ipa のビルドと取得（`-Ref <ブランチ>`、`-Latest`、`-RunId <id>`、`-Publish` で AltStore のソースにも公開）
- `update.ps1`：本家の更新を最後まで通す（取り込み → 点検とリリースビルド → 秘密情報チェック → push → iPad 側が変わったときだけ .ipa を AltStore のソースへ公開）。fork のホストの「Update now」からも走る。衝突や失敗で止まったときだけ Claude Code を呼ぶ。手で流すときはホストを終了してから。`-NoPush`、`-NoIpa`、`-Ref <タグ>`
- `sync-upstream.ps1`：本家の取り込み（`-DryRun` で変更点だけ確認。push はしない）
- `check-workflows.ps1`：本家のワークフローが fork で止まっているかの点検（`-Fix` で無効化）
- `check-secrets.ps1`：push 前の秘密情報チェック（5.2。push の前に必ず実行。`-All` で自分の全 commit）
- `check-host.ps1`：ホストを含む Rust の点検（fmt・clippy・test。MSVC・FFmpeg・libclang 18 の環境を読み込んでから実行。`-Only <fmt|clippy|test>`、`-Build` でリリースビルドも）。この機械で既知の失敗は失敗扱いにしない
- `check-swift.ps1`：iPad アプリのうち UIKit に依存しない Swift をこの機械でビルドし、XCTest を実行する（対象のファイルはスクリプト内の一覧。新しい純粋なロジックを足したら一覧にも足す）

## 5. Claude Code への作業ルール
- 本家の構成とコーディング規約に従う（CONTRIBUTING.md「Make a change」）。周りのコードに合わせ、コメントは「何を」ではなく「なぜ」を書く。テストを同じ変更で足し、タイマーを使うロジックは時計を注入する。
- Rust の変更後は `fork/scripts/check-host.ps1` を Windows で通す（fmt・clippy・test を CI と同じ引数で実行する）。
- Windows では iOS アプリをビルドできない。判定などのロジックは UIKit に依存しない形で書いて `fork/scripts/check-swift.ps1` で確かめ、UIKit とつなぐ部分は小さく保ち、送る前に慎重に見直して、Actions のビルド回数を減らす。
- 本家へ出せそうな変更は、fork 固有の変更と混ぜずに単独の commit にする。クリスタ専用の決め打ちは設定や初期値に閉じ込め、コードの名前は汎用にする（方針は `docs/decisions.md` の 2026-12-17「本家へ出す機能は…」）。
- commit と push はオーナーの指示があるまでしない。`main` には機能のコードを入れず、作業ブランチ（例：`feature/palm-rejection`）で進める。
- 大きな設計判断は `docs/decisions.md` の「Fork decisions」節に、理由とともに記録する。
- 各フェーズの終わりに、オーナーが実機で試す手順を日本語で書く（クリスタの設定箇所も含める）。

### 5.1 ライセンス（MIT）
- `LICENSE`（Copyright (c) 2026 Sideband Studio）と、本家由来コードの著作権表示を削除・改変しない。fork で追加した部分も MIT で公開する。
- README 等で fork であることと出典を明記し、本家の名前やロゴを本家公式のように見せない。配布物（.ipa など）には LICENSE を同梱する。

### 5.2 秘密情報
- 公開リポジトリなので、パスワード、ペアリングトークン・ペアリングコード、QR コード、証明書（`*.p12`、`*.mobileprovision`）、Apple ID、Tailscale 上の機器名や IP アドレスを、コード・ログ・コミット・Actions の成果物に含めない。
- ホストのログには現在のペアリングコードが記録されるので、ログやデスクトップのスクリーンショットをコミットしない。
- git の email は GitHub の noreply アドレスを使う。
- Actions には署名用の秘密情報を登録しない（署名は AltStore と AltServer がオーナーの Apple ID で行う）。

### 5.3 iPad の UI
- iPad 側に常時表示の UI を追加しない。モードや閾値の切り替えはホスト側で行う。
- 追加が必要だと判断した場合は、事前にオーナーの承認を取る。一時的な表示（数秒で消える通知など）も同様に相談する。
