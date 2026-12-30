use clap::ValueEnum;
use serde::Serialize;
use serde_json::json;

use crate::error::AppError;
use crate::output::Palette;
use crate::render::Rendered;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ManualTopic {
    All,
    Overview,
    Connection,
    Shortcuts,
    Lighting,
    Multimedia,
    Power,
    Driver,
    Charging,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ShortcutMode {
    All,
    Windows,
    Mac,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ShortcutCategory {
    All,
    System,
    Lighting,
    Connection,
    Multimedia,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct Shortcut {
    pub keys: &'static str,
    pub action: &'static str,
    pub category: &'static str,
    pub mode: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<&'static str>,
}

const fn shortcut(
    keys: &'static str,
    action: &'static str,
    category: &'static str,
    mode: &'static str,
    note: Option<&'static str>,
) -> Shortcut {
    Shortcut {
        keys,
        action,
        category,
        mode,
        note,
    }
}

pub const SHORTCUTS: &[Shortcut] = &[
    shortcut(
        "Fn + O",
        "切换到 Windows 系统",
        "system",
        "windows",
        Some("长按约 2 秒"),
    ),
    shortcut(
        "Fn + P",
        "切换到 macOS 系统",
        "system",
        "mac",
        Some("长按约 2 秒"),
    ),
    shortcut("Fn + Win", "锁定或解锁 Windows 键", "system", "all", None),
    shortcut(
        "Fn + B",
        "查看电量",
        "system",
        "all",
        Some("2.4G/无线未插线时；松开恢复灯效"),
    ),
    shortcut(
        "Fn + 左 Shift",
        "切换到充电显示状态",
        "system",
        "all",
        Some("充电时显示混彩跑马"),
    ),
    shortcut(
        "Fn + Esc",
        "恢复默认设置",
        "system",
        "all",
        Some("长按约 3 秒；会清除设置"),
    ),
    shortcut(
        "Fn + ] }",
        "循环切换灯光控制模式",
        "lighting",
        "all",
        Some("背光灯 → 指示灯 → 环绕灯"),
    ),
    shortcut("Fn + [ {", "切换灯效颜色", "lighting", "all", None),
    shortcut("Fn + \\ |", "切换灯光效果", "lighting", "all", None),
    shortcut("Fn + 右 Shift", "开启或关闭灯光", "lighting", "all", None),
    shortcut("Fn + ↑", "灯光亮度 +", "lighting", "all", None),
    shortcut("Fn + ↓", "灯光亮度 −", "lighting", "all", None),
    shortcut("Fn + →", "灯光速度 +", "lighting", "all", None),
    shortcut("Fn + ←", "灯光速度 −", "lighting", "all", None),
    shortcut(
        "Fn + 1 !",
        "长按配对/切换到蓝牙设备 1",
        "connection",
        "all",
        Some("B 模式；长按开始配对"),
    ),
    shortcut("Fn + 2 @", "切换到蓝牙设备 2", "connection", "all", None),
    shortcut("Fn + 3 #", "切换到蓝牙设备 3", "connection", "all", None),
    shortcut(
        "Fn + ~ `",
        "重新配对 2.4G 接收器",
        "connection",
        "all",
        Some("长按约 3 秒"),
    ),
    shortcut("Fn + F1", "屏幕亮度 −", "multimedia", "windows", None),
    shortcut("Fn + F2", "屏幕亮度 +", "multimedia", "windows", None),
    shortcut("Fn + F3", "转换窗口", "multimedia", "windows", None),
    shortcut("Fn + F4", "打开资源管理器", "multimedia", "windows", None),
    shortcut("Fn + F5", "无多媒体功能", "multimedia", "windows", None),
    shortcut("Fn + F6", "无多媒体功能", "multimedia", "windows", None),
    shortcut("Fn + F7", "上一曲", "multimedia", "windows", None),
    shortcut("Fn + F8", "播放/暂停", "multimedia", "windows", None),
    shortcut("Fn + F9", "下一曲", "multimedia", "windows", None),
    shortcut("Fn + F10", "静音", "multimedia", "windows", None),
    shortcut("Fn + F11", "音量 −", "multimedia", "windows", None),
    shortcut("Fn + F12", "音量 +", "multimedia", "windows", None),
    shortcut("Fn + F1", "屏幕亮度 −", "multimedia", "mac", None),
    shortcut("Fn + F2", "屏幕亮度 +", "multimedia", "mac", None),
    shortcut("Fn + F3", "转换窗口", "multimedia", "mac", None),
    shortcut("Fn + F4", "返回桌面", "multimedia", "mac", None),
    shortcut(
        "Fn + F5",
        "短按搜索 / 长按呼叫 Siri",
        "multimedia",
        "mac",
        None,
    ),
    shortcut("Fn + F6", "截屏", "multimedia", "mac", None),
    shortcut("Fn + F7", "上一曲", "multimedia", "mac", None),
    shortcut("Fn + F8", "播放/暂停", "multimedia", "mac", None),
    shortcut("Fn + F9", "下一曲", "multimedia", "mac", None),
    shortcut("Fn + F10", "静音", "multimedia", "mac", None),
    shortcut("Fn + F11", "音量 −", "multimedia", "mac", None),
    shortcut("Fn + F12", "音量 +", "multimedia", "mac", None),
];

const TOPICS: &[(ManualTopic, &str, &str)] = &[
    (
        ManualTopic::Overview,
        "产品概述与部件",
        "适用型号：MCHOSE K87 V3。\n\n主要部件：\n- Type-C 接口与模式切换开关：OFF（USB 有线）/ B（蓝牙）/ 2.4G\n- USB 接收器收纳槽\n- 音量滚轮：滚动调音量，按下静音\n- 右上角氛围灯、指示灯与 CAPS 大小写状态灯\n\n模式切换会改变连接方式；重新配对等操作不会自动备份当前灯光/改键配置。",
    ),
    (
        ManualTopic::Connection,
        "连接方式",
        "有线连接：\n1. 将模式开关拨到 OFF。\n2. 用 Type-C 线连接键盘和电脑 USB 端口。\n\n2.4G 连接：\n1. 将模式开关拨到 2.4G。\n2. 从收纳槽取出接收器并插入电脑 USB。\n3. 重新配对：长按 Fn + ~ 约 3 秒，指示灯快闪；接收器插入后指示灯恢复常态即配对成功。出厂默认已配对。\n\n蓝牙连接：\n1. 将模式开关拨到 B。\n2. 长按 Fn + 1! 开始配对，指示灯快闪。\n3. Fn + 1!、Fn + 2@、Fn + 3# 可切换三台蓝牙设备。\n\nM HUB 网页/客户端驱动当前不支持通过蓝牙连接；灯光 CLI 也只支持 USB/2.4G。",
    ),
    (
        ManualTopic::Lighting,
        "灯光快捷键与操作",
        "Fn + ] }：循环切换正在控制的灯区：背光灯、指示灯、环绕灯。\nFn + [ {：切换当前灯效的颜色。\nFn + \\ |：切换灯光效果。\nFn + 右 Shift：开启或关闭灯光。\nFn + ↑：亮度 +。\nFn + ↓：亮度 −。\nFn + →：灯光速度 +。\nFn + ←：灯光速度 −。\n\n说明：先按 Fn + ] } 选择要调整的灯区，再用颜色/效果/亮度/速度键调整该灯区。CLI 的 `mchose-k87 light ...` 命令可精确设置并在写入后读回校验。",
    ),
    (
        ManualTopic::Driver,
        "M HUB 驱动",
        "M HUB 网页版：https://www.mchose.com.cn\n在浏览器中打开，进入 M HUB WEB，允许浏览器访问 HID 设备并选择对应型号。\n\nM HUB 客户端：https://www.maicong.cn\n进入【驱动】下载 M HUB 客户端。PDF 说明书注明客户端支持 Windows 10 及以上；Win7 与 macOS 暂不支持客户端。\n\nCLI 说明：mchose-k87 是独立的本地命令行工具，不使用 M HUB 网页账号。",
    ),
    (
        ManualTopic::Power,
        "电源与电量查看",
        "低电量：指示灯红灯闪烁。\n\n2.4G/无线且未插入 USB 时，按 Fn + B 显示电量；松开后恢复灯效：\n- 满电时数字键 1! 到 0) 全亮绿灯。\n- 电量越低，绿灯数量越少。\n- 数字键 1!、2@ 为红灯时表示低电量。\n\n任何连接模式下，只要通过数据线连接电脑，键盘都会充电。\n充电中按 Fn + 左 Shift 可切换到充电显示：指示灯从左到右混彩跑马，充满后全亮绿灯 10 秒，再恢复充电前灯效。",
    ),
    (
        ManualTopic::Charging,
        "充电安全说明",
        "1. 建议仅使用电脑 USB 接口为键盘充电。\n2. 请勿使用快充手机充电器。\n3. 请勿使用劣质、非标准电源适配器。\n4. 请勿使用过压或过流电源适配器。\n5. 充电时远离高温设备。\n6. 长时间不使用时请关闭电源开关。\n\n以上充电说明同样适用于带充电功能的其他设备（键盘、鼠标、耳机、音箱等）。",
    ),
];

pub fn shortcut_data(mode: ShortcutMode, category: ShortcutCategory) -> Vec<&'static Shortcut> {
    SHORTCUTS
        .iter()
        .filter(|item| {
            mode == ShortcutMode::All
                || mode == ShortcutMode::Windows && matches!(item.mode, "all" | "windows")
                || mode == ShortcutMode::Mac && matches!(item.mode, "all" | "mac")
        })
        .filter(|item| {
            category == ShortcutCategory::All
                || category == ShortcutCategory::System && item.category == "system"
                || category == ShortcutCategory::Lighting && item.category == "lighting"
                || category == ShortcutCategory::Connection && item.category == "connection"
                || category == ShortcutCategory::Multimedia && item.category == "multimedia"
        })
        .collect()
}

pub fn render_shortcuts(
    mode: ShortcutMode,
    category: ShortcutCategory,
    palette: &Palette,
) -> Rendered {
    let items = shortcut_data(mode, category);
    let data = json!({
        "mode": mode,
        "category": category,
        "count": items.len(),
        "shortcuts": items,
        "source": "MCHOSE K87 V3 User's Manual (MCHOSE 20260310.pdf)",
    });
    let human = items
        .iter()
        .map(|item| {
            let mode = if item.mode == "all" {
                String::new()
            } else {
                format!(" [{}]", item.mode)
            };
            let note = item
                .note
                .map(|value| format!(" — {value}"))
                .unwrap_or_default();
            format!(
                "{:<18} {}{}{}",
                palette.bold(item.keys),
                item.action,
                mode,
                note
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    let quiet = items
        .iter()
        .map(|item| item.keys)
        .collect::<Vec<_>>()
        .join("\n");
    Rendered::new(
        data,
        human,
        quiet,
        vec![
            "Read the full manual: mchose-k87 manual --json".to_owned(),
            "Inspect current lighting: mchose-k87 light status --json".to_owned(),
        ],
    )
}

pub fn topic_text(topic: ManualTopic) -> Result<(&'static str, String), AppError> {
    if let Some((_, title, body)) = TOPICS.iter().find(|(candidate, _, _)| *candidate == topic) {
        return Ok((*title, (*body).to_owned()));
    }
    match topic {
        ManualTopic::Shortcuts => Ok(("FN 与多媒体快捷键", shortcuts_text())),
        ManualTopic::Multimedia => Ok((
            "多媒体按键",
            "Windows 模式下，Fn + F7..F12 为上一曲、播放/暂停、下一曲、静音、音量−、音量+；Fn + F1..F4 为屏幕亮度、转换窗口和资源管理器。\n\nMac 模式下，Fn + F4 返回桌面，Fn + F5 搜索/Siri，Fn + F6 截屏，Fn + F7..F12 为媒体和音量控制。\n\n运行 `mchose-k87 fn list --mode windows` 或 `--mode mac` 查看完整表格。".to_owned(),
        )),
        ManualTopic::All => {
            let mut output = String::new();
            for (candidate, title, body) in TOPICS {
                output.push_str(&format!("## {title}\n{body}\n\n"));
                if *candidate == ManualTopic::Connection {
                    output.push_str(&format!("## FN 与多媒体快捷键\n{}\n\n", shortcuts_text()));
                }
            }
            Ok(("MCHOSE K87 V3 使用说明书", output.trim_end().to_owned()))
        }
        _ => Err(AppError::input("unknown manual topic", "Run: mchose-k87 manual --help")),
    }
}

fn shortcuts_text() -> String {
    shortcut_data(ShortcutMode::All, ShortcutCategory::All)
        .into_iter()
        .map(|item| {
            let mode = if item.mode == "all" {
                String::new()
            } else {
                format!(" [{}]", item.mode)
            };
            let note = item
                .note
                .map(|value| format!("（{value}）"))
                .unwrap_or_default();
            format!("{}：{}{}{}", item.keys, item.action, mode, note)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn render_manual(topic: ManualTopic, palette: &Palette) -> Result<Rendered, AppError> {
    let (title, content) = topic_text(topic)?;
    let data = json!({
        "topic": topic,
        "title": title,
        "content": content,
        "source": {
            "document": "MCHOSE K87 V3 User's Manual",
            "file": "MCHOSE 20260310.pdf"
        }
    });
    Ok(Rendered::new(
        data,
        format!("{}\n\n{}", palette.bold(title), content),
        content.clone(),
        vec![
            "Query shortcuts: mchose-k87 fn list --json".to_owned(),
            "Try lighting commands: mchose-k87 light status --json".to_owned(),
        ],
    ))
}
