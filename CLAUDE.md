# CLAUDE.md — EternalMonitor4CSP（EternalMonitor の fork）

## 0. このドキュメントについて
- 読み手は Claude Code。作業開始時に必ず読むこと。
- オーナーは大学3年のエンジニア志望。実装は Claude Code が主導するが、判断理由は短く日本語で説明すること。
- 不明点や方針変更が必要な点は、勝手に決めずにオーナーへ質問すること。
- 本家のドキュメント（README.md / CONTRIBUTING.md / ARCHITECTURE.md / docs/）は英語のまま書き換えない。fork 固有の説明は、この CLAUDE.md と `docs/decisions.md` 末尾の「Fork decisions」節にまとめる。

## 1. 目的
[EternalMonitor](https://github.com/sidebandstudio/EternalMonitor)（MIT、Sideband Studio）の fork として、Windows 版 CLIP STUDIO PAINT PRO（以下クリスタ）を iPad Pro と Apple Pencil で液タブのように使うための目玉機能を足す。

- 目玉機能：**パームリジェクションと指ジェスチャー**（3章）。「ペンで描き、指でキャンバスを操作する」iPad のお絵描きアプリと同じ操作感を、PC 版クリスタで実現する。手のひらの誤入力は出さない。
- 配信、ペン入力（筆圧・傾き・ホバー）、ペアリング、拡張画面などは本家の実装をそのまま使う。
- 画面占有を避けるため、iPad 画面上に常時表示の UI（ショートカット、状態表示など）は置かない。

将来の候補（本家の対応状況を見てから判断）：Pencil Pro のスクイーズ・ダブルタップ・軸回転、筆圧カーブ設定。

## 2. 環境
| 項目 | 内容 |
|---|---|
| メイン機 | Windows 11 Pro、RTX 3060。Claude Code はこの機械で動かす |
| サブ機 | Windows 11 Home（フェーズ2で確認） |
| iPad | iPad Pro と Apple Pencil Pro / 第2世代 |
| Mac | なし（購入予定なし）。iOS のビルドは GitHub Actions の macOS ランナーで行う |
| iPad へのインストール | SideStore（無料 Apple ID、7日ごとに再署名） |
| 仮想ディスプレイ | 既存の Virtual Display Driver（MikeTheTech、`C:\VirtualDisplayDriver`）を EternalMonitor と共有 |
| GitHub | `yone3kkk/EternalMonitor4CSP`（公開）。upstream は `sidebandstudio/EternalMonitor` |

注意：Apple Pencil（USB-C）は筆圧に非対応なので、検証には使わないこと。

## 3. 目玉機能：パームリジェクションと指ジェスチャー

### 3.1 本家の現状（2026-11 にソースで確認）
指の処理は `ios/EternalMonitor/Input/TouchRelayView.swift`（ジェスチャー判定は `TouchRelay.swift`、ペンは `PencilRelay.swift`）。
- Drawing mode：キャンバス上の指をすべて無視する。指でキャンバスを動かせない。
- 通常モード：指はマウス扱い（1本指ドラッグ＝左ドラッグ、2本指＝ホイール、長押し＝右クリック）。ペンが触れた時点で置かれている指は、全部離すまで無視される。ペンより先に置いた手のひらは、マウスのドラッグとして PC に届いてしまう。ピンチと回転の処理はない。
- ホスト側のペン注入は PT_PEN の合成ポインターデバイスで実装済み（詳細は `docs/pencil-drawing.md`）。

### 3.2 基本方針
- **ペンは描画専用、指はキャンバス操作専用。** 指の入力は、PC にペンやマウスの描画として送らない。
- **パームリジェクションのモード**（アイビスペイントの4モードを参考）。ホストの画面で切り替える：
  - キャンバス（初期値）：ペンだけが描け、指はジェスチャーだけに使う。下の「ホバー」の判定も重ねて使う
  - ホバー：ペンが浮いている間と接触中は、指の入力を全部無視する。手のひらを置いてから描き始めても誤操作にならない
  - ペンのみ：指の入力を全部無視する（本家の Drawing mode と同じ）
  - なし：指もマウスとして使う（本家の通常モード。デバッグ用）
- **手のひらの判定**：接触面の大きい入力（`UITouch.majorRadius` が閾値を超えるもの）は手のひらとみなして捨てる。閾値は実機で調整し、ホスト側から変更できるようにする。
- **ジェスチャーの初期割り当て**（iPad 版クリスタとアイビスペイントの既定値にそろえる）。割り当てはホスト側で変更できるようにする：
  - 2本指ドラッグ：移動／ピンチ：拡大・縮小／回転：回転／タップ：取り消し
  - 3本指タップ：やり直し
  - 1本指の長押し：スポイト（2本目の指が触れたら取り消す）。初期値はオフ
  - ペンで描いている最中に別の指でタップ：その線を取り消す。採用するかは試作で判断する
- 1本指ドラッグの用途（キャンバス移動／何もしない）は試作で決める。

### 3.3 PC への伝え方（フェーズ1で試作して比べる）
- 方式A：Windows のタッチ入力として注入し（`CreateSyntheticPointerDevice(PT_TOUCH)`）、ジェスチャーの解釈は PC 版クリスタのタッチ機能に任せる。クリスタで「指で描かない」設定にできるかの確認が必要。
- 方式B：iPad 側でジェスチャーを判定し、クリスタのキー操作に変換して送る（移動＝Space を押しながらドラッグ、取り消し＝Ctrl+Z など）。拡大・縮小と回転を滑らかに再現できるかが課題。
- 比較結果と採用理由は `docs/decisions.md` の「Fork decisions」節に記録してから本実装に進む。

### 3.4 本家の作法に合わせる点
- 新しいメッセージやフィールドは **capability bit で交渉** し、古いビルドが無視できるようにする（CONTRIBUTING.md「Protocol and shared behavior」）。
- ワイヤ形式を変えるときは `proto/` と `ios/EternalMonitor/Network/WireProtocol.swift` の両方を変え、`proto/testdata/` に golden vector を足す。
- ジェスチャー判定は、本家の `TouchRelay` と同じく「純粋な状態機械」として書き、時計は注入してユニットテストできるようにする。
- ホスト側の設定を足したら `docs/host-settings.md` と `SETUP.md`（画面の文言を引用している）も同じ変更で更新する。

## 4. フェーズ計画（各フェーズの完了条件を満たしてから次へ進む）

### フェーズ0：iPad アプリのビルドとインストール
- 署名なしの .ipa を作る GitHub Actions ワークフローを追加する。トリガーは `workflow_dispatch` のみ（push のたびに自動ビルドしない）。本家 `ci.yml` の `ios-build` ジョブ（macos-15、xcodegen）を参考にする。
- 本家のワークフロー（ci / nightly / release / testflight）は fork 上では `gh workflow disable` で止める。ファイルは変更しない（upstream 取り込み時の衝突を避けるため）。
- オーナーが SideStore で .ipa を読み込み、無料 Apple ID で署名してインストールする。
- 完了条件：fork でビルドした iPad アプリが SideStore 経由で起動し、本家のホストに接続してペンで描ける。

### フェーズ1：方式A/Bの試作と、目玉機能の本実装（メイン機）
- 3.3節の方式A と方式B を最小限で試作し、クリスタ上で比べる。結果を `docs/decisions.md` に記録してから本実装に進む。
- 3.2節のモード、手のひら判定、ジェスチャーを実装する。モード・閾値・割り当てはホスト側で変更できるようにする。
- 完了条件：メイン機の PC 版クリスタで、次の4つができる。
  - 手のひらを画面に置いたまま、ペンだけで描ける。手のひらを先に置いても誤入力が出ない
  - 2本指で、移動・拡大縮小・回転ができる
  - 2本指タップで取り消し、3本指タップでやり直しができる
  - ペン先を浮かせている間は、指が反応しない

### フェーズ2：Home 機での確認と、拡張画面の不具合調査
- フェーズ1の機能を Windows 11 Home のサブ機で確認し、問題があれば直す。
- 拡張画面が `attach_timeout`（`problem=NotExtended`）で失敗する件を調査する。既存の Virtual Display Driver との共有が原因かを切り分ける。本家の不具合なら、本家の issue を確認・報告する。
- 完了条件：サブ機でも目玉機能が動く。拡張画面の失敗原因が特定され、直せたか、回避策と報告先が決まっている。

### その後：本家へ提案するかの判断
- 目玉機能を本家に Pull Request として提案するかを、オーナーと決める。
- 提案する場合は CONTRIBUTING.md に従う（1 PR 1 トピック、テスト追加、`cargo fmt` / `clippy` / `test`、`SETUP.md` 更新、テストした機材の記載）。事前に issue か Discord で方針を相談する。
- 本家へ出す PR には、fork 固有のファイル（この CLAUDE.md、fork 用ワークフロー）を含めない。

## 5. upstream（本家）の取り込み手順
remote は `origin`（fork）と `upstream`（本家、fetch 専用。push URL は `DISABLED`）。

方針：fork 独自の差分を「本家の最新の上に積んだ少数のコミット」に保つ（パッチ積み上げ方式）。本家へ提案するときに機能だけを切り出しやすく、fork 独自の部分が `git log upstream/main..` で一目で分かるため。

ブランチの役割：
- `main`：本家の `main` ＋ fork 専用のコミット（この CLAUDE.md と fork 用ワークフロー）だけ。機能のコードは入れない。.ipa ワークフローの手動実行ボタンが出る既定ブランチなので、履歴は書き換えない。
- 作業ブランチ（例：`feature/palm-rejection`）：`main` から切る（.ipa ワークフローを含めるため）。機能のコミットをここに積み、`main` の上に rebase し続ける。

```bash
git fetch upstream
# 1. main に本家を取り込む。fork 専用のファイルは本家にないので、通常は衝突しない
git switch main
git merge --ff-only upstream/main || git merge --no-ff upstream/main
# 2. 作業ブランチを新しい main の上に積み直す
git switch feature/palm-rejection
git rebase main
# 衝突を解消し、下のテストを通してから（push はオーナーの指示があるときだけ）
git push origin main
git push --force-with-lease origin feature/palm-rejection
```

- 作業ブランチの rebase には強制 push が必要。必ず `--force` ではなく `--force-with-lease` を使う。作業ブランチは自分以外が使わない前提。
- 同じ衝突を何度も解消しないよう、`git config rerere.enabled true` を設定しておく。
- 本家へ PR を出すときは、fork 専用のコミットを外して本家の上に移す：`git rebase --onto upstream/main main feature/palm-rejection`（別名のブランチにコピーしてから行う）。
- 取り込み後は、少なくとも `cargo test --workspace --locked` を Windows で通す。iPad 側に影響する変更なら、作業ブランチを指定して .ipa ワークフローを手動実行し、確認する（`gh workflow run ipa-unsigned.yml --ref feature/palm-rejection`）。
- 本家のワークフローファイルが増えた・変わったときは、fork 上で勝手に走らないか確認し、必要なら `gh workflow disable` する。
- 本家ファイルへの fork 独自の変更は最小限にし、衝突しやすい箇所を増やさない。

## 6. ライセンス（MIT）
- `LICENSE`（Copyright (c) 2026 Sideband Studio）は削除・改変しない。
- 本家から流用・改変したコードの著作権表示を消さない。fork で追加した部分も MIT で公開する。
- README 等で fork であることと出典（sidebandstudio/EternalMonitor）を明記する。本家の名前やロゴを、本家公式のように見せる使い方はしない。
- 配布物（.ipa など）を他人に渡す場合も LICENSE を同梱する。

## 7. Claude Code への作業ルール
- 本家の構成とコーディング規約に従う（CONTRIBUTING.md「Make a change」）。周りのコードに合わせ、コメントは「何を」ではなく「なぜ」を書く。テストを同じ変更で足し、タイマーを使うロジックは時計を注入する。
- Rust の変更後は次を Windows で通す：
  ```bash
  cargo fmt --all --check
  cargo clippy --workspace --all-targets --locked -- -D warnings
  cargo test --workspace --locked
  ```
- Windows では iOS アプリをビルドできない。Swift の変更は小さく保ち、送る前に慎重に見直して、Actions のビルド回数を減らす。
- commit と push はオーナーの指示があるまでしない。
- 大きな設計判断は `docs/decisions.md` の「Fork decisions」節に、理由とともに記録する。
- 各フェーズの終わりに、オーナーが実機で試す手順を日本語で書く（クリスタの設定箇所も含める）。

### 7.1 秘密情報
- 公開リポジトリなので、パスワード、ペアリングトークン・ペアリングコード、QR コード、証明書（`*.p12`、`*.mobileprovision`）、Apple ID、Tailscale 上の機器名や IP アドレスを、コード・ログ・コミット・Actions の成果物に含めない。
- ホストのログには現在のペアリングコードが記録されるので、ログやデスクトップのスクリーンショットをコミットしない。
- git の email は GitHub の noreply アドレスを使う。
- Actions には署名用の秘密情報を登録しない（署名は SideStore が iPad 側で行う）。

### 7.2 iPad の UI
- iPad 側に常時表示の UI を追加しない。モードや閾値の切り替えはホスト側で行う。
- 追加が必要だと判断した場合は、事前にオーナーの承認を取る。一時的な表示（数秒で消える通知など）も同様に相談する。

## 8. 未決事項
- 方式A と方式B のどちらを採用するか（フェーズ1）
- 1本指ドラッグの用途、描画中タップでの取り消しを採用するか（フェーズ1）
- 手のひら判定の閾値の初期値（実機で調整）
- 本家へ提案するかどうか
