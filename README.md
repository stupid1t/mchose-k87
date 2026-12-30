# MCHOSE K87 V3 CLI

一个面向 Windows 的 Rust 命令行工具，用于控制 **迈从 MCHOSE K87 V3** 的背光灯、指示灯和环绕灯。直接通过键盘厂商 HID 接口通信，不需要 Python、浏览器、Node.js 或桌面版 M HUB。

- 单一可执行文件，适合复制分发
- 支持颜色、亮度、速度、方向、灯效切换与三路总输出开关
- 读取电池、充电、键盘/接收器固件、连接模式与板载配置槽位
- 修改回报率、自动休眠、永不休眠、Win 键锁定与 Mac 模式
- 查询官方 FN/多媒体快捷键，并在终端返回内置操作说明书
- 读取并切换 3 个固定板载配置槽位
- 保存最多 27 个本地自定义灯光方案，支持增删改查、dry-run 与一键应用
- 只控制指示灯的具名场景与可选 TTL；TTL 到期自动恢复七彩循环待机（速度 3、亮度 50%）
- 写入后读回校验，避免“参数已保存但灯没亮”的假成功
- 每个命令支持稳定的 `--json` 输出
- 所有写操作支持 `--dry-run`，先查看将发送的完整 HID 报告
- 统一语义化退出码、可操作错误提示、shell completions 与 `doctor` 自检

> 当前在 **K87 V3 2.4G（VID `0x3837` / PID `0x1015`）** 上完成真机验证。蓝牙模式不提供这组厂商灯光接口；有线 8K 模式可能使用不同 PID，尚未实测。

## 安装

### 直接下载可执行文件

从 GitHub Releases 下载 `mchose-k87-windows-x86_64.exe`，重命名为 `mchose-k87.exe`，放入 PATH 中的任意目录即可。

### 从源码安装

需要 Rust 1.85 或更高版本：

```powershell
cargo install --path . --locked
```

Cargo 会把 `mchose-k87.exe` 安装到 `%USERPROFILE%\.cargo\bin`。该目录通常已经位于 PATH。

验证安装：

```powershell
mchose-k87 --version
mchose-k87 --json doctor
```

## 快速开始

```powershell
# 检查二进制、HID 后端、连接和只读协议探测
mchose-k87 doctor

# 查看设备和当前真实灯光状态
mchose-k87 devices
mchose-k87 info
mchose-k87 device status
mchose-k87 settings get
# FN 快捷键和说明书
mchose-k87 fn list --mode windows
mchose-k87 manual --topic lighting

# 板载配置与自定义灯光方案
mchose-k87 profile list
mchose-k87 profile switch --slot 1
mchose-k87 scheme save --name office
mchose-k87 scheme apply --name office --dry-run
mchose-k87 scheme apply --name office

# 指示灯场景与 TTL
mchose-k87 indicator scene save --name busy --effect flow --color "#2563EB" --brightness 80 --speed 5
mchose-k87 indicator apply --name busy
mchose-k87 indicator apply --name busy --ttl 10s
mchose-k87 indicator status --json
mchose-k87 indicator off
mchose-k87 light status

# 背光灯：白色常亮 80%
mchose-k87 light set --zone backlight --effect solid --color white --brightness 80

# 指示灯：自定义紫色常亮 60%
mchose-k87 light set --zone indicator --color "#7A5CFF" --brightness 60

# 环绕灯：开启已经保存的七彩循环
mchose-k87 light use --zone ambient --effect rainbow

# 关闭或重新打开某个区域的总输出
mchose-k87 light off --zone indicator
mchose-k87 light on --zone indicator

# 将回报率从 1k 改为 2k（先预览）
mchose-k87 settings set --report-rate 2000 --dry-run --json
mchose-k87 settings set --report-rate 2000
```

所有修改都可以先预览：

```powershell
mchose-k87 light set --zone backlight --color blue --brightness 30 --dry-run --json
```

