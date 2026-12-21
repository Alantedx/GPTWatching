# GPTWatching · Alantedx

基于 [原项目](https://github.com/Fuck996/CodexInfo) v1.0.43。独立维护版 v1.0.51 的安装包和便携版可在 [Windows checks](https://github.com/Alantedx/GPTWatching/actions/workflows/check.yml) 成功运行后下载 GPTWatching-Windows 构建产物。解压后退出旧版再运行。未改变开机启动设置。

- 同一时长的 Codex 重置时间允许前后 60 秒漂移。额度回落时显示累计增长，不参与排名。
- 按 [GPT-6.3 Astra 标准短上下文价格](https://developers.openai.com/api/docs/models/gpt-6.3-astra) 估算，实际账单可能因上下文长度、缓存策略及服务等级而不同。
- 使用系统字体，移除背景模糊，隐藏窗口暂停界面轮询。原生采样器仍在运行。

中文 | [English](README.en.md)

GPTWatching 是一个 Windows 桌面用量组件，可切换显示 Codex 与 Claude Code 的 5 小时、7 天用量、重置时间、Token 用量和 API 等价成本，并按真实额度窗口对比本周期与上周期。

界面使用星夜或青林配色，双环分别呈现短期与每周剩余额度。应用默认只显示任务栏悬浮条，鼠标移入悬浮条时会在任务栏上方弹出完整组件，鼠标移出悬浮条和组件范围后自动收起。

## 功能

- 5 小时用量与 7 天用量：显示剩余百分比、已用比例和重置时间。
- 任务栏悬浮条：右侧显示 5 小时余额条和重置时刻。左侧标志下方显示每周重置倒计时，悬停可查看具体时间。已用部分从上向下变白，剩余部分在 50% 及以下变黄，25% 及以下变红，可在右键菜单中开关。
- Hover 弹出组件：悬浮条移入显示主组件，移出后自动收起，并记忆收起前的展开状态。
- 重置机会：默认显示可用次数、即将过期、总剩余、最近到期；展开后显示每一次重置机会的到期时间。
- 订阅信息：显示套餐名称。
- 数据切换：手动选择 Codex / Claude，或每 5、10、30、60 秒自动轮播；悬浮条、面板与托盘同步切换。
- 显示器选择：右键菜单或显示设置中选择屏幕，悬浮条和面板一起移动；支持副屏任务栏、负坐标和不同缩放比例。所选屏幕断开时暂用主屏，重连后恢复。
- Token 与 API 等价成本：按真实重置窗口对比本周期和上周期，分别统计输入、缓存读取、缓存写入、输出、模型、成本，以及每消耗 1% 额度对应的本机 Token / 成本。
- 托盘菜单：显示组件、保持置顶、托盘显示用量、显示任务栏入口、开机启动、退出。
- 本地缓存：启动时先显示上次缓存，读取到最新数据后自动刷新。
- 无示例数据兜底：读取失败时显示真实错误，不伪造用量、订阅或重置次数。

## 下载

在 [Windows checks](https://github.com/Alantedx/GPTWatching/actions/workflows/check.yml) 中打开成功的构建并下载 GPTWatching-Windows。

- `gptwatching.exe`：免安装运行版。
- `GPTWatching_<version>_x64-setup.exe`：Windows 安装包。

## 使用

1. 启动应用后，默认在任务栏右侧显示悬浮条。
2. 鼠标移入悬浮条，完整组件会在任务栏上方显示。
3. 鼠标离开悬浮条和组件区域后，组件自动收起。
4. 右键悬浮条或托盘图标可打开菜单。

## 额外重置预告

未来 72 小时内有有效预告时，Plus 左侧显示「额外重置」。关闭 Windows 窗口动画后，提示框仍会显示，但不会闪动。点击提示可查看详情。

Codex 对比页的「统计说明与明细」下方显示预告。应用运行时每 12 小时检查 [NextReset](https://nextreset.org/zh/) 收录的 Tibo 公告，重启沿用缓存，到期后补查。时间按系统时区显示，公告不保证适用于个人账户。检查失败会标记旧缓存，预告到期后等待确认。

## Antigravity 模型额度

运行期间，已读取的预定重置时间到达时发送 Windows 通知，并刷新面板。同一时刻的模型合并提醒。休眠后超过 15 分钟的旧提醒会跳过。到点仅表示预计时间已到，实际额度以重新读取的结果为准。

主面板保留 GPT 数据，底部显示 Antigravity 内的 Gemini 等模型额度及重置时间。Antigravity 在主窗口加载时和每 5 分钟读取 Windows 本机桌面服务，也可点击刷新。每次成功读取后会在本机保存最近一次额度、重置时间和读取时间。连接失败或 Antigravity 退出时显示上次快照，超过重置时间后隐藏对应的旧百分比，保留原定时间。仅向已核验进程的本机回环端口发送请求，不上传本机认证信息。此接口属于客户端内部实现，版本变化可能导致暂时不可用。按客户端分组分别列出 Gemini、Claude/GPT 的每周和 5 小时剩余额度及重置时间。分组数据不可用时不回退到单模型估值，缺失的百分比显示为破折号。

## 数据来源

GPTWatching 优先读取本机 Codex 的真实数据：

- `account/read`：读取当前账号和套餐信息。
- `account/rateLimits/read`：读取 5 小时、7 天用量窗口和重置时间。
- `~/.codex/auth.json`：读取本机 ChatGPT 登录令牌，用于查询重置机会。
- `https://chatgpt.com/backend-api/wham/rate-limit-reset-credits`：读取可用重置机会和每次到期时间。
- 本机 Codex session 日志中的 `token_count` 事件：读取 Token 输入、缓存输入、输出和周期统计。

所有数据都来自本机 Codex / ChatGPT 登录状态和本地会话日志。没有可用数据时，应用会暴露错误，不会显示假数据。

### DSH 监控

显示设置中的「启用 DSH 监控」默认开启。关闭后隐藏 DSH 一栏并停止读取其缓存，仍可对比 Codex 和 Antigravity。

### 周期与成本口径

- 周期从平台返回的重置时间和窗口长度确定，不再用自然周 / 自然月代替额度周期。上周期只使用实际观测过的窗口；没有历史时显示缺口。
- Claude Pro 的每周重置日和时刻由账号固定分配，不随开始使用或订阅开通日期改变，并非所有账号统一按自然周重置；以返回的重置时间为准。参见 [Pro 官方说明](https://support.claude.com/en/articles/8325606-what-is-the-pro-plan)。悬浮条倒计时保留天数与小时，悬停可查看完整日期。
- Codex 读取现存的 `sessions` 与 `archived_sessions` 中的 Token 事件，不再只截取最近 120 个日志文件。首次索引可能耗时，后续通过文件元数据缓存只重新解析有变化的文件。
- Claude 请求历史从插件接入后积累，不会把当前上下文 Token 当作累计用量，不伪造历史。其它设备、网页、未接入插件的会话不在本机 Token 统计范围内。
- 每 1% 的指标匹配同一时间区间的请求与额度变化。读数取整未增长时先累计请求，额度增长后再一并计入，尚未反映在额度中的尾部请求暂不计入。额度回落区间不参与该指标，也不自动归因为银行重置，因为可能来自平台调整。银行重置、跨端用量和采样缺口均会影响比较。
- API 等价成本按请求模型及输入 / 缓存 / 输出分别计算，统一使用 **2026-10-24 的官方标准短上下文单价**，用于跨周期比较；不是订阅的扣额公式或真实账单。不含工具费用、长上下文、速度、地域溢价。未知模型不套用默认单价，并显示缺失模型；缓存写入缺少 TTL 时显示价格区间。
- 当前进行中的周期与完整上周期总量不宜直接比较。每 1% 的指标也只反映观测期间的本机使用，必须结合模型和缓存比例判断，不能单独证明平台减少了额度。

定价来源：[OpenAI](https://developers.openai.com/api/docs/pricing)、[Claude](https://platform.claude.com/docs/en/about-claude/pricing)。

「用量对比 → Codex / Antigravity / DSH」按本地日期对比今天、昨天或近 7 天的 Token 合计。Codex 使用本机会话增量。Antigravity 仅统计本机运行中的服务可读取的会话请求，包含输入、输出及缓存读写，可能不覆盖全部历史。DSH 使用 ~/.dsh/storages/usage-cache.json v4 中的每日输入、输出及缓存读写。缓存可能滞后，缺失日期不补零。

「本周期 / 上周期」继续展示当前平台的额度、Token 和 API 成本。

额度历史由 Rust 后台采样线程维护：应用启动立即读取 Codex 和 Claude，此后每 30 秒轮询两边，与当前来源、窗口是否展开及是否位于前台无关。采样复用原有账号读取、Codex 60 秒查询缓存和额度历史去重，不因增加后台任务重复请求。Claude 桥接按至少 30 分钟的共享查询间隔提供账号读数，遇到 429 会等到冷却结束再尝试查询；未更新或失败时保留真实错误，不补零。退出应用会通知采样线程停止并等待当前读取结束；关闭或隐藏用量弹窗不会停止记录。

Codex 的重置次数、可用数、即将过期、总剩余、最近到期及每次完整过期时间保留。明细默认展开，可手动收起；图表弹层关闭后列表保持原位。窗口通过 ResizeObserver 测量实际内容并接入原有尺寸调整入口，高度受显示器工作区约束；内容过长时可滚动查看全部记录。

未知单价（例如 `codex-auto-review`）不会套用其它模型价格。完整成本仍为未知，同时单独展示已定价请求的小计并标记「部分」和请求覆盖数；所有请求仍计入 Token。价格表补充了 `gpt-6.1-terra` 的官方标准短上下文单价。Claude 套餐复用额度桥接的同一个不透明授权句柄，请求 Claude Code 自身使用的 `/api/oauth/profile`，按 2.1.309 的 `organization.plan_display_name` / `organization_type` 显示逻辑读取套餐，不另启终端 CLI 推断桌面账号。只导出套餐名称，账号信息和令牌不导出；缺失或失败时明确显示原因，不影响账号额度。该接口与额度接口一样属于内置链路，没有稳定公开契约。更新后需在显示设置中重新接入桥接并在 Code 会话执行 `/reload-plugins`。

额度解析按 Claude Code 2.1.309 内置 schema 处理：`utilization` 是百分比或 `null`，`resets_at` 是 ISO 时间或 `null`，两者可独立缺省。缺少时间时保留真实用量并显示「重置时间暂未提供」，不参与该窗口的周期推算；缺少百分比时明确提示该窗口未提供读数，另一窗口继续显示。两边都缺少百分比时报告未提供，不补成零；错误类型、越界百分比或损坏时间仍明确失败。命令行 `GPTWatching.exe --claude-install <应用数据目录>` 与显示设置复用同一安装流程，便于更新已有本机桥接；已打开的 Code 会话仍须重载插件。

## 开发

```powershell
npm install --registry=https://registry.npmmirror.com
npm run tauri:dev
```

## 构建 Windows 版本

```powershell
npm run typecheck
npm run dist:win
```

构建产物会复制到项目根目录的 `release/`：

- `release/GPTWatching.exe`
- `release/GPTWatching_<version>_x64-setup.exe`

## 自动发布

`npm run dist:win` 会先自动递增 patch 版本号，再同步 `package.json`、`package-lock.json`、`src-tauri/Cargo.toml` 和 `src-tauri/tauri.conf.json`，最后构建 Windows 产物。

推送版本 tag 会自动触发 GitHub Actions 构建 Windows 版本并上传到 Release：

```powershell
git tag v1.0.1
git push origin v1.0.1
```

Action 构建同样会执行版本递增，并使用递增后的 `package.json` 版本作为 Release tag。也可以在 GitHub Actions 页面手动运行 `Release Windows Build`。

## 技术栈

Claude 星芒图标复用 Claude 桌面版随包的 `TrayIconTemplate-Dark@3x.png`，用于标识对应的数据来源。

- Tauri 2
- React
- TypeScript
- Rust
- Vite

## 环境要求

- Windows 10 / Windows 11
- WebView2 Runtime
- Codex 已在本机登录

开发和打包还需要：

- Node.js
- Rust
- Microsoft C++ Build Tools

## 故障监控与日志

组件启动时自动开启独立监控进程，主进程退出后监控进程记录退出码并自行结束，不自动重启组件。监控每 30 秒检查内存、句柄、GDI / USER 对象数量和窗口响应情况，健康摘要每 10 分钟落盘一次；无响应、恢复、采样错误等状态变化及进程退出立即写入，退出记录附带最后一次内存采样及其时间间隔。Rust panic、菜单退出和窗口生命周期及时写入运行日志；前端错误首条立即记录，后续按分钟合并次数及最后一条错误，正常退出前也会汇总尚未写入的错误。

日志保存在 `%LOCALAPPDATA%\net.local.codex-info\logs`：

- `lifecycle.log`：启动、监控接入、前端错误、panic 和退出事件。
- `monitor-<PID>-<创建时间>.log`：独立心跳、进程退出码和退出分类。
- 同名 `.json`：本次运行阶段和主动退出标识，供退出分类核对。

单个日志文件最多 512 KiB，轮转后保留一份上一段日志；超长单条记录会明确标记截断。诊断文件总量限制为 8 MiB，已结束运行最多保留最近 12 次且不超过 7 天，达到总量上限时提前清理最旧记录。每次落盘前在跨进程目录锁内检查并清理，覆盖未完整启动留下的文件；活动运行通过 PID 和创建时间识别，遗留的就绪文件不会阻止清理。若活动记录已占满上限，写入明确失败，不继续增长。日志不会主动执行每条强制刷盘。监控无法独立启动时明确记录 `monitor_start_failed`，不会伪装成监控正常。日志仅保存在本机；分享前应检查错误文本中的本地路径及其它敏感信息。进程退出码可以确定终止结果，但不保证能识别执行强制结束的程序。

窗口检查还会记录悬浮窗坐标、隐藏、屏幕外、任务栏遮挡及全屏避让状态，能区分“进程退出”和“进程正常但看不见”。主进程在层级状态改变时记录 `dock_state`，恢复操作会回读真实层级；全屏期间隐藏悬浮窗并保留置顶状态，同屏全屏应用结束后通过原有显示流程恢复原窗口到任务栏前方。这些记录沿用上述降频和总量限制。

## 隐私

GPTWatching 不上传会话日志。Codex 使用本机登录信息查询官方账号接口；Claude 通过本地插件导出计数，GPTWatching 不读取 Claude 登录令牌。额度采样历史仅保存在应用数据目录，用于周期对比。
