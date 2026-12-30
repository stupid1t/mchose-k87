use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::device::{Keyboard, PlannedReport, Transport};
use crate::error::AppError;
use crate::protocol::{CUSTOM_COLOR_INDEX, EffectParams, RANDOM_COLOR_INDEX, Zone};
use crate::render::Rendered;

const STORE_VERSION: u8 = 1;
const MAX_SCHEMES: usize = 27;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ZoneSnapshot {
    pub zone_enabled: bool,
    pub effect_id: u8,
    pub params: EffectParams,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LightingSnapshot {
    pub backlight: ZoneSnapshot,
    pub indicator: ZoneSnapshot,
    pub ambient: ZoneSnapshot,
}

impl LightingSnapshot {
    fn get(&self, zone: Zone) -> &ZoneSnapshot {
        match zone {
            Zone::Backlight => &self.backlight,
            Zone::Indicator => &self.indicator,
            Zone::Ambient => &self.ambient,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Scheme {
    pub name: String,
    pub lighting: LightingSnapshot,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SchemeStore {
    schema_version: u8,
    schemes: BTreeMap<String, Scheme>,
}

impl Default for SchemeStore {
    fn default() -> Self {
        Self {
            schema_version: STORE_VERSION,
            schemes: BTreeMap::new(),
        }
    }
}

pub fn scheme_file() -> Result<PathBuf, AppError> {
    if let Some(path) = env::var_os("MCHOSE_K87_SCHEME_FILE").filter(|value| !value.is_empty()) {
        return Ok(PathBuf::from(path));
    }
    if let Some(directory) = env::var_os("MCHOSE_K87_CONFIG_DIR").filter(|value| !value.is_empty())
    {
        return Ok(PathBuf::from(directory).join("schemes.json"));
    }
    if cfg!(windows) {
        if let Some(directory) = env::var_os("APPDATA").filter(|value| !value.is_empty()) {
            return Ok(PathBuf::from(directory)
                .join("mchose-k87")
                .join("schemes.json"));
        }
    } else if let Some(directory) = env::var_os("XDG_CONFIG_HOME").filter(|value| !value.is_empty())
    {
        return Ok(PathBuf::from(directory)
            .join("mchose-k87")
            .join("schemes.json"));
    }
    let home = env::var_os("HOME")
        .or_else(|| env::var_os("USERPROFILE"))
        .ok_or_else(|| {
            AppError::config(
                "cannot determine the user configuration directory",
                "Set MCHOSE_K87_CONFIG_DIR or MCHOSE_K87_SCHEME_FILE",
            )
        })?;
    Ok(PathBuf::from(home)
        .join(".config")
        .join("mchose-k87")
        .join("schemes.json"))
}

fn load_store(path: &Path) -> Result<SchemeStore, AppError> {
    if !path.exists() {
        return Ok(SchemeStore::default());
    }
    let text = fs::read_to_string(path).map_err(|error| {
        AppError::config(
            format!("cannot read scheme file {}: {error}", path.display()),
            "Fix file permissions or choose another path with MCHOSE_K87_SCHEME_FILE",
        )
    })?;
    let store: SchemeStore = serde_json::from_str(&text).map_err(|error| {
        AppError::config(
            format!("invalid scheme file {}: {error}", path.display()),
            format!(
                "Move or delete the corrupt file, then save schemes again: {}",
                path.display()
            ),
        )
    })?;
    if store.schema_version != STORE_VERSION {
        return Err(AppError::config(
            format!("unsupported scheme schema version {}", store.schema_version),
            "This build supports scheme schema version 1",
        ));
    }
    Ok(store)
}

fn save_store(path: &Path, store: &SchemeStore) -> Result<(), AppError> {
    let parent = path
        .parent()
        .filter(|value| !value.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(|error| {
        AppError::config(
            format!(
                "cannot create scheme directory {}: {error}",
                parent.display()
            ),
            "Choose a writable directory with MCHOSE_K87_SCHEME_FILE",
        )
    })?;
    let text = serde_json::to_string_pretty(store).map_err(|error| {
        AppError::config(
            format!("cannot serialize schemes: {error}"),
            "Report this as a CLI bug",
        )
    })?;
    let temporary = path.with_extension("json.tmp");
    let backup = path.with_extension("json.bak");
    fs::write(&temporary, text).map_err(|error| {
        AppError::config(
            format!(
                "cannot write temporary scheme file {}: {error}",
                temporary.display()
            ),
            "Choose a writable path with MCHOSE_K87_SCHEME_FILE",
        )
    })?;
    if path.exists() {
        if backup.exists() {
            fs::remove_file(&backup).map_err(|error| {
                AppError::config(
                    format!("cannot remove stale backup {}: {error}", backup.display()),
                    "Remove the backup file or choose a writable path",
                )
            })?;
        }
        fs::rename(path, &backup).map_err(|error| {
            AppError::config(
                format!("cannot back up scheme file {}: {error}", path.display()),
                "Close programs using the file and retry",
            )
        })?;
    }
    if let Err(error) = fs::rename(&temporary, path) {
        if backup.exists() {
            let _ = fs::rename(&backup, path);
        }
        return Err(AppError::config(
            format!("cannot replace scheme file {}: {error}", path.display()),
            "Close programs using the file and retry",
        ));
    }
    if backup.exists() {
        let _ = fs::remove_file(backup);
    }
    Ok(())
}

fn validate_name(name: &str) -> Result<String, AppError> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 40 || trimmed.chars().any(char::is_control) {
        return Err(AppError::input(
            format!("invalid scheme name '{name}'"),
            "Use 1..40 printable characters without control characters",
        ));
    }
    Ok(trimmed.to_owned())
}

pub fn capture<T: Transport>(keyboard: &mut Keyboard<T>) -> Result<LightingSnapshot, AppError> {
    let profile = keyboard.profile_config()?;
    let backlight = capture_zone(
        keyboard,
        Zone::Backlight,
        profile.active_effects().backlight,
        profile.zone_enabled(Zone::Backlight),
    )?;
    let indicator = capture_zone(
        keyboard,
        Zone::Indicator,
        profile.active_effects().indicator,
        profile.zone_enabled(Zone::Indicator),
    )?;
    let ambient = capture_zone(
        keyboard,
        Zone::Ambient,
        profile.active_effects().ambient,
        profile.zone_enabled(Zone::Ambient),
    )?;
    Ok(LightingSnapshot {
        backlight,
        indicator,
        ambient,
    })
}

fn capture_zone<T: Transport>(
    keyboard: &mut Keyboard<T>,
    zone: Zone,
    effect_id: u8,
    zone_enabled: bool,
) -> Result<ZoneSnapshot, AppError> {
    let params = keyboard.get_effect_params(zone, effect_id)?;
    Ok(ZoneSnapshot {
        zone_enabled,
        effect_id,
        params,
    })
}

#[derive(Debug, Clone, Serialize)]
pub struct SaveResult {
    pub name: String,
    pub store: String,
    pub updated: bool,
    pub scheme_count: usize,
    pub lighting: LightingSnapshot,
}

pub fn save<T: Transport>(keyboard: &mut Keyboard<T>, name: &str) -> Result<Rendered, AppError> {
    let name = validate_name(name)?;
    let path = scheme_file()?;
    let mut store = load_store(&path)?;
    let updated = store.schemes.contains_key(&name);
    if !updated && store.schemes.len() >= MAX_SCHEMES {
        return Err(AppError::conflict(
            format!("custom scheme limit reached ({MAX_SCHEMES})"),
            "Delete an old scheme with: mchose-k87 scheme delete --name <NAME>",
        ));
    }
    let lighting = capture(keyboard)?;
    store.schemes.insert(
        name.clone(),
        Scheme {
            name: name.clone(),
            lighting: lighting.clone(),
        },
    );
    save_store(&path, &store)?;
    let data = json!(SaveResult {
        name: name.clone(),
        store: path.display().to_string(),
        updated,
        scheme_count: store.schemes.len(),
        lighting
    });
    let action = if updated { "已更新" } else { "已保存" };
    Ok(Rendered::new(
        data,
        format!(
            "{action}自定义灯光方案「{name}」\n包含背光灯、指示灯、环绕灯的模式、颜色、亮度、速度、方向与总输出状态。\n配置文件: {}",
            path.display()
        ),
        name.clone(),
        vec![
            format!("Apply it later: mchose-k87 scheme apply --name '{name}'"),
            "List schemes: mchose-k87 scheme list --json".to_owned(),
        ],
    ))
}

pub fn list() -> Result<Rendered, AppError> {
    let path = scheme_file()?;
    let store = load_store(&path)?;
    let items = store.schemes.values().cloned().collect::<Vec<_>>();
    let count = items.len();
    let data = json!({"store": path.display().to_string(), "count": count, "limit": MAX_SCHEMES, "schemes": items});
    let human = if items.is_empty() {
        format!("暂无自定义灯光方案。\n配置文件: {}", path.display())
    } else {
        format!(
            "自定义灯光方案（{count}/{MAX_SCHEMES}）\n{}\n配置文件: {}",
            items
                .iter()
                .map(|scheme| format!("  {}", scheme.name))
                .collect::<Vec<_>>()
                .join("\n"),
            path.display()
        )
    };
    let quiet = items
        .iter()
        .map(|scheme| scheme.name.clone())
        .collect::<Vec<_>>()
        .join("\n");
    Ok(Rendered::new(
        data,
        human,
        quiet,
        vec![
            "Save current lighting: mchose-k87 scheme save --name office".to_owned(),
            "Preview applying a scheme: mchose-k87 scheme apply --name office --dry-run --json"
                .to_owned(),
        ],
    ))
}

pub fn get(name: &str) -> Result<Rendered, AppError> {
    let path = scheme_file()?;
    let store = load_store(&path)?;
    let scheme = store.schemes.get(name).ok_or_else(|| {
        AppError::not_found(
            format!("custom scheme '{name}' was not found"),
            "Run: mchose-k87 scheme list --json",
        )
    })?;
    let data = serde_json::to_value(scheme).map_err(|error| {
        AppError::config(
            format!("cannot serialize scheme: {error}"),
            "Report this as a CLI bug",
        )
    })?;
    let mut lines = vec![format!("自定义灯光方案「{}\"", scheme.name)];
    for zone in Zone::ALL {
        let snapshot = scheme.lighting.get(zone);
        lines.push(format!(
            "{}: {} · {} · 亮度 {}% · {}{}",
            zone.label(),
            zone.find_effect(snapshot.effect_id)
                .map_or("未知灯效", |effect| effect.label),
            if snapshot.zone_enabled && snapshot.params.enabled && snapshot.params.brightness > 0 {
                "开启"
            } else {
                "关闭"
            },
            snapshot.params.brightness,
            color_text(snapshot.params),
            speed_text(snapshot.params)
        ));
    }
    Ok(Rendered::new(
        data,
        lines.join("\n"),
        scheme.name.clone(),
        vec![format!(
            "Apply it: mchose-k87 scheme apply --name '{}'",
            scheme.name
        )],
    ))
}

pub fn delete(name: &str) -> Result<Rendered, AppError> {
    let path = scheme_file()?;
    let mut store = load_store(&path)?;
    let removed = store.schemes.remove(name).ok_or_else(|| {
        AppError::not_found(
            format!("custom scheme '{name}' was not found"),
            "Run: mchose-k87 scheme list --json",
        )
    })?;
    save_store(&path, &store)?;
    let data = json!({"deleted": removed.name, "store": path.display().to_string(), "remaining": store.schemes.len()});
    Ok(Rendered::new(
        data,
        format!(
            "已删除自定义灯光方案「{name}」\n剩余 {} 个方案",
            store.schemes.len()
        ),
        removed.name,
        vec!["List remaining schemes: mchose-k87 scheme list --json".to_owned()],
    ))
}

pub fn rename(old_name: &str, new_name: &str) -> Result<Rendered, AppError> {
    let new_name = validate_name(new_name)?;
    if old_name == new_name {
        return get(old_name);
    }
    let path = scheme_file()?;
    let mut store = load_store(&path)?;
    if store.schemes.contains_key(&new_name) {
        return Err(AppError::conflict(
            format!("custom scheme '{new_name}' already exists"),
            "Choose another name or delete the existing scheme first",
        ));
    }
    let mut scheme = store.schemes.remove(old_name).ok_or_else(|| {
        AppError::not_found(
            format!("custom scheme '{old_name}' was not found"),
            "Run: mchose-k87 scheme list --json",
        )
    })?;
    scheme.name = new_name.clone();
    store.schemes.insert(new_name.clone(), scheme);
    save_store(&path, &store)?;
    let data =
        json!({"previous_name": old_name, "name": new_name, "store": path.display().to_string()});
    Ok(Rendered::new(
        data,
        format!("已将方案「{old_name}」重命名为「{new_name}」"),
        new_name.clone(),
        vec![format!(
            "Apply it: mchose-k87 scheme apply --name '{new_name}'"
        )],
    ))
}

#[derive(Debug, Clone, Serialize)]
pub struct ZoneApplyResult {
    pub zone: Zone,
    pub changed: bool,
    pub effect_id: u8,
    pub effective_enabled: bool,
    pub planned_reports: Vec<PlannedReport>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ApplyResult {
    pub name: String,
    pub dry_run: bool,
    pub changed: bool,
    pub zones: Vec<ZoneApplyResult>,
}

pub fn apply<T: Transport>(
    keyboard: &mut Keyboard<T>,
    name: &str,
    dry_run: bool,
) -> Result<Rendered, AppError> {
    let path = scheme_file()?;
    let store = load_store(&path)?;
    let scheme = store.schemes.get(name).ok_or_else(|| {
        AppError::not_found(
            format!("custom scheme '{name}' was not found"),
            "Run: mchose-k87 scheme list --json",
        )
    })?;
    let mut zones = Vec::new();
    for zone in Zone::ALL {
        let snapshot = scheme.lighting.get(zone);
        let effect = zone.resolve_effect(snapshot.effect_id.to_string().as_str())?;
        let applied = keyboard.apply_effect_with_output(
            zone,
            effect,
            snapshot.params,
            snapshot.zone_enabled,
            dry_run,
        )?;
        let planned = applied.planned_reports;
        let changed = applied.changed;
        let effective_enabled =
            snapshot.zone_enabled && snapshot.params.enabled && snapshot.params.brightness > 0;
        zones.push(ZoneApplyResult {
            zone,
            changed,
            effect_id: snapshot.effect_id,
            effective_enabled,
            planned_reports: planned,
        });
    }
    let changed = zones.iter().any(|zone| zone.changed);
    let result = ApplyResult {
        name: scheme.name.clone(),
        dry_run,
        changed,
        zones,
    };
    let data = serde_json::to_value(&result).map_err(|error| {
        AppError::config(
            format!("cannot serialize apply result: {error}"),
            "Report this as a CLI bug",
        )
    })?;
    let state = if dry_run && changed {
        "计划应用方案（未写入键盘）"
    } else if dry_run {
        "方案已经生效（未写入键盘）"
    } else if changed {
        "已应用方案"
    } else {
        "方案已经生效，无需修改"
    };
    let mut lines = vec![format!("{}「{}」", state, scheme.name)];
    for zone in &result.zones {
        lines.push(format!(
            "  {}: {} · {} · 变更={}",
            zone.zone.label(),
            zone.effect_id,
            if zone.effective_enabled {
                "开启"
            } else {
                "关闭"
            },
            zone.changed
        ));
        if dry_run {
            for report in &zone.planned_reports {
                lines.push(format!(
                    "    {} {} sequence {}",
                    report.command, report.action, report.sequence
                ));
            }
        }
    }
    let mut rendered = Rendered::new(
        data,
        lines.join("\n"),
        scheme.name.clone(),
        vec![
            "Verify lighting: mchose-k87 light status --json".to_owned(),
            "List other schemes: mchose-k87 scheme list --json".to_owned(),
        ],
    );
    rendered.dry_run = Some(dry_run);
    Ok(rendered)
}

fn color_text(params: EffectParams) -> String {
    if params.color_index == CUSTOM_COLOR_INDEX {
        format!("颜色 {}", params.color())
    } else if params.color_index == RANDOM_COLOR_INDEX {
        "随机颜色".to_owned()
    } else {
        format!("预设色 #{}", params.color_index)
    }
}

fn speed_text(params: EffectParams) -> String {
    format!("速度 {}/5 档", params.speed())
}
