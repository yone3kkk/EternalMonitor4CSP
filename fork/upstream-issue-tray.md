# 本家への issue 案：拡張画面で iPad だけを見ているとき、ホストのトレイに届かない

fork 専用の資料。状態：**出さないことにした**（2026-12-20、オーナーと決定）。本家ではスタートメニューから開き直せばウィンドウが前に出るので、急がない要望になる。fork では、iPad の歯車のシートから PC のアプリの設定を開けるようにした（`docs/decisions.md` の 2026-12-20「iPad の設定シートから…」）。以下は検討の記録として残す。最終フェーズで本家に提案するときの参考にする。

注意：スタートメニューの「EternalMonitor」は本家の版を指している。fork の版が動いているときに選ぶと、別のホストがもう一つ起動する（二重起動の判定は exe の場所ごとのため）。設定フォルダーが共通なので、同時に動かさない。

## 起きること
- 本家のホストはタスクトレイに常駐し、設定画面もトレイから開く。
- iPad を拡張画面（Second screen）として使うと、タスクトレイは PC の主モニターにしか出ない。Windows 11 では「タスクバーをすべてのディスプレイに表示する」をオンにしても、主モニター以外のタスクバーにトレイのアイコンは出ない（たぶん。投稿前に確かめる）。
- そのため、PC の画面を見ずに iPad だけで使っていると、ホストの設定を変えられない。画面を複製（ミラー）にすれば届くが、拡張画面で使いたいときの答えにならない。
- 2026-12-20、フェーズ1.7 の実機確認中にオーナーが気づいた。

## fork で作らず issue にする理由
- **本家の利用者も困る**：fork だけの問題ではない。外出先から使う人（Tailscale など）や、PC の画面を見ない位置で使う人なら誰でも当たる。
- **本家の画面設計の判断になる**：iPad のどこに入口を置くか、ホストの設定画面をどう開くかは本家が決めること。fork で先に作っても、本家の考えと違えばあとで作り直しになる。
- **本家の作法にも合う**：CONTRIBUTING.md は、大きな変更なら先に issue か Discord で方針をすり合わせるよう勧めている。
- **重複していない**：2026-12-20 に本家の issue を「tray」「settings second screen」で検索して、同じ話はなかった（投稿前にもう一度検索する）。
- issue と PR の比較：issue は文章だけで済み、本家が自分たちの設計で直す可能性が高い。PR は fork 専用のものを外して本家の main の上に作り直す必要があり、方針が合わなければ却下か作り直しになる。

## おすすめの進め方
1. Claude Code が英語で文面を書き、オーナーが確認する。
2. 投稿する（下の「投稿のしかた」）。
3. 返事を待つあいだ、fork ではこの件に手を付けない。困ったら一時的に PC の画面を複製して凌ぐ。
4. 本家が「PR 歓迎」と言えば、本家の方針に沿って本家の main の上で作り、PR を出す（`fork/upstream-sync.md`）。本家が自分で直すなら、取り込むだけでよい。

## 文面に入れる内容
- 書く言語：英語（本家の言語）。issue の種類：本家の issue 作成画面のテンプレートから、機能の要望かバグに近いものを選ぶ。
- 起きること：拡張画面のとき、iPad からはトレイもホストの設定画面も開けない。
- 再現のしかた：Second screen でつなぐ → PC の画面を見ずに iPad だけを使う → 設定を変えようとしても入口がない。
- 困る場面：外出先からの利用、PC の画面を見ない位置での利用。
- 案（決め打ちせず、本家に選んでもらう）：
  - A. iPad の操作パネルに「PC の設定を開く」を置き、ホストが設定画面を開いて iPad の画面へ移す（fork で話した第一候補）。
  - B. PC 側の全体ショートカットで、マウスのあるモニターに設定画面を開く。
  - 見送った案：Windows の「タスクバーをすべてのディスプレイに表示する」（トレイのアイコンが出ないので解決しない見込み）。
- 入れないもの：PC の名前、IP アドレス、ペアリングコード、ログ、デスクトップのスクリーンショット（CLAUDE.md 5.2）。fork の非公開の事情も書かない。

## 文面の案（英語、未確認）
2026-12-20 に Claude Code が書いた。本家のテンプレートは Feature request（`feature_request.yml`：What are you trying to do? / What would help? / Your setup）。同じ日に本家の issue を「tray」「settings second screen」で再検索し、重複はなかった。投稿前にオーナーが確かめること：
- Windows 11 で「タスクバーをすべてのディスプレイに表示する」をオンにしても、iPad 側のタスクバーにトレイのアイコンが出ないこと（下の文面はこれを前提にしている）。
- Your setup の値（OS、GPU、iPad、本家のバージョン）。

**Title:** Second screen: no way to reach the host's settings when only looking at the iPad

**What are you trying to do?**
> I use the iPad as a second screen (extended, not mirrored) and sometimes work looking only at the iPad, with the PC's own monitor out of view. When I want to change a host setting, there is no way to get to it from there. The host lives in the system tray and its window closes to the tray, but the tray is only shown on the primary monitor's taskbar. Even with "Show my taskbar on all displays" turned on in Windows 11, the taskbar on the iPad's display has no tray icons, so the EternalMonitor icon can't be reached.
>
> Steps:
> 1. Connect the iPad with Second screen.
> 2. Close the host window to the tray and keep working on the iPad only.
> 3. Try to open the host's settings from the iPad: there is no entry point.
>
> Switching to mirror mode works around it, but defeats the point of an extended display. This would also affect anyone using the iPad away from the PC's monitor, for example over a remote network.

**What would help?**
> Any way to open the host's settings window on the iPad's display. Two ideas, but you know the design best:
> - A. An item on the iPad (for example in the stream settings sheet) that asks the host to open its settings window and place it on the iPad's display.
> - B. A global shortcut on the PC that opens the settings window on the monitor where the mouse cursor is.
>
> I'm happy to try a PR if one of these, or another approach, fits your plans.

**Your setup**
> Windows 11 Pro, RTX 3060, iPad Air 11-inch (M3), EternalMonitor v0.3.x（投稿時の版に直す）

## 投稿のしかた
- 公開の場に出るので、投稿の前にオーナーが文面を確認する。
- 投稿は、オーナーが自分でブラウザーから行うか、Claude Code が `gh issue create -R sidebandstudio/EternalMonitor` で行う（オーナーの明示の指示があるときだけ）。

## fork で話した、A を置く場所の候補（本家に出すときの参考）
| 案 | 場所 | よい点 | 弱い点 |
|---|---|---|---|
| ① PC のウィンドウのシート（fork での第一候補） | 一覧の一番上に「EternalMonitor の設定を開く」を固定で置く | 「PC の画面を iPad へ持ってくる」操作で意味がそろう。バーが狭くならない | 本家には「PC のウィンドウ」のシートがないので、本家ではそのまま使えない |
| ② 歯車（配信の設定）のシート | 下の方に「PC 側の設定を開く」を足す | 「設定は歯車」という思い込みに合う | iPad 側の設定と PC 側の話が混ざる |
| ③ バーに新しいボタン | キーボードや歯車と並べる | 1回で届く | バーが狭くなる。常に出ている UI が増える |

決めていなかった点：最初に開くページ（前回のページか「指」のページか）と、iPad 上の設定画面を指で触れるか（fork では指がジェスチャーなのでペン前提）。
