use serde_json::{Value, json};

use crate::device::{
    DeviceStatus, DisableResult, InterfaceInfo, MutationResult, ParamsView, ProfileSlotInfo,
    ProfileSwitchResult, SettingsMutation, SettingsView, StatusResult,
};
use crate::output::{Palette, Warning};
use crate::protocol::{EffectDefinition, EffectParams, ProfileConfig, RANDOM_COLOR_INDEX, Zone};

pub struct Rendered {
    pub data: Value,
    pub human: String,
    pub quiet: String,
    pub warnings: Vec<Warning>,
    pub next_steps: Vec<String>,
    pub dry_run: Option<bool>,
}

impl Rendered {
    pub fn new(data: Value, human: String, quiet: String, next_steps: Vec<String>) -> Self {
        Self {
            data,
            human,
            quiet,
            warnings: Vec::new(),
            next_steps,
            dry_run: None,
        }
    }
}

pub fn devices(items: &[InterfaceInfo], palette: &Palette) -> Rendered {
    let mut rendered = Rendered::new(
        serde_json::to_value(items).expect("interface info is serializable"),
        if items.is_empty() {
            "No supported K87 V3 lighting interface was found.".to_owned()
        } else {
            items
                .iter()
                .map(|item| {
                    format!(
                        "{} {} | {}:{} | serial {} | HID {}:{} | interface {}",
                        palette.green("●"),
                        palette.bold(&item.product),
                        item.vendor_id,
                        item.product_id,
                        item.serial,
                        item.usage_page,
                        item.usage,
                        item.interface
                    )
                })
                .collect::<Vec<_>>()
                .join("\n")
        },
        items
            .iter()
            .map(|item| item.serial.clone())
            .collect::<Vec<_>>()
            .join("\n"),
        if items.is_empty() {
            vec!["Connect USB/2.4G, then run: mchose-k87 devices".to_owned()]
        } else {
            vec![
                "Inspect active lighting: mchose-k87 info".to_owned(),
                "List indicator effects: mchose-k87 effects --zone indicator".to_owned(),
            ]
        },
    );
    if items.is_empty() {
        rendered.warnings.push(Warning {
            code: "DEVICE_NOT_FOUND",
            message: "No supported K87 V3 vendor lighting interface is connected.".to_owned(),
            fix: "Use USB or the 2.4G receiver; Bluetooth does not expose this interface."
                .to_owned(),
        });
    }
    rendered
}

pub fn info(interface: &InterfaceInfo, profile: ProfileConfig, palette: &Palette) -> Rendered {
    let active = Zone::ALL
        .iter()
        .map(|zone| {
            let effect_id = profile.active_effects().get(*zone);
            let effect = zone.find_effect(effect_id);
            json!({
                "zone": zone.name(),
                "zone_label": zone.label(),
                "enabled": profile.zone_enabled(*zone),
                "effect_id": effect_id,
                "effect_name": effect.map(|item| item.name),
                "effect_label": effect.map(|item| item.label),
            })
        })
        .collect::<Vec<_>>();
    let data = json!({
        "product": interface.product,
        "manufacturer": interface.manufacturer,
        "vendor_id": interface.vendor_id,
        "product_id": interface.product_id,
        "serial": interface.serial,
        "firmware_release": interface.firmware_release,
        "usage_page": interface.usage_page,
        "usage": interface.usage,
        "interface": interface.interface,
        "active_effects": active,
    });
    let mut human = vec![
        format!(
            "{} · firmware {} · serial {}",
            palette.bold(&interface.product),
            interface.firmware_release,
            interface.serial
        ),
        format!(
            "HID {}:{} · vendor lighting {}:{}",
            interface.vendor_id, interface.product_id, interface.usage_page, interface.usage
        ),
        String::new(),
    ];
    for zone in Zone::ALL {
        let effect_id = profile.active_effects().get(zone);
        let effect = zone.find_effect(effect_id);
        human.push(format!(
            "{}: {} · {}",
            zone.label(),
            effect_title(zone, effect, effect_id),
            state_text(profile.zone_enabled(zone), palette)
        ));
    }
    Rendered::new(
        data,
        human.join("\n"),
        interface.serial.clone(),
        vec![
            "Inspect saved parameters: mchose-k87 light status".to_owned(),
            "Preview a change: mchose-k87 light set --zone indicator --color red --brightness 50 --dry-run".to_owned(),
        ],
    )
}

