# 本家の更新を取り込む流れ：はじめの準備と確かめ方

## 1. はじめに一度だけ：AltStore にソースを登録する
1. Claude Code が `pwsh fork/scripts/get-ipa.ps1 -Ref feature/palm-rejection -Publish` で、最初の版を公開する（GitHub の Release に `ipa-<番号>` と `altstore` ができる）。
2. iPad の AltStore を開き、「Browse」（または「Sources」）タブの「＋」から、次の URL を登録する。
   `https://github.com/yone3kkk/EternalMonitor4CSP/releases/download/altstore/source.json`
3. ソースに「EternalMonitor4CSP」が出ることを確かめる。
4. 「My Apps」で、今入っている EternalMonitor に更新の印が出るか見る。
   - 出たら「Update」を押す。
   - 出なければ、ソースの画面から一度入れ直す。入れ直しでアプリを消すと、ペアリングをやり直すことになる。
5. 入れたあと、アプリの設定（歯車）に「更新」の節がなく、TestFlight の案内も出ないことを確かめる。

## 2. 本家が新しい版を出したとき（ふだんの流れ）
1. PC のホストに「EternalMonitor x.y.z is available」と出たら、「Update now」を押す。
2. ホストが終了し、PowerShell の窓が開いて、取り込み → 点検とビルド（10 分ほど）→ push と進む。終わるとホストが起動し直す。
3. 窓の最後の行を見る。
   - 「iPad アプリ: AltStore の「My Apps」で更新してください」→ AltStore で更新する（ビルドに数十分かかり、その間は窓が開いたまま）。
   - 「作り直していません」→ iPad はそのままでよい。
   - 「〜で止まりました」→ その窓の内容を Claude Code に伝える。ホストは前の版のまま起動し直している。
4. Enter で窓を閉じる。
5. iPad で描いて確かめる。

## 3. 注意
- 窓が開いている間は、ホストのテストが拡張画面を消すことがあるので、iPad で描かない。
- スタートメニューの灰色の「EternalMonitor」は本家なので、開かない。fork は「EternalMonitor4CSP」。