`--dry-run` 仍会执行只读查询以计算真实差异，但不会发送写入报告，并会列出计划中的每条 HID 报告、命令号与 sequence。

## 命令

| 命令 | 作用 |
| --- | --- |
| `doctor` | 检查版本、HID 后端、配置依赖、设备连接和只读协议响应 |
| `devices` | 列出匹配的厂商灯光 HID 接口 |
| `info` | 显示产品、固件版本、序列号、当前灯效与各区域总输出状态 |
| `device status` | 读取电池/充电、键盘与接收器固件、连接模式、配置槽位、滚轮模式和校准 RGB |
| `effects --zone <ZONE>` | 列出某个区域支持的灯效 ID、英文名和中文名 |
| `settings get` | 读取回报率、休眠、永不休眠、Win 锁和 Mac 模式 |
| `settings set ...` | 修改性能或系统设置，保留其他 profile 字段；支持 `--dry-run` |
| `fn list` | 查询 FN 系统、灯光、连接和 Windows/macOS 多媒体快捷键，可按模式与类别筛选 |
| `manual --topic <TOPIC>` | 返回内置 K87 V3 操作说明书；主题含 overview、connection、shortcuts、lighting、multimedia、power、driver、charging |
| `profile list` | 显示固定板载配置槽位与当前槽位 |
| `profile switch --slot <N>` | 切换板载配置；支持 `--dry-run` 与读回验证 |
| `scheme save/list/get/rename/delete/apply` | 管理并应用本地自定义灯光方案；保存三个灯区的完整状态，最多 27 个；删除必须加 `--yes` |
| `indicator set/apply/off/status/scene` | 只操作指示灯；定义用户场景；支持 `--ttl`，到期自动恢复七彩循环待机（亮度 50%、速度 3） |
| `light status [--zone]` | 读取当前生效灯效、参数和真实输出状态 |
| `light get --zone [--effect]` | 读取已经保存的灯效参数 |
| `light set --zone ...` | 修改参数并启用目标灯效；支持 `--dry-run` |
| `light use --zone --effect ...` | 启用已经保存的灯效，不修改其参数；支持 `--dry-run` |
| `light off --zone ...` | 只关闭该区域的总输出，不清空保存的参数；支持 `--dry-run` |
| `light on --zone ...` | 打开该区域总输出；支持 `--dry-run` |
| `completions <SHELL>` | 生成 bash、zsh、fish、PowerShell 或 Elvish 补全脚本 |

区域值：`backlight`（背光灯）、`indicator`（指示灯）、`ambient`（环绕灯）。也接受 `main`、`side`、`side2` 及部分中文别名。

颜色支持：

- `#RRGGBB` 或 `#RGB`
- 不带 `#` 的六位十六进制 RGB
- `red`、`green`、`blue`、`white`、`yellow`、`orange`、`purple`、`pink`、`cyan`、`magenta`、`warm_white`

完整参数：

```text
--color <COLOR>       自定义 RGB 颜色
--brightness <0..100> 亮度百分比
--speed <1..5>        动画速度档位
--direction <0..5>    原始方向值；不同灯效支持范围不同
--random-color        使用随机颜色模式，不能与 --color 同时使用
--dry-run             只输出计划报告，不写入键盘
```

`light set` 只修改明确传入的字段，其余字段从键盘读取后保留。省略 `--effect` 时修改当前生效灯效。

## 脚本与 AI Agent

### 输出流

- `stdout`：只输出主数据、JSON 信封、补全脚本或帮助
- `stderr`：错误、警告、`--verbose` HID 调试报告
- 非 TTY 输出不包含 ANSI 转义序列
- `NO_COLOR`、`FORCE_COLOR`、`TERM=dumb`、`CI=true` 与 `--no-color` 均按优先级处理
- 全程无交互提示，不会在管道或 CI 中等待输入

### JSON 成功信封

每个 `--json` 命令都使用同一外层结构，schema 版本为 `1.0`：

