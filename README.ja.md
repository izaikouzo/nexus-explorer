<h1 align="center">Nexus</h1>

<p align="center"><b>Rust で書いた Windows 11 用のファイル管理アプリ</b><br>
<a href="https://github.com/Koimsurai/Arke">Arke</a> をもとに、
<a href="https://github.com/gelenmedya/rustyfiles">rustyfiles</a> の部品を移植しています。</p>

<p align="center"><a href="README.md">English</a> · <b>日本語</b></p>

Nexus は Arke を改変したものです。Arke は GPU で描画するファイルエクスプローラーで、一覧の読み込み、
サムネイル、フォルダーのサイズ、検索、ファイル操作といった時間のかかる処理をすべて画面とは別に行うので、
操作が止まりません。Nexus は Arke のデザインをそのまま使い、1 台の Windows 11 PC で毎日使うために
必要なものを足しています。

Nexus は個人の独立したプロジェクトで、Arke や rustyfiles の作者が作ったり認めたりしたものではありません。
Nexus の不具合は上流ではなく、こちらに報告してください。

## Arke に足したもの

- **いつでもすぐ開く**：新しくインストールすると裏で実行を続け、サインイン時に起動するので、
  ウィンドウがすぐ開きます。どちらも 設定 › 起動 でオフにできます。
- **静かな自動更新**：更新は裏でダウンロードし、次に Nexus が再起動するときに UAC の確認なしで
  入れます。更新ファイルはすべて Nexus 自身の署名鍵で確かめます。
- **PC 全体の検索が最初から有効**：管理者権限の必要な検索サービスは使いません。
- **元に戻せる一括リネーム**（rustyfiles から移植）：名前の変更をいつでも取り消せるように作っています。
- **タグ**：右クリックで付け外しできる小さな色の点。サイドバーに一覧が出ます。
- **配色のプリセットと自分で決める色**：好みに合わせたり、目を疲れにくくしたりできます。
- **Git の状態**を一覧に文字で表示（rustyfiles から移植）。
- フォーカス枠や状態の文字、押したときの見た目を、明るいテーマと暗いテーマの両方で見やすさを確かめています。

タブや分割表示、クイックルック、速いごみ箱など、それ以外の機能は Arke のものです。詳しくは Arke の
[README](https://github.com/Koimsurai/Arke/blob/main/README.ja.md) をご覧ください。

## インストール

[Releases](https://github.com/izaikouzo/nexus-explorer/releases) からダウンロードします。

- **インストーラー** `nexus-<バージョン>-setup.exe`：管理者権限なしで、自分のアカウントだけに
  `%LOCALAPPDATA%\Programs\NEXUS Explorer` へインストールします。
- **ポータブル版** `nexus-<バージョン>.exe`：どのフォルダーからでも動く exe 1 つです。

設定は `%APPDATA%\NEXUS Explorer` に保存します。

まだコード署名をしていないので、ダウンロードしたファイルを開くと、Windows の SmartScreen が
「Windows によって PC が保護されました」という青い画面を出します。「**詳細情報**」を押し、
このリポジトリの Releases からダウンロードしたファイルであることを確かめてから、「**実行**」を押してください。
リリースのページには、ファイルごとの SHA-256 と署名も載せています。

アンインストールのときは、設定を次回のために残すかを聞かれます。「**はい**」で残し、「**いいえ**」で消します。

### フォルダーや Win+E を Nexus で開く

設定 › 起動 で次の 3 つをオンにします。「ウィンドウを閉じても実行を続ける」「フォルダーを Nexus で開く」
「Win+E とエクスプローラーのアイコンでも Nexus を開く」。オフに戻すとエクスプローラーに戻ります。

## ソースからビルドする

Nexus は Windows でだけビルドできます。[Rust](https://rustup.rs) を入れてから（ツールチェーンは
`rust-toolchain.toml` で決めています）、次を実行します。

```
cargo build --release
```

exe は `target\release\nexus.exe` にできます。`cargo xtask build nightly` でリリースと同じ形にまとめられます
（インストーラーには [Inno Setup](https://jrsoftware.org/isinfo.php) 6.7.4 以降が必要です）。
テストは `cargo nextest run --workspace` で実行します。詳しくは [CONTRIBUTING.md](CONTRIBUTING.md)（英語）をご覧ください。

## 不具合の報告

[Issues](https://github.com/izaikouzo/nexus-explorer/issues) に、Nexus のバージョン（設定 › バージョン情報）、
Windows のバージョン、再現する手順を書いてください。ログは `%LOCALAPPDATA%\NEXUS Explorer\arke.log` にあります。
セキュリティの問題は公開の Issues ではなく、[SECURITY.md](SECURITY.md) の方法で知らせてください。

## ライセンス

Nexus は Arke と同じ [GNU Affero General Public License v3.0](LICENSE) のフリーソフトウェアです。
Arke の著作権は Arke の作者に、Nexus で加えた変更の著作権は Nexus の作者にあります。

使っている他のソフトウェアとその用途は [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) に、
ライセンスの全文は [THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md) にあります。
rustyfiles から移植した部分は、そこに書いたとおり MIT ライセンスです。