pub fn device_status(status: &DeviceStatus, palette: &Palette) -> Rendered {
    let data = serde_json::to_value(status).expect("device status is serializable");
    let charging = match status.battery.charging_status.as_str() {
        "charging" => "充电中",
        "full" => "已充满",
        "not_charging" => "未充电",
        _ => "充电状态未知",
    };
    let connection = match status.connection.as_str() {
        "wired" => "USB 有线",
        "wireless_2_4g" => "2.4G 无线",
        _ => "未知",
    };
    let human = [
        palette.bold(&status.product),
        format!(
            "电池: {}% · {} · 连接: {}",
            status.battery.percent, charging, connection
        ),
        format!(
            "固件: 键盘 V{} · 接收器 V{}",
            status.firmware.keyboard, status.firmware.receiver
        ),
        format!(
            "板载配置: 当前槽位 {} · 共 {} 个 · 顺序 {}",
            status.profile.active_index,
            status.profile.onboard_count,
            status
                .profile
                .order
                .iter()
                .map(u8::to_string)
                .collect::<Vec<_>>()
                .join(",")
        ),
        format!(
            "滚轮模式: {} · 游戏安全模式: {} · 校准 RGB: {}, {}, {}",
            status.wheel_key_mode,
            status.game_safe_mode,
            status.calibration_rgb[0],
            status.calibration_rgb[1],
            status.calibration_rgb[2]
        ),
    ]
    .join("\n");
    Rendered::new(
        data,
        human,
        format!("battery={}%", status.battery.percent),
        vec![
            "Read performance settings: mchose-k87 settings get --json".to_owned(),
            "Inspect active lighting: mchose-k87 info --json".to_owned(),
        ],
    )
}

pub fn settings(view: &SettingsView, palette: &Palette) -> Rendered {
    let data = serde_json::to_value(view).expect("settings are serializable");
    Rendered::new(
        data,
        settings_human(view, palette),
        format!("report_rate={}Hz", view.report_rate_hz),
        vec![
            "Preview a report-rate change: mchose-k87 settings set --report-rate 2000 --dry-run --json".to_owned(),
            "Read device status: mchose-k87 device status --json".to_owned(),
        ],
    )
}

pub fn settings_mutation(result: &SettingsMutation, palette: &Palette) -> Rendered {
    let data = serde_json::to_value(result).expect("settings mutation is serializable");
    let state = if result.dry_run {
        "计划变更（未写入键盘）"
    } else if result.changed {
        "已应用"
    } else {
        "无需修改"
    };
    let mut lines = vec![
        format!("{} {}", palette.bold(state), "性能与系统设置"),
        settings_human(&result.settings, palette),
    ];
    if result.dry_run && !result.planned_reports.is_empty() {
        lines.push("Planned HID reports:".to_owned());
        for (index, report) in result.planned_reports.iter().enumerate() {
            lines.push(format!(
                "  {}. {:<22} command {} sequence {:>3}  {}",
                index + 1,
                report.action,
                report.command,
                report.sequence,
                report.report
            ));
        }
    }
    let mut rendered = Rendered::new(
        data,
        lines.join("\n"),
        format!("report_rate={}Hz", result.settings.report_rate_hz),
        vec![
            "Verify settings: mchose-k87 settings get --json".to_owned(),
            "Check device status: mchose-k87 device status --json".to_owned(),
        ],
    );
    rendered.dry_run = Some(result.dry_run);
    rendered
}

pub fn profiles(info: &ProfileSlotInfo, palette: &Palette) -> Rendered {
    let data = serde_json::to_value(info).expect("profile slots are serializable");
    let mut lines = vec![palette.bold(&format!("板载配置（共 {} 个）", info.onboard_count))];
    for slot in 0..info.onboard_count {
        let marker = if slot == info.active_index {
            palette.green("● 当前")
        } else {
            palette.dim("○")
        };
        lines.push(format!("  {marker}  槽位 {slot}"));
    }
    Rendered::new(
        data,
        lines.join("\n"),
        info.active_index.to_string(),
        vec![
            format!(
                "Preview switching: mchose-k87 profile switch --slot {} --dry-run --json",
                if info.active_index == 0 {
                    1 % info.onboard_count.max(1)
                } else {
                    0
                }
            ),
            "Save current lighting as a custom scheme: mchose-k87 scheme save --name office"
                .to_owned(),
        ],
    )
}

