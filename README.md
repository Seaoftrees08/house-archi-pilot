# house-archi-pilot

AIネイティブな住宅設計・建築補助デスクトップソフトウェアのプロジェクトです。

## 概要

注文住宅の設計・検討において、施主自身がAIと協働しながら間取りや建築計画を主体的に作成・検証できるデスクトップアプリケーションを目指しています。

詳細は [企画草案 (docs/draft.md)](docs/draft.md) を参照してください。

## ドキュメント

人間向けドキュメントは `docs/` 配下に格納しています。

- [企画草案 (docs/draft.md)](docs/draft.md) : 要件・コンセプト・技術スタック・ロードマップ
- [Milestone 1.5 草案 (docs/m1-5-draft.md)](docs/m1-5-draft.md) : AI 間取り生成品質改善・安全装置正本化の企画草案
- [AI開発ハーネス詳細ガイド (docs/agent-harness.md)](docs/agent-harness.md) : 開発プロセス・検証ゲート・レビュー方針

## 想定技術スタック

- **コアロジック**: Rust
- **UIフレームワーク**: Tauri
- **3Dビューワー**: Godot 等（別プロセス連携）

## ライセンス

本プロジェクトは、以下のデュアルライセンスのもとで提供されます。利用者はいずれかのライセンスを選択できます。

- [MIT License](LICENSE-MIT)
- [Apache License, Version 2.0](LICENSE-APACHE)

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in the work by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.