```json
{
  "status": "ok",
  "data": {},
  "warnings": [],
  "metadata": {
    "schema_version": "1.0",
    "duration_ms": 42
  }
}
```

写操作和 `--dry-run` 还会在顶层包含 `"dry_run": false` 或 `true`。`data.next_steps` 提供下一步可执行命令；`--fields` 可按顶层字段裁剪。

### JSON 错误信封

错误只写入 `stderr`，`stdout` 保持为空：

```json
{
  "status": "error",
  "error": {
    "code": "DEVICE_NOT_FOUND",
    "message": "no K87 V3 lighting HID interface was found (expected PID 0x1015)",
    "fix": "Connect the K87 V3 with its USB cable or 2.4G receiver, then run: mchose-k87 devices",
    "transient": false
  }
}
```

`transient: true` 表示重试可能成功，例如 HID 响应超时。

### 字段裁剪与 quiet

```powershell
# JSON 只保留 zone、effect_id、params、next_steps
mchose-k87 light status --zone indicator --json --fields zone,effect_id,params,next_steps

# 紧凑值输出：zone=effect_id:on/off
mchose-k87 light status --quiet

# 灯效英文名，每行一个
mchose-k87 effects --zone indicator --quiet
```

`--fields` 只支持 JSON 输出中的顶层字段；未知字段会返回 `INPUT_INVALID` 和可用字段列表。`--quiet` 与 `--json` 互斥。

### 机器可发现性

```powershell
mchose-k87 --help-json
mchose-k87 completions powershell
```

`--help-json` 使用同一成功信封，列出命令、全局参数、默认值、环境变量、退出码和示例。

## 环境变量与配置

优先级：命令行参数 > 环境变量 > 默认值。本工具不需要登录、token 或配置文件。

| 环境变量 | 作用 | 默认值 |
| --- | --- | --- |
| `MCHOSE_K87_PID` | 覆盖 USB PID，支持十进制或 `0x` 十六进制 | `0x1015` |
| `MCHOSE_K87_TIMEOUT_MS` | HID 响应超时，1..60000 ms | `1200` |
| `MCHOSE_K87_SCHEME_FILE` | 覆盖自定义灯光方案 JSON 文件路径 | `%APPDATA%\mchose-k87\schemes.json` |
| `MCHOSE_K87_CONFIG_DIR` | 覆盖自定义方案配置目录 | `%APPDATA%\mchose-k87` |
| `MCHOSE_K87_INDICATOR_SCENE_FILE` | 覆盖指示灯场景 JSON 文件 | `%APPDATA%\mchose-k87\indicator-scenes.json` |
| `MCHOSE_K87_INDICATOR_STATE_FILE` | 覆盖 TTL/revision 状态文件 | `%APPDATA%\mchose-k87\indicator-state.json` |
| `NO_COLOR` | 禁用颜色 | 未设置 |
| `FORCE_COLOR` | 即使在管道中也强制颜色 | 未设置 |
| `CI` | `true`/`1` 时禁用交互颜色 | 未设置 |
| `TERM` | `dumb` 时使用最小输出 | 平台默认 |

## 退出码

| 退出码 | 含义 |
| --- | --- |
| `0` | 成功，包括 `devices` 空列表和完成诊断的 `doctor` |
| `1` | 一般失败或 HID I/O 错误 |
| `2` | 参数、用法或输入错误 |
| `3` | 未找到键盘/设备 |
| `4` | 权限不足 |
| `75` | 临时超时，重试可能成功；JSON 中 `transient=true` |
| `76` | HID 协议响应异常 |
| `78` | 配置错误（保留） |
| `141` | stdout 管道被关闭，例如接到 `head` |

## 为什么需要两层状态

K87 V3 的灯光由两部分共同决定：

1. 每个灯效保存的参数：是否启用、亮度、速度、颜色、方向。
2. Profile 配置中的三路总输出位：背光灯、指示灯、环绕灯是否真正输出。

