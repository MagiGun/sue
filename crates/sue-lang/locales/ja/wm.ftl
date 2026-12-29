## シェル (crates/sue-wm)。下書き: ネイティブスピーカーの確認待ち。

## Sue メニュー

hub = ハブ
studios = スタジオ
tools = ツール
new = 新規
new-file-kind = 新規{ $category }: { $label }
menu-file = ファイル
menu-project = プロジェクト
menu-send-to = 送る
open-file = ファイルを開く
open-file-ellipsis = ファイルを開く...
open-project = プロジェクトを開く
open-project-ellipsis = プロジェクトを開く...
save-project = プロジェクトを保存
save-project-as = 名前を付けてプロジェクトを保存
save-project-as-ellipsis = 名前を付けてプロジェクトを保存...
settings = 設定
quit-sue = Sue を終了
language-system = システム ({ $language })
language-follow-sue = Sue に合わせる ({ $language })
could-not-change-language = 言語を変更できませんでした: { $error }

## ハブとピン

sue-hub-every-studio-tool-files = Sue: ハブ、すべてのスタジオとツール、ファイル、プロジェクト、設定

## コマンドパレット

type-command-mode-entity-action = コマンド、モード、操作を入力
nothing-matches = 一致するものはありません
go-to-the-hub = ハブへ移動
open-settings = 設定を開く
undo = 取り消し
redo = やり直し

## ステータスバーとメッセージ

there-no-studio-tool-called = { $id } というスタジオやツールはありません
that-is-gone = それはもうありません
is-not-available = { $command } は使用できません
nothing-to-redo = やり直す操作はありません
nothing-to-undo = 取り消す操作はありません
undo-failed = 取り消せませんでした: { $error }

## ウィンドウ、ダイアログ、コントロール

close-esc = 閉じる (Esc)
files = ファイル
pick-a-color = 色を選ぶ
none = なし
curve-pen-pressure = 筆圧
curve-output = 出力
color-wheel-show-triangle = HLS の三角形を表示
color-wheel-show-square = HSV の四角形を表示
window-minimize = 最小化
window-maximize = 最大化
window-restore = 元のサイズに戻す
window-close = 閉じる

## ハブの一覧

ago-just-now = たった今
ago-yesterday = 昨日
ago-minutes = { $count } 分前
ago-hours = { $count } 時間前
ago-days = { $count } 日前
discard = 破棄
really-discard = 本当に破棄
recover = 復元
files-projects-you-open-save-show = 開いたり保存したりしたファイルとプロジェクトがここに表示されます。
in-folder = { $folder } の { $lead }
kept-never-saved = { $value } に保管、未保存
kept-newer-than = { $value } に保管、{ $value2 } より新しい
open-recent = 最近使ったものを開く
opened = 開いた
projects-you-save-sue-menu-project = 保存したプロジェクト (Sue メニュー、プロジェクト、プロジェクトを保存) がここに表示されます。
recent = 最近
saved-2 = 保存
saved-in-folder = {" "}({ $folder })
saved-projects = 保存したプロジェクト
unsaved-work = 未保存の作業
untitled = 無題
work-sue-keeps-you-before-saved = 保存前に Sue が保管している作業がここに表示されます。復元するか破棄できます。

check-for-updates = アップデートを確認
label-work = 作業
transfer-copy = コピー
transfer-export = エクスポート
transfer-import = インポート

## files/: the files browser (copied from paint.ftl, which keeps its own until Sue Paint's start page goes)

start-data-transfers = データ転送
start-discard = 保存していない作業を破棄
start-open = 開く
start-thumbnail = サムネイル
start-type-picture = 作品
start-type-project = プロジェクト
start-type-unsaved = 未保存の作業
## ui/input.rs, ui/slider.rs

field-clear = クリア
field-choices = 候補
range-start = { $name }の開始
range-end = { $name }の終了
## menubar.rs: the menus every studio shares, and notes on menu items

menu-edit = 編集
menu-view = 表示
menu-window = ウィンドウ
menu-help = ヘルプ
menu-new = 新規...
menu-open = 開く...
menu-open-recent = 最近使ったファイル
menu-close = 閉じる
menu-save = 保存
menu-save-as = 名前を付けて保存...
menu-export = 書き出し...
menu-print = 印刷...
menu-settings = 設定...
menu-back-to-hub = ハブに戻る
menu-quit = Sue を終了
menu-undo = 取り消し
menu-redo = やり直し
menu-cut = 切り取り
menu-copy = コピー
menu-paste = 貼り付け
menu-select-all = すべてを選択
menu-guide = { $studio } ガイド
menu-keyboard-shortcuts = ショートカットキー
menu-check-for-updates = アップデートを確認
menu-about = Sue について
menu-note-coming-later = 今後対応予定
menu-note-needs-selection = 選択範囲が必要です
## ui/dialog.rs, ui/toast.rs

ok = OK
cancel = キャンセル
dialog-close = 閉じる
toast-dismiss = 閉じる
notices = 通知

hub-home = ホーム
hub-projects = プロジェクト
hub-upkeep = その他
start-key-open = 開く
start-key-palette = コマンドパレット
start-key-new = 新規
start-title-sue = Sue
start-title-start = START
start-draw = 描く
start-draw-hint = Sue Paint を開く、またはキャンバスに戻る
start-new-hint = 新しいキャンバスを作成
start-open-hint = 画像やプロジェクトを開く
start-settings-hint = 外観と操作を設定
start-return = キャンバスに戻る
start-recent-short = 最近
start-recents = 最近のプロジェクト
start-quick-canvas = 新規キャンバス
start-open-example = 作例を開く
start-first-hint = 最近開いたファイルがここに表示されます。
start-browse = ファイルを開く
start-custom-size = カスタム
start-palette-hint = 名前でコマンドを検索
start-about-hint = バージョンとライセンス、ソースコード
start-recovery-hint = 以前保存したデータのコピーを開く
start-startup = 起動時に Sue START を表示
start-startup-help = オフにすると直接ワークスペースを開きます

sheet-large = 拡大
sheet-small = 縮小
