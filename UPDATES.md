# 海拉鲁图鉴 · 后续更新指南

本项目是 `jv-prado/hyrule-tracker` 的 fork（`HopeKira/hyrule-tracker`），在本地做了
**中文本地化 + MacNativeGames 存档适配 + Tauri 混合架构**。更新分两层，互不干扰。

---

## 一、两种"更新"要分清

| 类型 | 来源 | 影响的组件 | 需不需要重新构建 App |
|---|---|---|---|
| **A. 游戏存档进度** | 你玩游戏的存档 | 无（App 自动读取） | ❌ 不需要，App 开着就自动刷新 |
| **B. Tracker 软件版本** | 上游 GitHub | 代码 / 数据 | ✅ 需要重新构建 |

你平时看到的进度更新属于 A 类——只要 App 开着、存档路径没变，它会自动跟着存档走，
不用做任何事。**只有想要上游新功能/新数据时才做 B 类。**

---

## 二、B 类更新流程（拉取上游 + 重建）

### 前提
- 本机需 Node 22+、Xcode、Rust（`~/.cargo/bin` 已在 PATH）。
- 当前源码目录：`~/WorkBuddy/2026-11-16-19-31-33/hyrule-tracker`
- 已配置两个 remote：
  - `origin` = 你的 fork（`HopeKira/hyrule-tracker`）
  - `upstream` = 上游（`jv-prado/hyrule-tracker`）

### 步骤

```bash
cd ~/WorkBuddy/2026-11-16-19-31-33/hyrule-tracker
export PATH="$HOME/.cargo/bin:$PATH"

# 1) 取上游更新（只看，不合）
git fetch upstream

# 2) 看看上游有没有新东西
git log --oneline HEAD..upstream/master

# 3) 合并上游到你的分支（⚠️ 可能冲突，见下）
git merge upstream/master

# 4) 重新装依赖（此前为省空间删过 node_modules）
npm install

# 5) 重建 Tauri App（一条命令搞定前端 + sidecar + Rust + 打包）
npx tauri build

# 6) 装到 /Applications（先关掉正在运行的实例）
pkill -f hyrule-tracker-tauri
cp -R src-tauri/target/release/bundle/macos/海拉鲁图鉴.app /Applications/

# 7) ⚠️ 必须重新签名！否则 Finder 双击会崩溃（签名与实际资源不符）
codesign --force --deep --sign - /Applications/海拉鲁图鉴.app
codesign -v --deep /Applications/海拉鲁图鉴.app   # 验证，无输出即成功
```

> **为什么必须重新签名**：Tauri 打包时把 Node 运行时等资源拷进 bundle 后，原有签名会
> 失效（`code has no resources but signature indicates they must be present`）。签名损坏时
> Finder 启动进程会通过但 sidecar 无法运行，表现为"一打开就崩溃"。`codesign --force --deep`
> 可解决。构建脚本 `build-tauri.mjs` 已把 Node 运行时打包进 App，不再依赖系统 PATH。

### 冲突处理（重点）
上游若改到我们改过的文件会冲突。我们改动的上游文件有：

- `package.json`、`package-lock.json`
- `src/gamedata/saves.ts`（MacNativeGames 存档路径）
- `src/renderer/` 下的 `App.tsx`、`GamePicker.tsx`、`CompanionPages.tsx`、`index.html`
- `src/renderer/locales/zh-CN.json`、`zh-TW.json`（中文翻译）
- `scripts/build-mac.sh`、`fetch-*.mjs`
- `src/main/main.ts`

**冲突时**：`git status` 看哪些文件 `both modified`，逐个打开解决——保留我们的中文/路径改动，
同时接纳上游的新逻辑。不确定就直接问我，别用 `--force` 或 `reset --hard`。

> Tauri 新增文件（`src-tauri/`、`src/sidecar/`、`tauri-bridge.ts`、`vite.config.tauri.ts` 等）
> 上游没有，不会冲突。

### 版本回退万一出问题
```bash
git log --oneline -5          # 找到上一个能用的 commit
git checkout -b fix <commit>  # 从它开新分支验证
```

---

## 三、磁盘说明（已清理）
之前为省空间删掉了 `node_modules/`（457M）、`src-tauri/target/`（4.8G 编译缓存）、
旧的 Electron `release/`（1.2G）。这些都能按上面命令自动重建：
- `npm install` 重建 node_modules
- `npx tauri build` 重建 target

**源码 + git 历史保留着**（244M），这是能接收更新的基础，不要删整个项目目录。

---

## 四、成品位置
- 已安装：`/Applications/海拉鲁图鉴.app`（当前 v2.0.8 Tauri 版，97M）
- 安装包备份：项目内 `tauri-release/海拉鲁图鉴_2.0.8_aarch64.dmg`（77M）
- App 完全自包含（sidecar + 数据都在 bundle 内），只依赖系统自带能力 + Node 运行时。