只写第一层时，参数读回完全正常，但灯可能不亮。Rust CLI 每次启用区域都会设置对应 profile 输出位，并在写入后重新读取参数、当前模式和输出位。`light off` 只清除总输出位，因此不会丢失颜色和亮度设置。

协议细节见 [docs/PROTOCOL.md](docs/PROTOCOL.md)。

网页版能力与 CLI 覆盖边界见 [docs/COVERAGE.md](docs/COVERAGE.md)。未覆盖的改键、高级键、宏、GIF、云端、色彩校准、音乐律动、固件升级和恢复出厂均记录了暂缓原因。

自定义方案是 CLI 管理的本地灯光快照，不会改写改键、宏或性能配置。板载配置只有键盘报告的固定槽位，可读取和切换；不支持凭空新增或删除硬件槽位。需要把当前板载配置保存成可反复应用、重命名和删除的灯光方案时，使用 `scheme save`。

### 指示灯 TTL

指示灯的灯光方式不做业务语义绑定。应用自己保存并使用场景，例如 `busy`、`message`、`error`。场景只保存颜色、亮度、速度、效果和开关。

```powershell
mchose-k87 indicator scene save --name message --effect breathing --color "#EC4899" --brightness 55 --speed 4
mchose-k87 indicator apply --name message --ttl 5s --json
```

规则：

- `--ttl` 可选；不传时状态一直保持，直到被覆盖或关闭。
- TTL 到期固定恢复内置 `standby`：七彩循环、速度 3、亮度 50%。
- 最后一次成功写入生效。
- 每次新写入都会递增 revision，使旧 TTL 失效；过期定时器不能覆盖更新的状态。
- TTL 由脱离终端的本地 worker 执行；无需保持当前命令窗口打开。
- 不实现 owner、优先级、场景冲突仲裁或历史恢复栈。

<a id="troubleshooting"></a>

## Troubleshooting

### 找不到设备

```powershell
mchose-k87 devices
mchose-k87 --json doctor
```

确认使用 USB 线或 2.4G 接收器，而不是蓝牙。退出可能占用接口的桌面版 M HUB 后重试。

### 参数显示开启但灯不亮

运行：

```powershell
mchose-k87 light status --zone backlight
```

检查 `zone_enabled` 和 `effective_enabled`。如果 `zone_enabled=false`：

```powershell
mchose-k87 light on --zone backlight
```

### 响应超时

```powershell
mchose-k87 --timeout-ms 3000 light status
```

### 需要查看原始 HID 帧

```powershell
mchose-k87 --verbose light status --zone indicator
```

调试报告只进入 `stderr`，不会污染 `--json` 的 `stdout`。

## 安全范围

这是基于 M HUB 网页版、公开缓存代码和实际设备响应实现的私有灯光协议。项目只实现：

- 读取灯光参数与 profile 状态
- 写入灯效参数和模式
- 切换三路灯光输出位
- 读取设备状态、固件与电池信息
- 写入已验证的回报率、休眠、Win 锁和 Mac 模式字段
- 切换键盘报告的固定板载配置槽位
- 在本地 JSON 文件中管理自定义灯光方案，并通过已验证的灯光写入协议应用

不实现固件升级、OTA、按键映射、宏、校准写入或任意原始写入命令。固件更新后私有协议可能变化。

## 开发

```powershell
cargo fmt --all -- --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test
cargo build --release --locked
```

发布二进制位于 `target\release\mchose-k87.exe`。`Makefile` 还提供 `make check`、`make test`、`make build` 和 `make install-local`。

测试分三层：

- `tests/protocol.rs`：抓包对照、校验和、profile 位、颜色解析
- `tests/device.rs`：模拟 HID 设备的写入、读回、dry-run、幂等与关闭语义
- `tests/cli.rs`：真实子进程测试帮助、JSON 信封、错误信封、退出码、字段裁剪和补全

## License

MIT
