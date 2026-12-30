use std::collections::BTreeMap;
use std::env;
use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use clap::ValueEnum;
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::device::{Keyboard, PlannedReport, Transport};
use crate::error::AppError;
use crate::protocol::{
    CUSTOM_COLOR_INDEX, EffectDefinition, EffectParams, RANDOM_COLOR_INDEX, Zone, parse_color,
};
use crate::render::Rendered;

const SCENE_STORE_VERSION: u8 = 1;
const ARBITER_STATE_VERSION: u8 = 1;
const WORKER_GRACE: Duration = Duration::from_secs(30);
const STANDBY_BRIGHTNESS: u8 = 50;
const STANDBY_SPEED: u8 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IndicatorEffect {
    Solid,
    Breathing,
    Flow,
    Rainbow,
}

impl IndicatorEffect {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Solid => "solid",
            Self::Breathing => "breathing",
            Self::Flow => "flow",
            Self::Rainbow => "rainbow",
        }
    }

    pub const fn definition(self) -> EffectDefinition {
        match self {
            Self::Solid => EffectDefinition {
                id: 3,
                name: "solid",
                label: "常亮",
            },
            Self::Breathing => EffectDefinition {
                id: 4,
                name: "breathing",
                label: "呼吸",
            },
            Self::Flow => EffectDefinition {
                id: 1,
                name: "flow",
                label: "流光",
            },
            Self::Rainbow => EffectDefinition {
                id: 2,
                name: "rainbow",
                label: "七彩循环",
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum IndicatorDefinition {
    Off,
    On {
        effect: IndicatorEffect,
        color: Option<String>,
        brightness: u8,
        speed: u8,
    },
}

impl IndicatorDefinition {
    pub fn build(
        effect: IndicatorEffect,
        color: Option<&str>,
        brightness: u8,
        speed: u8,
    ) -> Result<Self, AppError> {
        if !(1..=100).contains(&brightness) {
            return Err(AppError::input(
                "indicator brightness must be 1..100",
                "Use --brightness 1..100",
            ));
        }
        if !(1..=5).contains(&speed) {
            return Err(AppError::input(
                "indicator speed must be 1..5",
                "Use --speed 1..5",
            ));
        }
        if effect == IndicatorEffect::Rainbow {
            return Ok(Self::On {
                effect,
                color: None,
                brightness,
                speed,
            });
        }
        let rgb = parse_color(color.unwrap_or("#FFFFFF"))?;
        Ok(Self::On {
            effect,
            color: Some(format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2])),
            brightness,
            speed,
        })
    }

    pub fn params(&self) -> Option<EffectParams> {
        let Self::On {
            effect,
            color,
            brightness,
            speed,
        } = self
        else {
            return None;
        };
        let (color_index, red, green, blue) = if *effect == IndicatorEffect::Rainbow {
            (RANDOM_COLOR_INDEX, 255, 0, 0)
        } else {
            let rgb = parse_color(color.as_deref().unwrap_or("#FFFFFF")).unwrap_or([255, 255, 255]);
            (CUSTOM_COLOR_INDEX, rgb[0], rgb[1], rgb[2])
        };
        Some(EffectParams {
            enabled: true,
            brightness: *brightness,
            speed_raw: speed.saturating_sub(1),
            color_index,
            direction: 0,
            red,
            green,
            blue,
        })
    }

    pub fn summary(&self) -> String {
        match self {
            Self::Off => "熄灭".to_owned(),
            Self::On {
                effect,
                color,
                brightness,
                speed,
            } => {
                let color = color.as_deref().unwrap_or("七彩");
                format!(
                    "{} · {} · 亮度 {}% · 速度 {}/5 档",
                    effect.definition().label,
                    color,
                    brightness,
                    speed
                )
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct IndicatorScene {
    name: String,
    definition: IndicatorDefinition,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SceneStore {
    schema_version: u8,
    scenes: BTreeMap<String, IndicatorScene>,
}

impl Default for SceneStore {
    fn default() -> Self {
        Self {
            schema_version: SCENE_STORE_VERSION,
            scenes: BTreeMap::new(),
        }
    }
}

fn config_dir() -> Result<PathBuf, AppError> {
    if let Some(directory) = env::var_os("MCHOSE_K87_CONFIG_DIR").filter(|value| !value.is_empty())
    {
        return Ok(PathBuf::from(directory));
    }
    if cfg!(windows) {
        if let Some(directory) = env::var_os("APPDATA").filter(|value| !value.is_empty()) {
            return Ok(PathBuf::from(directory).join("mchose-k87"));
        }
    }
    if let Some(directory) = env::var_os("XDG_CONFIG_HOME").filter(|value| !value.is_empty()) {
        return Ok(PathBuf::from(directory).join("mchose-k87"));
    }
    let home = env::var_os("HOME")
        .or_else(|| env::var_os("USERPROFILE"))
        .ok_or_else(|| {
            AppError::config(
                "cannot determine the user configuration directory",
                "Set MCHOSE_K87_CONFIG_DIR",
            )
        })?;
    Ok(PathBuf::from(home).join(".config").join("mchose-k87"))
}

fn scene_file() -> Result<PathBuf, AppError> {
    if let Some(path) =
        env::var_os("MCHOSE_K87_INDICATOR_SCENE_FILE").filter(|value| !value.is_empty())
    {
        return Ok(PathBuf::from(path));
    }
    Ok(config_dir()?.join("indicator-scenes.json"))
}

fn arbiter_file() -> Result<PathBuf, AppError> {
    if let Some(path) =
        env::var_os("MCHOSE_K87_INDICATOR_STATE_FILE").filter(|value| !value.is_empty())
    {
        return Ok(PathBuf::from(path));
    }
    Ok(config_dir()?.join("indicator-state.json"))
}

fn load_json<T: for<'de> Deserialize<'de> + Default>(path: &Path) -> Result<T, AppError> {
    if !path.exists() {
        return Ok(T::default());
    }
    let text = fs::read_to_string(path).map_err(|error| {
        AppError::config(
            format!("cannot read {}: {error}", path.display()),
            "Fix file permissions or set an explicit path through an environment variable",
        )
    })?;
    serde_json::from_str(&text).map_err(|error| {
        AppError::config(
            format!("invalid JSON in {}: {error}", path.display()),
            format!("Move or repair the file: {}", path.display()),
        )
    })
}

fn save_json_atomic<T: Serialize>(path: &Path, value: &T) -> Result<(), AppError> {
    let parent = path
        .parent()
        .filter(|value| !value.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(|error| {
        AppError::config(
            format!("cannot create directory {}: {error}", parent.display()),
            "Set MCHOSE_K87_CONFIG_DIR to a writable directory",
        )
    })?;
    let text = serde_json::to_string_pretty(value).map_err(|error| {
        AppError::config(
            format!("cannot serialize state: {error}"),
            "Report this as a CLI bug",
        )
    })?;
    let temporary = path.with_extension("tmp");
    fs::write(&temporary, text).map_err(|error| {
        AppError::config(
            format!("cannot write {}: {error}", temporary.display()),
            "Set MCHOSE_K87_CONFIG_DIR to a writable directory",
        )
    })?;
    if path.exists() {
        let _ = fs::remove_file(path);
    }
    fs::rename(&temporary, path).map_err(|error| {
        AppError::config(
            format!("cannot replace {}: {error}", path.display()),
            "Close programs using the file and retry",
        )
    })
}

fn validate_scene_name(name: &str) -> Result<String, AppError> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 40 || trimmed.chars().any(char::is_control) {
        return Err(AppError::input(
            format!("invalid scene name '{name}'"),
            "Use 1..40 printable characters without control characters",
        ));
    }
    if trimmed.eq_ignore_ascii_case("off") || trimmed.eq_ignore_ascii_case("standby") {
        return Err(AppError::input(
            "'off' and 'standby' are reserved built-in indicator states",
            "Choose another scene name",
        ));
    }
    Ok(trimmed.to_owned())
}

fn load_scene_store() -> Result<(PathBuf, SceneStore), AppError> {
    let path = scene_file()?;
    let store: SceneStore = load_json(&path)?;
    if store.schema_version != SCENE_STORE_VERSION {
        return Err(AppError::config(
            format!(
                "unsupported indicator scene schema {}",
                store.schema_version
            ),
            "This CLI supports schema version 1",
        ));
    }
    Ok((path, store))
}

fn resolve_scene_or_off(name: &str) -> Result<IndicatorDefinition, AppError> {
    if name.eq_ignore_ascii_case("off") {
        return Ok(IndicatorDefinition::Off);
    }
    if name.eq_ignore_ascii_case("standby") {
        return Ok(standby_definition());
    }
    let (_, store) = load_scene_store()?;
    store
        .scenes
        .get(name)
        .map(|scene| scene.definition.clone())
        .ok_or_else(|| {
            AppError::not_found(
                format!("indicator scene '{name}' was not found"),
                "Run: mchose-k87 indicator scene list --json",
            )
        })
}

pub fn standby_definition() -> IndicatorDefinition {
    IndicatorDefinition::On {
        effect: IndicatorEffect::Rainbow,
        color: None,
        brightness: STANDBY_BRIGHTNESS,
        speed: STANDBY_SPEED,
    }
}

pub fn scene_definition(name: &str) -> Result<IndicatorDefinition, AppError> {
    resolve_scene_or_off(name)
}

pub fn scene_save(name: &str, definition: IndicatorDefinition) -> Result<Rendered, AppError> {
    let name = validate_scene_name(name)?;
    let (path, mut store) = load_scene_store()?;
    let updated = store.scenes.contains_key(&name);
    let scene = IndicatorScene {
        name: name.clone(),
        definition,
    };
    store.scenes.insert(name.clone(), scene.clone());
    save_json_atomic(&path, &store)?;
    let data = json!({"name": name, "updated": updated, "store": path.display().to_string(), "scene": scene});
    Ok(Rendered::new(
        data,
        format!(
            "{}指示灯场景「{name}」\n{}\n文件: {}",
            if updated { "已更新" } else { "已保存" },
            scene.definition.summary(),
            path.display()
        ),
        name.clone(),
        vec![
            format!("Apply it: mchose-k87 indicator apply --name '{name}'"),
            "List scenes: mchose-k87 indicator scene list --json".to_owned(),
        ],
    ))
}

pub fn scene_list() -> Result<Rendered, AppError> {
    let (path, store) = load_scene_store()?;
    let scenes = store.scenes.values().cloned().collect::<Vec<_>>();
    let data =
        json!({"store": path.display().to_string(), "count": scenes.len(), "scenes": scenes});
    let human = if scenes.is_empty() {
        format!("暂无指示灯场景。\n文件: {}", path.display())
    } else {
        scenes
            .iter()
            .map(|scene| format!("{:<24} {}", scene.name, scene.definition.summary()))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let quiet = scenes
        .iter()
        .map(|scene| scene.name.clone())
        .collect::<Vec<_>>()
        .join("\n");
    Ok(Rendered::new(data, human, quiet, vec!["Save a scene: mchose-k87 indicator scene save --name busy --effect flow --color '#2563EB' --brightness 80 --speed 5".to_owned()]))
}

pub fn scene_get(name: &str) -> Result<Rendered, AppError> {
    let (_, store) = load_scene_store()?;
    let scene = store.scenes.get(name).ok_or_else(|| {
        AppError::not_found(
            format!("indicator scene '{name}' was not found"),
            "Run: mchose-k87 indicator scene list --json",
        )
    })?;
    let data = serde_json::to_value(scene).map_err(|error| {
        AppError::config(
            format!("cannot serialize scene: {error}"),
            "Report this as a CLI bug",
        )
    })?;
    Ok(Rendered::new(
        data,
        format!("{}\n{}", scene.name, scene.definition.summary()),
        scene.name.clone(),
        vec![format!(
            "Apply it: mchose-k87 indicator apply --name '{}'",
            scene.name
        )],
    ))
}

pub fn scene_delete(name: &str) -> Result<Rendered, AppError> {
    let (path, mut store) = load_scene_store()?;
    let removed = store.scenes.remove(name).ok_or_else(|| {
        AppError::not_found(
            format!("indicator scene '{name}' was not found"),
            "Run: mchose-k87 indicator scene list --json",
        )
    })?;
    save_json_atomic(&path, &store)?;
    let data = json!({"deleted": removed.name, "remaining": store.scenes.len(), "store": path.display().to_string()});
    Ok(Rendered::new(
        data,
        format!("已删除指示灯场景「{name}」"),
        removed.name,
        vec!["List scenes: mchose-k87 indicator scene list --json".to_owned()],
    ))
}

pub fn scene_rename(old_name: &str, new_name: &str) -> Result<Rendered, AppError> {
    let new_name = validate_scene_name(new_name)?;
    if old_name == new_name {
        return scene_get(old_name);
    }
    let (path, mut store) = load_scene_store()?;
    if store.scenes.contains_key(&new_name) {
        return Err(AppError::conflict(
            format!("indicator scene '{new_name}' already exists"),
            "Choose another name or delete the existing scene",
        ));
    }
    let mut scene = store.scenes.remove(old_name).ok_or_else(|| {
        AppError::not_found(
            format!("indicator scene '{old_name}' was not found"),
            "Run: mchose-k87 indicator scene list --json",
        )
    })?;
    scene.name = new_name.clone();
    store.scenes.insert(new_name.clone(), scene);
    save_json_atomic(&path, &store)?;
    let data =
        json!({"previous_name": old_name, "name": new_name, "store": path.display().to_string()});
    Ok(Rendered::new(
        data,
        format!("已将指示灯场景「{old_name}」重命名为「{new_name}」"),
        new_name.clone(),
        vec![format!(
            "Apply it: mchose-k87 indicator apply --name '{new_name}'"
        )],
    ))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExpectedIndicatorState {
    pub zone_enabled: bool,
    pub effect_id: u8,
    pub params: EffectParams,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TimerJob {
    pub revision: u64,
    pub deadline_unix_ms: u64,
    pub fallback: String,
    pub expected: ExpectedIndicatorState,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExpiryRecord {
    pub revision: u64,
    pub at_unix_ms: u64,
    pub fallback: String,
    pub applied: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ArbiterState {
    schema_version: u8,
    revision: u64,
    pending: Option<TimerJob>,
    last_expiry: Option<ExpiryRecord>,
    last_error: Option<String>,
}

impl Default for ArbiterState {
    fn default() -> Self {
        Self {
            schema_version: ARBITER_STATE_VERSION,
            revision: 0,
            pending: None,
            last_expiry: None,
            last_error: None,
        }
    }
}

fn load_arbiter_state(path: &Path) -> Result<ArbiterState, AppError> {
    let state: ArbiterState = load_json(path)?;
    if state.schema_version != ARBITER_STATE_VERSION {
        return Err(AppError::config(
            format!(
                "unsupported indicator state schema {}",
                state.schema_version
            ),
            "This CLI supports schema version 1",
        ));
    }
    Ok(state)
}

pub struct IndicatorTransaction {
    _lock: File,
    state: ArbiterState,
    path: PathBuf,
}

impl IndicatorTransaction {
    pub fn revision(&self) -> u64 {
        self.state.revision
    }

    pub fn pending(&self) -> Option<&TimerJob> {
        self.state.pending.as_ref()
    }

    pub fn cancel_and_finish(mut self) -> Result<(), AppError> {
        self.state.revision = self.state.revision.saturating_add(1);
        self.state.pending = None;
        save_json_atomic(&self.path, &self.state)
    }

    fn commit_job(mut self, job: Option<TimerJob>) -> Result<u64, AppError> {
        self.state.revision = self.state.revision.saturating_add(1);
        self.state.pending = job.clone();
        self.state.last_error = None;
        let revision = self.state.revision;
        save_json_atomic(&self.path, &self.state)?;
        Ok(revision)
    }

    fn record_expiry(
        mut self,
        job: &TimerJob,
        applied: bool,
        reason: Option<String>,
    ) -> Result<(), AppError> {
        self.state.revision = self.state.revision.saturating_add(1);
        self.state.pending = None;
        self.state.last_expiry = Some(ExpiryRecord {
            revision: job.revision,
            at_unix_ms: unix_ms(),
            fallback: job.fallback.clone(),
            applied,
            reason: reason.clone(),
        });
        self.state.last_error = reason;
        save_json_atomic(&self.path, &self.state)
    }
}

pub fn begin_transaction() -> Result<IndicatorTransaction, AppError> {
    let path = arbiter_file()?;
    let parent = path
        .parent()
        .filter(|value| !value.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(|error| {
        AppError::config(
            format!(
                "cannot create indicator state directory {}: {error}",
                parent.display()
            ),
            "Set MCHOSE_K87_CONFIG_DIR to a writable directory",
        )
    })?;
    let lock_path = path.with_extension("lock");
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&lock_path)
        .map_err(|error| {
            AppError::config(
                format!(
                    "cannot open indicator lock {}: {error}",
                    lock_path.display()
                ),
                "Set MCHOSE_K87_CONFIG_DIR to a writable directory",
            )
        })?;
    FileExt::lock_exclusive(&lock).map_err(|error| {
        AppError::config(
            format!("cannot lock indicator state: {error}"),
            "Close another mchose-k87 process and retry",
        )
    })?;
    let state = load_arbiter_state(&path)?;
    Ok(IndicatorTransaction {
        _lock: lock,
        state,
        path,
    })
}

pub fn cancel_pending_after_external_write() -> Result<(), AppError> {
    let path = arbiter_file()?;
    if !path.exists() {
        return Ok(());
    }
    let transaction = begin_transaction()?;
    if transaction.pending().is_some() {
        transaction.cancel_and_finish()
    } else {
        Ok(())
    }
}

fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .min(u128::from(u64::MAX)) as u64
}

struct DefinitionOutcome {
    actual: ExpectedIndicatorState,
    changed: bool,
    planned_reports: Vec<PlannedReport>,
}

fn apply_definition<T: Transport>(
    keyboard: &mut Keyboard<T>,
    definition: &IndicatorDefinition,
    dry_run: bool,
) -> Result<DefinitionOutcome, AppError> {
    match definition {
        IndicatorDefinition::Off => {
            if dry_run {
                let status = keyboard.status(Zone::Indicator)?;
                let params = keyboard.get_effect_params(Zone::Indicator, status.effect_id)?;
                let disabled = keyboard.disable_zone(Zone::Indicator, true)?;
                Ok(DefinitionOutcome {
                    actual: ExpectedIndicatorState {
                        zone_enabled: false,
                        effect_id: status.effect_id,
                        params,
                    },
                    changed: disabled.changed,
                    planned_reports: disabled.planned_reports,
                })
            } else {
                let disabled = keyboard.disable_zone(Zone::Indicator, false)?;
                let params = keyboard.get_effect_params(Zone::Indicator, disabled.effect_id)?;
                Ok(DefinitionOutcome {
                    actual: ExpectedIndicatorState {
                        zone_enabled: false,
                        effect_id: disabled.effect_id,
                        params,
                    },
                    changed: disabled.changed,
                    planned_reports: Vec::new(),
                })
            }
        }
        IndicatorDefinition::On { effect, .. } => {
            let effect_definition = effect.definition();
            let params = definition.params().expect("on-definition has parameters");
            let applied =
                keyboard.apply_effect(Zone::Indicator, effect_definition, params, dry_run)?;
            Ok(DefinitionOutcome {
                actual: ExpectedIndicatorState {
                    zone_enabled: true,
                    effect_id: effect_definition.id,
                    params,
                },
                changed: applied.changed,
                planned_reports: applied.planned_reports,
            })
        }
    }
}

#[derive(Debug, Clone, Serialize)]
struct TtlView {
    revision: u64,
    deadline_unix_ms: u64,
    ttl_ms: u64,
    fallback: String,
}

pub fn apply_indicator<T: Transport>(
    keyboard: &mut Keyboard<T>,
    scene_name: Option<&str>,
    definition: &IndicatorDefinition,
    ttl: Option<Duration>,
    dry_run: bool,
) -> Result<Rendered, AppError> {
    if dry_run {
        let outcome = apply_definition(keyboard, definition, true)?;
        let data = json!({
            "scene": scene_name,
            "definition": definition,
            "indicator": outcome.actual,
            "changed": outcome.changed,
            "dry_run": true,
            "planned_reports": outcome.planned_reports,
            "ttl": ttl.map(|duration| json!({"ttl_ms": duration.as_millis() as u64, "then": "standby"})),
        });
        let human = format!(
            "计划应用指示灯状态（未写入）\n{}\nTTL: {}（到期自动恢复 standby：七彩循环、速度 3 档、亮度 50%）",
            definition.summary(),
            ttl.map_or("无".to_owned(), |duration| format!(
                "{} ms",
                duration.as_millis()
            ))
        );
        let mut rendered = Rendered::new(
            data,
            human,
            definition.summary(),
            vec!["Remove --dry-run to apply and schedule TTL".to_owned()],
        );
        rendered.dry_run = Some(true);
        return Ok(rendered);
    }

    let transaction = begin_transaction()?;
    let outcome = apply_definition(keyboard, definition, false)?;
    let job = match ttl {
        Some(duration) => {
            let revision = transaction.revision().saturating_add(1);
            Some(TimerJob {
                revision,
                deadline_unix_ms: unix_ms().saturating_add(duration.as_millis() as u64),
                fallback: "standby".to_owned(),
                expected: outcome.actual.clone(),
            })
        }
        _ => None,
    };
    let job_for_spawn = job.clone();
    let revision = transaction.commit_job(job.clone())?;
    if let Some(job) = job_for_spawn {
        if let Err(error) = spawn_worker(job.revision) {
            let cleanup = begin_transaction()?;
            let _ = cleanup.cancel_and_finish();
            return Err(AppError::new(
                "TTL_SCHEDULER_ERROR",
                format!(
                    "indicator state was changed, but the TTL worker could not start: {}",
                    error.message
                ),
                "Run mchose-k87 indicator off to clear the temporary state and retry",
                1,
            ));
        }
    }
    let ttl_view = job.as_ref().map(|job| TtlView {
        revision: job.revision,
        deadline_unix_ms: job.deadline_unix_ms,
        ttl_ms: job.deadline_unix_ms.saturating_sub(unix_ms()),
        fallback: job.fallback.clone(),
    });
    let data = json!({
        "scene": scene_name,
        "definition": definition,
        "indicator": outcome.actual,
        "changed": outcome.changed,
        "dry_run": false,
        "revision": revision,
        "ttl": ttl_view,
    });
    let human = if let Some(job) = &job {
        format!(
            "已应用指示灯{}状态\n{}\nTTL: 约 {:.1} 秒后自动恢复 standby（七彩循环、速度 3 档、亮度 50%，revision {}）",
            scene_name.map_or(String::new(), |name| format!("场景「{name}」")),
            definition.summary(),
            job.deadline_unix_ms.saturating_sub(unix_ms()) as f64 / 1000.0,
            revision
        )
    } else {
        format!(
            "已应用指示灯{}状态\n{}（revision {}）",
            scene_name.map_or(String::new(), |name| format!("场景「{name}」")),
            definition.summary(),
            revision
        )
    };
    let mut rendered = Rendered::new(
        data,
        human,
        definition.summary(),
        vec!["Read current hardware state: mchose-k87 indicator status --json".to_owned()],
    );
    rendered.dry_run = Some(false);
    Ok(rendered)
}

pub fn status_indicator<T: Transport>(keyboard: &mut Keyboard<T>) -> Result<Rendered, AppError> {
    let status = keyboard.status(Zone::Indicator)?;
    let arbitration = begin_transaction()?.state.clone();
    let data = json!({
        "hardware": status,
        "arbiter": {"revision": arbitration.revision, "pending": arbitration.pending, "last_expiry": arbitration.last_expiry, "last_error": arbitration.last_error}
    });
    let definition = hardware_definition(&status);
    let mut human = format!(
        "{}\nrevision: {}",
        definition.summary(),
        arbitration.revision
    );
    if let Some(job) = arbitration.pending {
        human.push_str(&format!(
            "\n待执行 TTL: 约 {} ms 后 → {}",
            job.deadline_unix_ms.saturating_sub(unix_ms()),
            job.fallback
        ));
    }
    Ok(Rendered::new(
        data,
        human,
        definition.summary(),
        vec!["Change indicator: mchose-k87 indicator apply --name <SCENE>".to_owned()],
    ))
}

fn hardware_definition(status: &crate::device::StatusResult) -> IndicatorDefinition {
    if !status.params.enabled {
        return IndicatorDefinition::Off;
    }
    let effect = match status.effect_id {
        1 => IndicatorEffect::Flow,
        2 => IndicatorEffect::Rainbow,
        3 => IndicatorEffect::Solid,
        4 => IndicatorEffect::Breathing,
        _ => return IndicatorDefinition::Off,
    };
    IndicatorDefinition::On {
        effect,
        color: if effect == IndicatorEffect::Rainbow {
            None
        } else {
            Some(
                status
                    .params
                    .color
                    .clone()
                    .unwrap_or_else(|| "#FFFFFF".to_owned()),
            )
        },
        brightness: status.params.brightness,
        speed: status.params.speed,
    }
}

fn actual_from_status(status: &crate::device::StatusResult) -> ExpectedIndicatorState {
    ExpectedIndicatorState {
        zone_enabled: status.zone_enabled,
        effect_id: status.effect_id,
        params: EffectParams {
            enabled: status.params.stored_enabled,
            brightness: status.params.brightness,
            speed_raw: status.params.speed_raw,
            color_index: status.params.color_index,
            direction: status.params.direction,
            red: status.params.rgb[0],
            green: status.params.rgb[1],
            blue: status.params.rgb[2],
        },
    }
}

fn spawn_worker(revision: u64) -> Result<(), AppError> {
    let executable = env::current_exe().map_err(|error| {
        AppError::new(
            "TTL_SCHEDULER_ERROR",
            format!("cannot locate current executable: {error}"),
            "Run from the installed mchose-k87 binary",
            1,
        )
    })?;
    let mut command = Command::new(executable);
    command
        .arg("__indicator-worker")
        .arg("--revision")
        .arg(revision.to_string());
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW);
    }
    command.spawn().map_err(|error| {
        AppError::new(
            "TTL_SCHEDULER_ERROR",
            format!("cannot spawn TTL worker: {error}"),
            "Run from a local executable path and retry",
            1,
        )
    })?;
    Ok(())
}

pub fn run_worker(revision: u64) -> Result<(), AppError> {
    loop {
        let state = load_arbiter_state(&arbiter_file()?)?;
        let Some(job) = state.pending else {
            return Ok(());
        };
        if job.revision != revision {
            return Ok(());
        }
        let now = unix_ms();
        if now >= job.deadline_unix_ms {
            break;
        }
        thread::sleep(Duration::from_millis(
            (job.deadline_unix_ms - now).min(30_000),
        ));
    }

    let grace_deadline = Duration::from_secs(WORKER_GRACE.as_secs());
    let give_up_at = SystemTime::now() + grace_deadline;
    loop {
        let transaction = begin_transaction()?;
        let Some(job) = transaction.pending().cloned() else {
            return Ok(());
        };
        if job.revision != revision {
            return Ok(());
        }
        let fallback = match resolve_scene_or_off(&job.fallback) {
            Ok(value) => value,
            Err(error) => {
                transaction.record_expiry(&job, false, Some(error.message))?;
                return Ok(());
            }
        };
        let attempt = (|| -> Result<Option<()>, AppError> {
            let mut keyboard = Keyboard::open(None, false, 2000)?;
            let current = keyboard.status(Zone::Indicator)?;
            if actual_from_status(&current) != job.expected {
                return Ok(None);
            }
            apply_definition(&mut keyboard, &fallback, false)?;
            Ok(Some(()))
        })();
        match attempt {
            Ok(Some(())) => {
                transaction.record_expiry(&job, true, None)?;
                return Ok(());
            }
            Ok(None) => {
                transaction.record_expiry(
                    &job,
                    false,
                    Some("superseded by an external hardware change".to_owned()),
                )?;
                return Ok(());
            }
            Err(error) if SystemTime::now() < give_up_at => {
                drop(transaction);
                thread::sleep(Duration::from_millis(500));
                let _ = error;
            }
            Err(error) => {
                transaction.record_expiry(&job, false, Some(error.message))?;
                return Ok(());
            }
        }
    }
}
