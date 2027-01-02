<div align="center">

<img src="../assets/logo.svg" width="112" alt="">

# Hyprmate

**あなたの [Hyprland](https://hypr.land) セッションで、AI エージェントに専用のマウスとキーボードを。<br>あなたのものは空いたままです。**

[![CI](https://github.com/arthurforster/Hyprmate/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/arthurforster/Hyprmate/actions/workflows/ci.yml)
[![Hyprland 0.57.2](https://img.shields.io/badge/Hyprland-0.57.2-89b4fa)](#必要なもの)
[![MCP](https://img.shields.io/badge/MCP-server-ff7a45)](https://modelcontextprotocol.io)
[![MIT](https://img.shields.io/badge/license-MIT-3ecf8e)](../../LICENSE)

[English](../../README.md) · [Deutsch](README.de.md) · [Español](README.es.md) ·
[Français](README.fr.md) · [Português](README.pt-BR.md) · [Русский](README.ru.md) ·
[简体中文](README.zh-CN.md) · **日本語**

<img src="../assets/demo.webp" width="860" alt="あなたがコードを書いている間に、エージェントが別のワークスペースでフォームに入力し、その様子が小さなウィンドウにリアルタイムで表示されている">

あなたがコードを書いている間に、エージェントがワークスペース 2 で旅行の計画を立てています。画面は `hyprmate view` のリアルタイム表示です。<br>仮想マシンで 1 コマずつ撮影したため、速度は実際のものではありません。

[インストール](#インストール) · [使ってみる](#使ってみる) · [コマンド](#コマンド) · [設定](#設定) · [仕組み](#仕組み) · [セキュリティ](#セキュリティ)

</div>

Hyprmate は、実行中の [Hyprland](https://hypr.land) セッションの中で、AI エージェントに専用のマウスとキーボード、そしてリアルタイムの画面を与えます。エージェントはそれぞれ専用のワークスペースで動きます。あなたのマウス、キーボード、フォーカスが奪われることはなく、エージェントが別の場所でクリックや入力をしている間も、そのまま作業を続けられます。

*この文書は翻訳です。内容が異なる場合は、英語版が優先されます。*

> [!NOTE]
> 現状：Hyprland 0.57.2 向けの初期バージョンです。これまでに仮想マシンと、AMD グラフィックスを搭載したパソコン 1 台でテストしました（[レポート](../reports/hardware-radeon-780m-rx7600m.md)）。ほかの環境からの[レポート](../hardware.md)も歓迎します。

## できること

- 🖱️ **バックグラウンドで作業**：表示されている必要のないワークスペースで、クリック、ドラッグ、スクロール、入力を行います。
- 👀 **自分の操作を確認**：操作のたびに画像を取得し、小さな文字にはフル解像度の拡大画像も使えます。
- 🪟 **いつものプログラムを使用**：Wayland と X11 のウィンドウに対応し、メニューやドロップダウンリストも扱えます。
- 📋 **入力せずに貼り付け**：長い文章、画像、ファイルを一度の操作で渡します。あなたのクリップボードには触れません。
- 👥 **複数で同時に作業**：複数のエージェントが同時に動き、それぞれに専用のワークスペース、色付きのポインター、名前があります。
- ✋ **あなたを優先**：エージェントのワークスペースをあなたが使うと、終わるまでエージェントは待ちます。
- 🎯 **場所を指し示す**：画面上に枠、円、矢印で示します。
- 🛑 **すぐに停止**：キー 1 つですべてのエージェントが止まります。設定は不要です。
- 📍 **バーに表示**：アイコンで誰がどこで作業しているかがわかります。クリックですべて停止し、メニューからライブ表示を開けます。
- 🎬 **様子を見られる**：ウィンドウでのライブ表示（`hyprmate view`）、動画（`hyprmate record`）、画像（`hyprmate shot`）に対応しています。

Hyprmate は、Hyprland プラグインと `hyprmate` というプログラムの 2 つでできています。`hyprmate` は [MCP](https://modelcontextprotocol.io) サーバーで、Claude Code をはじめ、どの MCP クライアントからでも使えます。

## 必要なもの

- Hyprland **0.57.2**（このバージョンに限ります）
- Arch Linux、CachyOS、またはその他のディストリビューション（コンパイラ、Rust 1.88 以降、Hyprland のヘッダーが必要です）
- `ffmpeg`（`hyprmate record` を使う場合のみ）

## インストール

2 つの方法のうち、**どちらか一方**を選んでください。

> [!IMPORTANT]
> Hyprland プラグインはデスクトップの内部で動くコードです。先にコードを読むか、作者が信頼できることを確かめてください。

### パッケージを使う（Arch、CachyOS）

プラグインとプログラムの両方がインストールされます。パッケージはまだ AUR にないため、このリポジトリからビルドします。

```sh
sudo pacman -S --needed base-devel git
git clone https://github.com/arthurforster/Hyprmate.git hyprmate
cd hyprmate/packaging
makepkg -si
```

### hyprpm を使う

```sh
sudo pacman -S --needed base-devel git rust hyprpm
hyprpm update
hyprpm add https://github.com/arthurforster/Hyprmate
hyprpm enable hyprmate
cargo install --locked --git https://github.com/arthurforster/Hyprmate hyprmate
```

`cargo` はプログラムを `~/.cargo/bin` に置きます。このディレクトリが `PATH` に含まれている必要があります。

## セットアップ

Hyprland 内のターミナルで、コマンドを一つ実行するだけです。

```sh
hyprmate setup
```

実行した内容はすべて表示されます。

- Hyprland がプラグインを今すぐ、そしてログインのたびに読み込むようになります。そのために、バックアップを取ったうえで `~/.config/hypr/hyprland.lua` に 1 行追加し、隣に作る新しいファイル `hyprmate.lua` を読み込みます。
- Claude Code に MCP サーバーを登録します。すべてのプロジェクトで使えます。デスクトップアプリに含まれる Claude Code も見つけます。
- 最後にインストールを確認し、足りないものとその直し方を示します。同じ確認は `hyprmate doctor` でいつでも行えます。

`hyprmate setup --dry-run` は変更内容を表示するだけで、`hyprmate setup --undo` は変更を元に戻します。

その他の MCP クライアントの場合：`hyprmate mcp` を stdio サーバーとして起動します。

## 使ってみる

Claude Code の新しいセッションを始めて、何か頼んでみてください。

> hyprmate を使って、空のワークスペースでテキストエディタを開き、短い詩を書いて結果を見せて。

> ワークスペース 2 で開いているウィンドウを見て、何が書いてあるか教えて。

Claude Code は、あなたが許可するまで、ツールを使う前に確認を求めます。様子を見るには、ターミナルで `hyprmate view` を実行するか、そのワークスペースに切り替えるだけです。

Web を使うときは、エージェントごとに専用のブラウザプロファイルを使わせてください。そうしないと、あなたが使っているブラウザでページが開くことがあります。

> hyprmate を使って、空のワークスペースで `chromium --user-data-dir=$HOME/.local/share/hyprmate/chromium` を起動し、天気を調べて。

## コマンド

| コマンド | 内容 |
|---|---|
| `hyprmate setup` | ログインのたびにプラグインを読み込み、Claude Code を接続する |
| `hyprmate view 2` | ワークスペース 2 をウィンドウでリアルタイムに見る（`q` で閉じる） |
| `hyprmate record 2 -o film.mp4` | ワークスペース 2 を動画として録画する |
| `hyprmate shot 2` | ワークスペース 2 の画像を保存する |
| `hyprmate status` | どのエージェントがどこで作業しているかを表示する |
| `hyprmate stop`, `hyprmate resume` | すべてのエージェントを停止する、再開させる |
| `hyprmate doctor` | インストールを確認し、足りないものの直し方を示す |
| `hyprmate mcp` | MCP サーバー（Claude Code が自分で起動します） |

`hyprmate --help` ですべてのオプションを確認できます。

## 停止キー

**Super + Shift + Escape** を押すと、すべてのエージェントがただちに止まり、押したままのキーやボタンもすべて離されます。もう一度押すと、エージェントは作業を再開できます。このキーはプラグインが読み込まれた時点で使え、ロック画面でも有効です。

この組み合わせを自分の設定ですでに使っている場合は、そちらが優先され、Hyprmate がそのことを知らせます。別のキーは設定 `stop_key` で選べます。ターミナルでは `hyprmate stop` と `hyprmate resume` が使え、自分で割り当てるキーには `hl.plugin.hyprmate.stop()`、`resume()`、`toggle()` が使えます。エージェントが起動したプログラムは動き続けます。

## バーのアイコン

エージェントが接続している間、バーのトレイにそのエージェントの色の小さなポインターが表示されます。エージェントが停止しているときは、赤い停止マークに変わります。クリックするとすべてのエージェントを停止、または再開できます。メニューには誰がどのワークスペースで作業しているかが表示され、ライブ表示も開けます。設定は不要です。`hyprmate mcp` が自分でアイコンを表示し、エージェントがいなくなると消えます。StatusNotifierItem に対応したトレイがあるバーなら表示でき、たとえば Waybar や Noctalia があります。`hyprmate mcp --no-tray` で起動したサーバーは表示しません。

<details>
<summary>トレイのないバーや自作の表示</summary>

トレイのないバーや自作の表示には、`hyprmate status --watch --json` が使えます。変化があるたびに 1 行を出力し、形式は Waybar のカスタムモジュールと同じです。

```json
"custom/hyprmate": {
    "exec": "hyprmate status --watch --json",
    "return-type": "json",
    "format": "agents: {text}",
    "hide-empty-text": true,
    "on-click": "hyprctl hyprmate toggle"
}
```

</details>

## 設定

プラグインの設定は `~/.config/hypr/hyprmate.lua` または `hyprland.lua` に書きます。次の値はデフォルト値です。

```lua
if hl.plugin.hyprmate then
    hl.config({ plugin = { hyprmate = {
        glide_ms    = 140,  -- 表示中のエージェントのポインターが 600 px を移動する時間、0 = 瞬時に移動
        grace_ms    = 1200, -- あなたがワークスペースを使った後、エージェントが待つ時間
        show_cursor = 1,    -- エージェントのポインターを描画する
        show_label  = 1,    -- 名前も表示する
        cursor_size = 26,
        stop_key    = "SUPER + SHIFT + Escape", -- "" = キーなし
    } } })
end
```

`hyprmate mcp` には、`--max-edge N`（画像の長辺、デフォルトは 1568、0 = 元のサイズ）、`--quality N`（JPEG の品質、デフォルトは 80）、`--everything`（壁紙、バー、通知も画像に含める）を指定できます。画像が小さいほど、消費するトークンは少なくなります。

<details>
<summary><code>ecosystem.enforce_permissions</code> を使っている場合</summary>

`ecosystem.enforce_permissions` を有効にしている場合は、プラグインと画像取得のためのルール（hyprpm と cargo を使う場合はパスを変更してください）と、Hyprland の再起動が必要です。

```lua
hl.permission("/usr/lib/hyprmate/hyprmate.so", "plugin", "allow")
hl.permission("/usr/bin/hyprmate", "screencopy", "allow")
```

2 つ目のルールを追加すると、あなたのユーザーで動くどのプログラムも、`hyprmate` を起動することで、Hyprland の確認なしに画面を撮影できるようになります。

</details>

## Hyprland を更新したら

プラグインは、ビルド時に対象とした Hyprland のバージョンでしか動きません。更新後の Hyprland は古いプラグインの読み込みを拒否し、その旨を表示します。セッションが壊れることはありませんが、プラグインを再ビルドするまでエージェントは動作できません。

- パッケージ：クローンしたディレクトリで `git pull` を実行し、続いて `packaging` で `makepkg -Cfsi` を実行
- hyprpm：`hyprpm update`

その後、いったんログアウトしてログインし直してください。プラグインが使っている部分が新しい Hyprland で変更されていると、Hyprmate の新しいバージョンが出るまでビルドは失敗します。

## 仕組み

```mermaid
flowchart LR
    You([あなたのマウスとキーボード]) --> Yours[あなたのウィンドウ]
    Agent[Claude Code またはほかの MCP クライアント] <-->|MCP| Driver[hyprmate mcp]
    subgraph Hyprland
        Yours
        Plugin[Hyprmate プラグイン] -->|専用のポインターとキーボード| Theirs[エージェントのワークスペースのウィンドウ]
    end
    Driver -->|Unix ソケット| Plugin
    Theirs -->|画像| Driver
```

プラグインは、セッションのポインターやフォーカスを動かさずに、ポインターとキーボードのイベントをエージェントのワークスペースにあるウィンドウへ直接送ります。ウィンドウの描画が終わったことも通知するので、ドライバーは決まった時間だけ待つのではなく、適切なタイミングで次の画像を取得できます。何も起きなければ、何もキャプチャしません。両者の間の[プロトコル](../protocol.md)は文書化されています（英語）。

## ほかの方法との比較

| | Hyprmate | 入力ツール（ydotool、wtype） | 入れ子のコンポジターまたは VM |
|---|---|---|---|
| その間も自分の作業を続けられる | はい | いいえ、あなたのポインターやフォーカス中のウィンドウを操作します | はい |
| 開いているウィンドウやログイン状態を使える | はい | はい | いいえ、プログラムは別に起動します |
| エージェントがセッションから隔離される | いいえ | いいえ | 部分的、VM なら完全に隔離 |
| ほかのコンポジターでも動く | いいえ | はい | はい |
| Hyprland の更新後もそのまま使える | いいえ、プラグインの再ビルドが必要です | はい | はい |
| バグでセッションがクラッシュすることがある | はい、プラグインだからです | いいえ | いいえ |

## 制限事項

- **クリップボード**：エージェントは自分専用のクリップボードを持ちます。ただし X11 プログラムは例外で、そこでコピーした内容はあなたのクリップボードを置き換えます。また、貼り付けはできず、入力する必要があります。
- **ドラッグ＆ドロップ**：エージェントは、あるアプリケーションから別のアプリケーションへのドラッグ＆ドロップができません。ウィンドウ内でのドラッグはできます。
- **X11 プログラム**は、1 つのキーボードフォーカスを共有します。あなたが別の X11 ウィンドウを使っている間、エージェントは X11 プログラムに入力できず、待つ必要があります。
- **あなたとエージェントが同じプログラムを使う場合**：両方のウィンドウが同じプロセスに属していると、あなたがマウスを動かしたときにエージェント側のホバー効果が消え、クリップボードも共有されることがあります。ブラウザプロファイルを分ければ避けられます。
- **モニターの電源が入っている必要があります**。オフになっていると（DPMS）、画像は得られません。
- **ロック中のセッション**をエージェントが使うことはできません。
- **速度**：時間の大半は AI モデルの思考にかかるもので、Hyprmate によるものではありません。モデルが受け取るのは 1 枚ずつの画像で、リアルタイム映像は人が見るためのものです。Hyprmate 自体の負荷は、[プラグイン](../performance-plugin.md)と[プログラム](../performance-driver.md)のそれぞれについて測定しています（英語）。

## セキュリティ

> [!WARNING]
> **エージェントはあなたとして動作します**。あなたの権限でどのプログラムでも起動でき、あなたのプログラムがアクセスできるものすべてにアクセスできます。Hyprmate はサンドボックスではありません。信頼できない作業には、仮想マシンか別のユーザーを使ってください。

- **画像はあなたのコンピューターの外に出ます**。エージェントのワークスペースの画像、ウィンドウのタイトル、入力したテキストは、利用している AI プロバイダーに送られます。Hyprmate 自体はネットワーク接続を行いません。
- **画面上のテキストが、エージェントに命令しようとすることがあります**。Hyprmate はそれをデータとして扱うようモデルに伝えますが、保証にはなりません。Web サイトやメールには注意し、MCP クライアントの確認は有効のままにしておいてください。
- **プラグインは Hyprland の内部で動きます**。プラグインのバグでセッションがクラッシュすることがあります。
- **制御用ソケット**にアクセスできるのは、あなたのユーザーだけです（モード 0600）。あなたのユーザーで動くプログラムなら、どれでも使えます。

セキュリティ上の問題は、[SECURITY.md](../../SECURITY.md)（英語）の説明に従って報告してください。

## 関連情報

いずれも英語です：[プロトコル](../protocol.md) · [テスト](../testing.md) · [品質](../quality.md) ·
[コントリビューション](../../CONTRIBUTING.md) · [変更履歴](../../CHANGELOG.md)

ライセンス：[MIT](../../LICENSE)
