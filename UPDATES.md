# 海拉鲁图鉴 · 后续更新指南

本项目是 `jv-prado/hyrule-tracker` 的 fork（`HopeKira/hyrule-tracker`），在本地做了
**中文本地化 + MacNativeGames 存档适配 + 纯 Rust Tauri 重写（无 Node）**。更新分两层，互不干扰。

> 架构说明：后端全部用 Rust 实现（`src-tauri/src/tracker/`），存档解析、规则求值、
> 清单计算都是 Rust 原生代码，**不再依赖 Node 运行时或 sidecar**。前端 React 保持原样。
> 上游新增逻辑的选择性移植方式见第五节。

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

# 4) 重新装依赖（构建前端 + 导出核心数据需要；纯 Rust 版运行时不需要 Node）
npm install

# 5) 重建 Tauri App（一条命令：导出扩展数据 + 前端 + Rust 编译 + 打包）
npx tauri build

# 6) 装到 /Applications（先关掉正在运行的实例）
pkill -f hyrule-tracker-tauri
cp -R src-tauri/target/release/bundle/macos/海拉鲁图鉴.app /Applications/

# 7) ⚠️ 必须重新签名！否则 Finder 双击会崩溃
codesign --force --deep --sign - /Applications/海拉鲁图鉴.app
codesign -v --deep /Applications/海拉鲁图鉴.app   # 验证，无输出即成功
```

> **为什么必须重新签名**：Tauri 拷贝资源进 bundle 后原签名会失效，签名损坏时 Finder
> 双击会崩溃。`codesign --force --deep` 可解决。
>
> **纯 Rust 版架构**：后端逻辑在 `src-tauri/src/tracker/`（parser/detect/calc/state），
> 构建时 `build-tauri.mjs` 会先跑 `scripts/export-core-data.mjs`，把上游的
> `applyDescriptions + extendChecklist` 结果导出成 `data/checklist.rust.json` 和
> `data/save-mapping.rust.json`（已提交到仓库），Rust 直接读它们。
> 所以上游改了 checklist/mapping 数据时，重新导出即可，不用改 Rust 代码。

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
- 已安装：`/Applications/海拉鲁图鉴.app`（当前 v2.0.8 纯 Rust 版，95M，单进程）
- 安装包备份：项目内 `tauri-release/海拉鲁图鉴_2.0.8_aarch64.dmg`（77M）
- App 完全自包含，**不需要 Node**，只有一个进程，内存约 120MB。

---

## 五、将来如何选择性移植上游更新（重要）

上游作者更新很频繁（11-17 到 12-01 发了 20+ 版本），但核实过：
**绝大多数更新与时之笛 Save-connected 无关**——主要是 BOTW/TOTK 地图数据、Live 内存
追踪（Rekarina/BOTW）、Decky/Wayland 平台适配、UI 细节。时之笛核心在 11-21 前就做完了，
之后只有 11-26 一次小修正（葛鲁多堡垒守卫识别）。12-01 后上游停更。

因此**不必为了跟更新而重写**。真要有新更新，按类型处理：

1. **上游改了 `data/*.json`（清单/映射/描述/图集）**：
   ```bash
   npm install && npm run build:tauri-renderer   # 会重新导出 checklist.rust.json / save-mapping.rust.json
   npx tauri build
   ```
   Rust 代码不用动——它读的是导出后的快照。

2. **上游改了核心算法（存档解析/规则求值）**：
   对照 `src/gamedata/parser.ts` / `detect.ts` 与本地 `src-tauri/src/tracker/{parser,detect}.rs`，
   把变更手动同步过去，然后跑测试：
   ```bash
   cd src-tauri && cargo test --test parse_real_save -- --nocapture
   ```
   这个测试用真实存档对照已知正确值（8心/21骷髅/38.9%/158-406），能立刻发现移植错误。

3. **上游只加新 UI 页面/其他游戏**：直接忽略，或按需挑前端组件，不影响 Rust 核心。

**关键防线**：`src-tauri/tests/parse_real_save.rs` 是回归测试，任何核心改动后跑一遍，
输出必须仍是 `version=0x002D80EB entries=11925 bool64=264` + `percent=38.9`。

---

## 六、当前位置识别（2026-12-05 补回）

纯 Rust 重写初期漏掉了"当前位置"逻辑，导致显示错误（例：在时之神殿却显示别的）。
已在 `src-tauri/src/tracker/location.rs` 补回，commit `5fc63c6`：

- **区域来源**：`progress.sav` 的 STAGE_KEY (`0x1d6189da`) 是权威 stage；细分位置优先取
  progress 的 LOCATION_KEY 列表，为空时用 `caption.sav` 里的裸位置串（如 `TimeTemple`）。
  两者拼成 `Stage/Detail`，经 `prettyArea` 得到显示名（如 `Time Temple (child)`）。
- **slot 选择**：`read_save_time` 把 caption 的 6 个字段当年/月/日/时/分/秒组装成时间戳，
  与 Node 的 `readSaveTime` 一致（早期版本只取第一个字段是 bug，已修）。
- **地图标记**：`player` 用场景名映射到 atlas place id（`TimeTemple`→`ciudadela` 等），
  world 坐标取 place 的 pin；这是近似定位（没有移植 869 行的精确坐标投影）。
- **areaRegions / placements / worldMarkers / snapshots** 已补齐，静态数据直接读 `data/*.json`。

### ⚠️ Live 实时跟随：本机不可用（非代码问题）

游戏进程 `OcarinaOfTime`（`/Applications/Ocarina of Time.app`）是 ad-hoc 签名、无
`get-task-allow` entitlement。本机 SIP 开启、`kern.tfp.policy=2`，实测 `task_for_pid(8889)`
返回 `KERN_FAILURE(5)`——**任何进程（含原版 Electron）都读不了它的内存**。

结论：
- **Save-connected 模式正常工作**：游戏存档（progress.sav/caption.sav）变化时，App 每 1.5s
  轮询并刷新位置/进度。显示的是"**最近一次存档的位置**"，不是实时内存位置。
- 想要真正的实时跟随，只有三条路：① 给游戏 ad-hoc 重签名加 `get-task-allow`（会改游戏本体，
  每次更新要重签，有风险）；② 关 SIP（不推荐）；③ 等游戏提供 tracker API（目前没有监听端口）。
- 上游的 `available`（当前可做）、`companion`（统计）仍留空——这些对"看进度"非必需，
  且移植需 2281+ 行逻辑，将来真需要再补。

---

## 七、地图勾选状态与关游戏显示（2026-12-05 再修）

- **`atlasStatus` 已补回**：`scripts/export-core-data.mjs` 现在同时导出
  `data/atlas-links.rust.json`（沿用上游 `linkAtlas` + `joinMarkerFlags`），Rust 每次刷新存档
  都按 184 个 marker 计算 `done/todo/unknown`，并输出 `atlasManual` / `atlasLinks`。
  这样大地图的完成数与进入区域后的标记状态来自同一份判定。
- **`area_from` 修正**：`progress.sav` 的 LOCATION_KEY 列表第一项就是细分场景
  （如 `["TimeTemple","","",""]`），旧移植错误地跳过第一项，导致时之神殿显示成 Market。
- **`caption_detail` 加固**：caption 里可能有无关短字符串，现在优先选已知场景名。
- **游戏关闭不再冒充当前位置**：只用进程检查（`pgrep OcarinaOfTime`，不读内存）设置
  `summary.areaSource`。关闭时总览标注"游戏未运行 · 上次存档"，地图不跟随旧存档 pin。
- **内存事实**：去掉 Node sidecar 减少了进程和崩溃点，但 Tauri/WKWebView 仍有主进程 +
  WebContent + GPU + Networking；实测启动约 110–250MB，取决于页面和图片缓存。要真正压到
  几十 MB 必须换成原生 AppKit/Swift UI，不是后端换 Rust 能解决的。