pub fn profile_switch(result: &ProfileSwitchResult, palette: &Palette) -> Rendered {
    let data = serde_json::to_value(result).expect("profile switch result is serializable");
    let state = if result.dry_run && result.changed {
        "计划切换（未写入键盘）"
    } else if result.dry_run {
        "已经处于该板载配置（未写入）"
    } else if result.changed {
        "已切换板载配置"
    } else {
        "已经是当前板载配置"
    };
    let mut lines = vec![format!(
        "{} {}",
        palette.bold(state),
        format!("板载槽位 {} → {}", result.previous_slot, result.active_slot)
    )];
    if result.dry_run && !result.planned_reports.is_empty() {
        for report in &result.planned_reports {
            lines.push(format!(
                "Planned HID report: {} {}",
                report.command, report.report
            ));
        }
    }
    let mut rendered = Rendered::new(
        data,
        lines.join("\n"),
        result.active_slot.to_string(),
        vec![
            "Verify slot: mchose-k87 profile list --json".to_owned(),
            "Inspect lighting in this slot: mchose-k87 light status --json".to_owned(),
        ],
    );
    rendered.dry_run = Some(result.dry_run);
    rendered
}

fn settings_human(view: &SettingsView, palette: &Palette) -> String {
    let sleep = if view.never_sleep {
        "永不休眠".to_owned()
    } else {
        format!("{} 分钟", view.sleep_minutes)
    };
    let toggle = |enabled: bool| {
        if enabled {
            palette.green("开启")
        } else {
            palette.dim("关闭")
        }
    };
    format!(
        "回报率: {} Hz\n休眠: {}\nWin 键锁定: {}\nMac 模式: {}",
        view.report_rate_hz,
        sleep,
        toggle(view.win_lock),
        toggle(view.mac_mode)
    )
}

pub fn effects(zone: Zone) -> Rendered {
    let data = json!({
        "zone": zone.name(),
        "zone_label": zone.label(),
        "effects": zone.effects(),
    });
    let human = format!(
        "{}可用灯效：\n{}",
        zone.label(),
        zone.effects()
            .iter()
            .map(|effect| format!("  {:>2}  {:<20} {}", effect.id, effect.name, effect.label))
            .collect::<Vec<_>>()
            .join("\n")
    );
    Rendered::new(
        data,
        human,
        zone.effects()
            .iter()
            .map(|effect| effect.name)
            .collect::<Vec<_>>()
            .join("\n"),
        vec![format!(
            "Apply an effect: mchose-k87 light set --zone {} --effect {} --color red --brightness 50",
            zone.name(),
            zone.effects()[0].name
        )],
    )
}

