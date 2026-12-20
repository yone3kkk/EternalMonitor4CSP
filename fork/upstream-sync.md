# upstream（本家）の取り込み手順

fork 専用の資料。本家の変更を取り込むとき・本家へ PR を出すときに読む。

remote は `origin`（fork）と `upstream`（本家、fetch 専用。push URL は `DISABLED`）。

方針：fork 独自の差分を「本家の最新の上に積んだ少数のコミット」に保つ（パッチ積み上げ方式）。本家へ提案するときに機能だけを切り出しやすく、fork 独自の部分が `git log upstream/main..` で一目で分かるため。

ブランチの役割：
- `main`：本家の `main` ＋ fork 専用のコミット（CLAUDE.md、`fork/`、fork 用ワークフロー）だけ。機能のコードは入れない。.ipa ワークフローの手動実行ボタンが出る既定ブランチなので、履歴は書き換えない。
- 作業ブランチ（例：`feature/palm-rejection`）：`main` から切る（.ipa ワークフローを含めるため）。機能のコミットをここに積み、`main` の上に rebase し続ける。

ふだんは `pwsh fork/scripts/update.ps1` で最後まで通す（取り込み、点検とリリースビルド、秘密情報チェック、push、iPad 側が変わったときだけ .ipa）。衝突や失敗があればそこで止まるので、そのときだけ Claude Code に任せる。ホストは終了してから実行する（ビルドが exe を置き換えるため。テストが起動するホストは共有の仮想ディスプレイを消すため）。

fork のホスト（リリースビルド）の「Update now」を押すと、`update.ps1` が別の窓で走り、ホストは終了する。終わるとホストが起動し直す（`host/src/fork_update.rs`）。Setup は Program Files に入れた本家のコピーしか置き換えないので、本家のダウンロードページから Setup を入れても fork は新しくならない。iPad アプリは AltStore のソース（`https://github.com/yone3kkk/EternalMonitor4CSP/releases/download/altstore/source.json`）に公開されるので、AltStore の中で更新する。

取り込みだけなら `pwsh fork/scripts/sync-upstream.ps1`（衝突したら止まり、push はしない）。手順の中身は次のとおり。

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

- 本家はリリースをタグ（`v0.3.7`、`beta-…`）で切り、`main` に入るのが遅れることがある。リリースを取り込むときは `-Ref <タグ>` を付ける。本家の `beta` タグは付け替えられるので、`git fetch upstream --tags` は失敗する（`--tags` なしで取る）。
- 作業ブランチの rebase には強制 push が必要。必ず `--force` ではなく `--force-with-lease` を使う。作業ブランチは自分以外が使わない前提。
- 同じ衝突を何度も解消しないよう、`git config rerere.enabled true` を設定しておく。
- 本家へ PR を出すときは、fork 専用のコミットを外して本家の上に移す：`git rebase --onto upstream/main main feature/palm-rejection`（別名のブランチにコピーしてから行う）。
- 取り込み後は、少なくとも `cargo test --workspace --locked` を Windows で通す。iPad 側に影響する変更なら、作業ブランチを指定して .ipa ワークフローを手動実行し、確認する（`gh workflow run ipa-unsigned.yml --ref feature/palm-rejection`）。
- 本家のワークフローファイルが増えた・変わったときは、fork 上で勝手に走らないか確認し、必要なら `gh workflow disable` する。
- 本家ファイルへの fork 独自の変更は最小限にし、衝突しやすい箇所を増やさない。
