# ShadowverseWB対戦ノート

**[⬇ Windows 11 用のインストーラーをダウンロード（約10 MB）](https://github.com/ponkan32/ShadowverseWB-MatchNotes/releases/latest/download/ShadowverseWB-MatchNotes-Setup-x64.exe)**

対戦中に使ったカードを自動で記録し、あとから自分と相手のデッキや勝率を振り返れる非公式アプリです。ゲームの操作は行いません。

## はじめての方へ

1. 上の「ダウンロード」を押します。GitHubのアカウント登録は不要です。
2. 「ダウンロード」フォルダーの **ShadowverseWB-MatchNotes-Setup-x64.exe** をダブルクリックします。
3. 日本語の案内に沿って進み、最後に「完了」を押します。デスクトップとスタートメニューに「ShadowverseWB対戦ノート」が追加されます。

Windows 11 の64ビット版（x64）向けです。Python・Git・Rustのインストールは不要です。文字認識の案内が出た場合は、Windows の「言語と地域」で日本語の言語オプションを確認してください。WebView2がないPCでは、セットアップ時にインターネット接続を使用します。

この版はコード署名がないため、Windowsに「発行元不明」と表示される場合があります。配布元とファイル名は[リリースページ](https://github.com/ponkan32/ShadowverseWB-MatchNotes/releases/latest)で確認できます。

## 使い方

1. ゲームを開き、デスクトップの「ShadowverseWB対戦ノート」を起動します。
2. **「ログ開始」→「記録を開始」** を押します。対戦ノートの画面が閉じたら記録中です。ゲームは最小化せずに遊びます。
3. **対戦が終わったら、同じアイコンをもう一度開き、「はい」を押します。** 記録が止まり、対戦履歴が開きます。
4. 勝敗やデッキ名を入れて保存します。読み違いは「編集」で修正できます。

1回の開始から停止までが1戦です。最長1時間で停止します。ゲームの終了・最小化でも停止する場合があります。ゲーム内の「バトルログ」→「プレイ」で自分と相手の一覧を順に表示すると、読み落としたカードを補えることがあります。画面の表示時間や演出により誤認や見落としが起こります。

## 更新と削除

記録を停止して対戦ノートを閉じてから、最新版のインストーラーを実行してください。削除はWindowsの「設定」→「アプリ」→「インストールされているアプリ」から行えます。更新・削除後も対戦履歴は残ります。

履歴はこのPCの `%LOCALAPPDATA%\SWB-MatchNotes` に保存されます。アプリの「保存先を開く」で確認できます。録画、スクリーンショット、音声、キー入力は保存しません。

---

## 開発者向け

通常のインストールでは以下の手順は不要です。

ソースからの構築にはWindows 11 x64、Microsoft Edge WebView2、日本語OCR、Visual StudioのC++ビルドツール、Windows SDK、Rust MSVC stable（rustup）、Python 3.12～3.14 x64 を使用します。

~~~powershell
.\setup.ps1
.\build\notes-desktop\release\match-notes.exe
~~~

初回は開発用の仮想環境を作成し、対象の公式画像を取得してローカルで照合データを生成します。画像取得をやり直すには `.\setup.ps1 -UpdateCatalog` を実行します。セットアップ版には名前・ID・照合用の数値データだけを同梱しています。元画像、個人の履歴、学習用のデータは含みません。

インストーラーの作成には [installer/package.ps1](installer/package.ps1) を使います。Visual Studio の x64 CRT 再頒布用ファイルを使用します。Python版の集計はRust版の比較テストに利用できます。
