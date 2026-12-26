# HengentOS 使用指南

[English](../README.md) · [資料與隱私](../PRIVACY.md)

HengentOS 把 Mac 系統管理、開發伺服器、AI 額度、訂閱與學習進度放在同一個工作台。你可以 Fork 專案，在自己的 Mac 上執行及修改。

## 先看互動展示

安裝 Node.js 22.12 以上與 pnpm 12。將自己的 Fork 複製到本機，在專案根目錄執行以下指令。

```sh
pnpm install --frozen-lockfile
pnpm dev
```

開啟 [localhost:1420](http://localhost:1420)，按右上角的語言按鈕切換成繁體中文。展示資料為虛構範例，可以試用訂閱搜尋、狀態篩選和 Mac 管理介面，不需要提供帳號或個人檔案。

## 連接自己的 Mac

安裝 Xcode Command Line Tools 與支援 2024 edition 的 Rust 穩定版。先停止展示伺服器，再執行下列指令。

```sh
pnpm --dir apps/desktop tauri dev
```

首次設定可全部留白。專案、課程、筆記與求職資料夾請用本機絕對路徑。若電腦已有 HengentOS 設定，程式會沿用該設定。要打包本機 App，請執行 `pnpm --dir apps/desktop tauri build --bundles app`。

AI 額度可搭配本機 CodexBar。訂閱費用預估和實付紀錄分開呈現，只有連接對應資料來源後才會出現紀錄。取消或續訂仍須登入原購買平台確認。

請把個人設定、收據、資料庫及憑證保留在專案目錄外。發布 Fork 前請檢查完整 Git 歷史與截圖。
