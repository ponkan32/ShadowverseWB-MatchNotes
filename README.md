# ShadowverseWB対戦ノート

Windows向けの非公式対戦メモです。日本語版のゲーム画面から初手、公開カード、プレイ履歴の候補を読み取り、対戦後に修正・集計できます。ゲームの操作やデッキへの入力は行いません。

## 使い方

1. ゲームを1ウィンドウで開き、`build\notes-desktop\release\match-notes.exe` を起動します。
2. 「ログ開始」→「記録を開始」を押します。最初の画面を取得すると対戦ノートのウィンドウが閉じ、Rustの記録プロセスだけが残ります。
3. 対戦中にゲーム内の「バトルログ」→「プレイ」で自分と相手の一覧を順に表示すると、表示された累計枚数から不足分を補えます。
4. **停止するには同じ対戦ノートをもう一度開き、「はい」を押します。** 1回の開始と停止が1対戦です。最長1時間で停止します。ゲームの終了・最小化でも停止することがあります。
5. デッキ名、先後、結果を入力します。個別の行を修正・追加し、「デッキ分析」で観測率や勝率を確認できます。「CSV・JSONL 出力」で集計ファイルが開きます。

画面認識は推定です。解像度、表示時間、演出によって取りこぼしや誤認があります。経過時刻は画面上で確認した時刻です。ターン0は不明を表します。生成カードと指定した行は相手デッキの観測率から除外します。

## セットアップ

- Windows 11 x64、Microsoft Edge WebView2 Runtime、Windows の日本語OCR
- Visual Studio の C++ デスクトップ開発ツールと Windows SDK、Rust MSVC stable（rustup）、Python 3.12～3.14 x64
- 初回のビルドとカード画像取得にはインターネット接続が必要です。

リポジトリ直下で PowerShell を開いて実行します。

~~~powershell
.\setup.ps1
.\build\notes-desktop\release\match-notes.exe
~~~

専用の `.venv` と `build` が作成されます。Rustの実行ファイル、Wasmモジュール、参照DBの相対配置を保ってください。Python はセットアップと手動エクスポート等に使用します。記録中にPythonやWebView2を常駐させる必要はありません。

## カード画像と対戦履歴

参照画像はリポジトリに含めていません。`match-notes/card_ids.txt` にある対象IDをもとに公式サイトから取得し、縦横半分に縮小してローカルの `build/notes-cards.sqlite3` に格納します。既存の画像を更新するには `.\setup.ps1 -UpdateCatalog` を実行してください。新しいパックを追加するときはID一覧と `match-notes/catalog.py` のパック番号を更新します。

対戦履歴は `%LOCALAPPDATA%\SWB-MatchNotes` に保存します。同じWindowsユーザーの既存履歴を引き続き利用できます。ゲーム画面の録画・スクリーンショット・音声・キー入力は保存しません。履歴、メモ、レポートやDBはGitに含めないでください。バックアップするときは記録とアプリを終了し、保存先フォルダーをコピーしてください。

## テスト

~~~powershell
.\.venv\Scripts\python.exe -m unittest discover -s match-notes
cargo test --locked --release --manifest-path match-notes/pixels/Cargo.toml --target-dir build/notes-rust
~~~

Rust側ではカード照合、差分判定、合成画面での自分と相手の識別、JSONとSQLiteへの保存を確認します。実際のプレイ画面での精度は状況により変わります。