pub fn statuses(results: &[StatusResult], palette: &Palette) -> Rendered {
    let data = Value::Array(results.iter().map(status_value).collect());
    let human = results
        .iter()
        .map(|result| status_human(result, palette))
        .collect::<Vec<_>>()
        .join("\n\n");
    let quiet = results
        .iter()
        .map(|result| {
            format!(
                "{}={}:{}",
                result.zone.name(),
                result.effect_id,
                if result.params.enabled { "on" } else { "off" }
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    let zone = results
        .first()
        .map_or("indicator", |result| result.zone.name());
    Rendered::new(
        data,
        human,
        quiet,
        vec![
            format!("Change brightness: mchose-k87 light set --zone {zone} --brightness 60"),
            format!(
                "Preview a color change: mchose-k87 light set --zone {zone} --color red --brightness 50 --dry-run"
            ),
        ],
    )
}

fn status_value(result: &StatusResult) -> Value {
    json!({
        "zone": result.zone.name(),
        "zone_label": result.zone.label(),
        "effect_id": result.effect_id,
        "effect": result.effect,
        "zone_enabled": result.zone_enabled,
        "effective_enabled": result.params.enabled,
        "params": result.params,
        "active": result.active,
    })
}

fn status_human(result: &StatusResult, palette: &Palette) -> String {
    let title = effect_title(result.zone, result.effect, result.effect_id);
    format!(
        "{}: {} · {}\n  {}",
        result.zone.label(),
        title,
        state_text(result.params.enabled, palette),
        params_summary(&result.params)
    )
}

pub fn get(
    zone: Zone,
    effect: EffectDefinition,
    params: EffectParams,
    palette: &Palette,
) -> Rendered {
    let view = ParamsView::from_params(params, params.enabled);
    let data = json!({
        "zone": zone.name(),
        "zone_label": zone.label(),
        "effect_id": effect.id,
        "effect": effect,
        "params": view,
    });
    let human = format!(
        "{}: {} · {}\n  {}",
        zone.label(),
        effect_title(zone, Some(effect), effect.id),
        state_text(params.enabled, palette),
        params_summary(&view)
    );
    let quiet = if let Some(color) = &view.color {
        color.clone()
    } else {
        view.brightness.to_string()
    };
    Rendered::new(
        data,
        human,
        quiet,
        vec![format!(
            "Activate this saved effect: mchose-k87 light use --zone {} --effect {}",
            zone.name(),
            effect.name
        )],
    )
}

pub fn mutation(result: &MutationResult, palette: &Palette) -> Rendered {
    let mut data = serde_json::to_value(result).expect("mutation result is serializable");
    if let Some(object) = data.as_object_mut() {
        object.insert("zone_label".to_owned(), json!(result.zone.label()));
    }
    let state = if result.dry_run {
        "计划变更（未写入键盘）"
    } else if result.changed {
        "已应用"
    } else {
        "无需修改"
    };
    let mut lines = vec![
        format!(
            "{} {}",
            palette.bold(state),
            format!(
                "{} / {}",
                result.zone.label(),
                effect_title(result.zone, Some(result.effect), result.effect.id)
            )
        ),
        format!("  {}", params_summary(&result.params)),
    ];
    if result.dry_run && !result.planned_reports.is_empty() {
        lines.push(String::new());
        lines.push("Planned HID reports:".to_owned());
        for (index, report) in result.planned_reports.iter().enumerate() {
            lines.push(format!(
                "  {}. {:<22} command {} sequence {:>3}  {}",
                index + 1,
                report.action,
                report.command,
                report.sequence,
                report.report
            ));
        }
    }
    let quiet = format!(
        "{}={}:{}",
        result.zone.name(),
        result.effect.id,
        if result.enabled { "on" } else { "off" }
    );
    let mut rendered = Rendered::new(
        data,
        lines.join("\n"),
        quiet,
        vec![
            format!(
                "Verify device state: mchose-k87 light status --zone {}",
                result.zone.name()
            ),
            format!(
                "Turn this zone off: mchose-k87 light off --zone {}",
                result.zone.name()
            ),
        ],
    );
    rendered.dry_run = Some(result.dry_run);
    rendered
}

pub fn disable(result: &DisableResult, palette: &Palette) -> Rendered {
    let mut data = serde_json::to_value(result).expect("disable result is serializable");
    if let Some(object) = data.as_object_mut() {
        object.insert("zone_label".to_owned(), json!(result.zone.label()));
    }
    let state = if result.dry_run && result.changed {
        "计划关闭（未写入键盘）"
    } else if result.dry_run {
        "已经是关闭状态（未写入）"
    } else if result.changed {
        "已关闭"
    } else {
        "已经是关闭状态"
    };
    let mut lines = vec![format!("{} {}", palette.bold(state), result.zone.label())];
    if result.dry_run && !result.planned_reports.is_empty() {
        lines.push("Planned HID reports:".to_owned());
        for (index, report) in result.planned_reports.iter().enumerate() {
            lines.push(format!(
                "  {}. {:<22} command {} sequence {:>3}  {}",
                index + 1,
                report.action,
                report.command,
                report.sequence,
                report.report
            ));
        }
    }
    let quiet = format!("{}={}:off", result.zone.name(), result.effect_id);
    let mut rendered = Rendered::new(
        data,
        lines.join("\n"),
        quiet,
        vec![format!(
            "Turn it back on: mchose-k87 light on --zone {}",
            result.zone.name()
        )],
    );
    rendered.dry_run = Some(result.dry_run);
    rendered
}

pub fn params_summary(params: &ParamsView) -> String {
    let color = if let Some(color) = &params.color {
        format!("自定义 {color}")
    } else if params.color_index == RANDOM_COLOR_INDEX {
        "随机颜色".to_owned()
    } else {
        format!("预设色 #{}", params.color_index)
    };
    format!(
        "亮度 {}% · 速度 {}/5 档 · {} · 方向值 {}",
        params.brightness, params.speed, color, params.direction
    )
}

fn effect_title(zone: Zone, effect: Option<EffectDefinition>, effect_id: u8) -> String {
    if let Some(effect) = effect {
        format!("{} ({}, ID {})", effect.label, effect.name, effect.id)
    } else if let Some(effect) = zone.find_effect(effect_id) {
        format!("{} ({}, ID {})", effect.label, effect.name, effect.id)
    } else {
        format!("未知灯效 (ID {effect_id})")
    }
}

fn state_text(enabled: bool, palette: &Palette) -> String {
    if enabled {
        palette.green("开启")
    } else {
        palette.dim("关闭")
    }
}
