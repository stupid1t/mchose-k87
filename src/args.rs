use clap::{Parser, Subcommand, ValueEnum};
use clap_complete::Shell;
use std::time::Duration;

use crate::indicator::IndicatorEffect;
use crate::manual::{ManualTopic, ShortcutCategory, ShortcutMode};
use crate::protocol::{Zone, parse_integer};

const EXAMPLES: &str = "EXAMPLES
  $ mchose-k87 devices
  $ mchose-k87 device status --json
  $ mchose-k87 settings get --json
  $ mchose-k87 settings set --report-rate 2000 --dry-run --json
  $ mchose-k87 fn list --mode windows
  $ mchose-k87 manual --topic lighting
  $ mchose-k87 scheme save --name office
  $ mchose-k87 scheme apply --name office --dry-run
  $ mchose-k87 indicator scene save --name busy --effect flow --color '#2563EB' --brightness 80 --speed 5
  $ mchose-k87 indicator apply --name busy --ttl 10s --json
  $ mchose-k87 indicator status --json
  $ mchose-k87 light status --zone indicator --json
  $ mchose-k87 light set --zone backlight --effect solid --color blue --brightness 30
  $ mchose-k87 light set --zone indicator --color '#7A5CFF' --brightness 60 --dry-run
  $ mchose-k87 light off --zone indicator
  $ mchose-k87 completions powershell

EXIT CODES
  0   Success
  1   General or HID I/O failure
  2   Invalid arguments or input
  3   Keyboard/device not found
  4   Permission denied
  75  Temporary timeout; retrying may help
  76  Unexpected HID protocol response
  78  Configuration error
  141 Output pipe closed (normal for commands piped to head)";

#[derive(Debug, Parser)]
#[command(
    name = "mchose-k87",
    version,
    about = "Inspect and control the MCHOSE K87 V3 from the terminal",
    long_about = "A fast, script-friendly controller for the MCHOSE K87 V3 keyboard.\n\nControls normal lighting, onboard profile switching, local custom lighting schemes, battery/firmware/connection status, performance/system settings, and FN/manual lookup. Works with the vendor HID interface in USB/2.4G mode; Bluetooth is not supported by that interface.",
    after_help = EXAMPLES,
    color = clap::ColorChoice::Never,
    disable_help_subcommand = true
)]
pub struct Cli {
    /// Emit a consistent JSON envelope on stdout. Available on every command.
    #[arg(long, global = true)]
    pub json: bool,

    /// Emit only the essential value, one per line (not valid with --json).
    #[arg(short, long, global = true, conflicts_with = "json")]
    pub quiet: bool,

    /// Keep only comma-separated top-level fields in JSON output.
    #[arg(long, global = true, value_name = "FIELD[,FIELD...]")]
    pub fields: Option<String>,

    /// Disable ANSI colors even when stdout is a terminal.
    #[arg(long, global = true)]
    pub no_color: bool,

    /// Print raw HID reports to stderr. stdout remains machine-readable.
    #[arg(long, global = true)]
    pub verbose: bool,

    /// Override the USB product ID (default: 0x1015, K87 V3 2.4G).
    #[arg(long, global = true, env = "MCHOSE_K87_PID", value_parser = parse_pid, value_name = "PID")]
    pub pid: Option<u16>,

    /// HID response timeout in milliseconds (default: 1200).
    #[arg(long, global = true, env = "MCHOSE_K87_TIMEOUT_MS", default_value_t = 1200, value_parser = parse_timeout, value_name = "MS")]
    pub timeout_ms: u32,

    /// Print machine-readable command metadata and exit.
    #[arg(long, global = true)]
    pub help_json: bool,

    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Diagnose the binary, HID backend, connection, and read-only protocol health.
    Doctor,

    /// List supported K87 V3 lighting HID interfaces.
    Devices,

    /// Read battery, firmware, connection, and profile-slot status.
    Device(DeviceArgs),

    /// Show the connected keyboard, firmware, and active effects.
    Info,

    /// List available effects for a lighting zone.
    Effects(EffectsArgs),

    /// Read or change keyboard lighting.
    Light(LightArgs),

    /// Read or change performance and system settings.
    Settings(SettingsArgs),

    /// List or switch the keyboard's fixed onboard profiles.
    Profile(ProfileArgs),

    /// Save, list, rename, delete, and apply local custom lighting schemes.
    Scheme(SchemeArgs),

    /// Define and apply indicator-only scenes with optional auto-standby TTL.
    Indicator(IndicatorArgs),

    #[command(name = "__indicator-worker", hide = true)]
    InternalIndicatorWorker(IndicatorWorkerArgs),

    /// Query FN and multimedia shortcuts from the official manual.
    Fn(FnArgs),

    /// Read the embedded K87 V3 operation manual.
    Manual(ManualArgs),

    /// Generate shell completions (bash, zsh, fish, powershell, elvish).
    Completions(CompletionsArgs),
}

#[derive(Debug, clap::Args)]
pub struct IndicatorArgs {
    #[command(subcommand)]
    pub action: IndicatorAction,
}

#[derive(Debug, Subcommand)]
pub enum IndicatorAction {
    /// Set the indicator directly without saving a scene.
    Set(IndicatorSetArgs),

    /// Apply a saved indicator scene, optionally with TTL that restores standby.
    Apply(IndicatorApplyArgs),

    /// Turn only the indicator output off.
    Off(IndicatorOffArgs),

    /// Read hardware state, arbiter revision, and pending TTL.
    Status,

    /// Manage saved indicator-only scenes.
    Scene(IndicatorSceneArgs),
}

#[derive(Debug, clap::Args)]
pub struct IndicatorStyleArgs {
    /// Native indicator effect.
    #[arg(long, value_enum, value_name = "EFFECT")]
    pub effect: IndicatorEffect,

    /// Custom RGB color; ignored by rainbow.
    #[arg(long, value_name = "COLOR")]
    pub color: Option<String>,

    /// Indicator brightness 1..100.
    #[arg(long, default_value_t = 50, value_name = "PERCENT", value_parser = clap::value_parser!(u8).range(1..=100))]
    pub brightness: u8,

    /// Animation speed 1..5; ignored by solid.
    #[arg(long, default_value_t = 3, value_name = "LEVEL", value_parser = clap::value_parser!(u8).range(1..=5))]
    pub speed: u8,
}

#[derive(Debug, clap::Args)]
pub struct IndicatorSetArgs {
    #[command(flatten)]
    pub style: IndicatorStyleArgs,

    /// Optional TTL duration: 500ms, 5s, 2m, or 1h.
    #[arg(long, value_parser = parse_ttl, value_name = "DURATION")]
    pub ttl: Option<Duration>,

    /// Preview HID reports without writing or scheduling a timer.
    #[arg(long)]
    pub dry_run: bool,
}

#[derive(Debug, clap::Args)]
pub struct IndicatorApplyArgs {
    /// Saved indicator scene name.
    #[arg(long, value_name = "NAME")]
    pub name: String,

    /// Optional TTL duration: 500ms, 5s, 2m, or 1h.
    #[arg(long, value_parser = parse_ttl, value_name = "DURATION")]
    pub ttl: Option<Duration>,

    /// Preview HID reports without writing or scheduling a timer.
    #[arg(long)]
    pub dry_run: bool,
}

#[derive(Debug, clap::Args)]
pub struct IndicatorOffArgs {
    /// Preview the HID report without writing.
    #[arg(long)]
    pub dry_run: bool,
}

#[derive(Debug, clap::Args)]
pub struct IndicatorSceneArgs {
    #[command(subcommand)]
    pub action: IndicatorSceneAction,
}

#[derive(Debug, Subcommand)]
pub enum IndicatorSceneAction {
    /// Save or update an indicator scene.
    Save(IndicatorSceneSaveArgs),
    /// List saved indicator scenes.
    List,
    /// Show one saved indicator scene.
    Get(IndicatorNameArgs),
    /// Rename a saved indicator scene.
    Rename(IndicatorRenameArgs),
    /// Delete a saved indicator scene; requires --yes.
    Delete(IndicatorDeleteArgs),
}

#[derive(Debug, clap::Args)]
pub struct IndicatorSceneSaveArgs {
    /// Scene name; choose any application-defined name.
    #[arg(long, value_name = "NAME")]
    pub name: String,

    #[command(flatten)]
    pub style: IndicatorStyleArgs,
}

#[derive(Debug, clap::Args)]
pub struct IndicatorNameArgs {
    #[arg(long, value_name = "NAME")]
    pub name: String,
}

#[derive(Debug, clap::Args)]
pub struct IndicatorRenameArgs {
    #[arg(long = "from", value_name = "OLD_NAME")]
    pub from: String,
    #[arg(long = "to", value_name = "NEW_NAME")]
    pub to: String,
}

#[derive(Debug, clap::Args)]
pub struct IndicatorDeleteArgs {
    #[arg(long, value_name = "NAME")]
    pub name: String,
    /// Confirm deletion of the local scene.
    #[arg(long)]
    pub yes: bool,
}

#[derive(Debug, clap::Args)]
pub struct IndicatorWorkerArgs {
    #[arg(long, hide = true)]
    pub revision: u64,
}

#[derive(Debug, clap::Args)]
pub struct SchemeArgs {
    #[command(subcommand)]
    pub action: SchemeAction,
}

#[derive(Debug, Subcommand)]
pub enum SchemeAction {
    /// List local custom lighting schemes.
    List,

    /// Capture all three lighting zones from the keyboard into a local scheme.
    Save(SchemeNameArgs),

    /// Show one local custom lighting scheme.
    Get(SchemeNameArgs),

    /// Rename a local custom lighting scheme.
    Rename(SchemeRenameArgs),

    /// Delete a local custom lighting scheme; requires --yes.
    Delete(SchemeDeleteArgs),

    /// Apply a local custom lighting scheme to the keyboard.
    Apply(SchemeApplyArgs),
}

#[derive(Debug, clap::Args)]
pub struct SchemeNameArgs {
    /// Custom lighting scheme name.
    #[arg(long, value_name = "NAME")]
    pub name: String,
}

#[derive(Debug, clap::Args)]
pub struct SchemeRenameArgs {
    /// Existing scheme name.
    #[arg(long = "from", value_name = "OLD_NAME")]
    pub from: String,

    /// New scheme name.
    #[arg(long = "to", value_name = "NEW_NAME")]
    pub to: String,
}

#[derive(Debug, clap::Args)]
pub struct SchemeDeleteArgs {
    /// Custom lighting scheme name.
    #[arg(long, value_name = "NAME")]
    pub name: String,

    /// Confirm deletion of the local scheme.
    #[arg(long)]
    pub yes: bool,
}

#[derive(Debug, clap::Args)]
pub struct SchemeApplyArgs {
    /// Custom lighting scheme name.
    #[arg(long, value_name = "NAME")]
    pub name: String,

    /// Show the exact HID reports without writing them to the keyboard.
    #[arg(long)]
    pub dry_run: bool,
}

#[derive(Debug, clap::Args)]
pub struct ProfileArgs {
    #[command(subcommand)]
    pub action: ProfileAction,
}

#[derive(Debug, Subcommand)]
pub enum ProfileAction {
    /// Show onboard profile slots and the active slot.
    List,

    /// Switch to another onboard profile slot.
    Switch(ProfileSwitchArgs),
}

#[derive(Debug, clap::Args)]
pub struct ProfileSwitchArgs {
    /// Zero-based onboard profile slot reported by `profile list`.
    #[arg(long, value_name = "SLOT", value_parser = clap::value_parser!(u8).range(0..=15))]
    pub slot: u8,

    /// Show the exact HID report without writing it to the keyboard.
    #[arg(long)]
    pub dry_run: bool,
}

#[derive(Debug, clap::Args)]
pub struct FnArgs {
    #[command(subcommand)]
    pub action: FnAction,
}

#[derive(Debug, Subcommand)]
pub enum FnAction {
    /// List FN shortcuts with optional mode and category filters.
    List(FnListArgs),
}

#[derive(Debug, clap::Args)]
pub struct FnListArgs {
    /// Operating-system mode: all, windows, or mac.
    #[arg(long, value_enum, default_value = "all")]
    pub mode: ShortcutMode,

    /// Shortcut category: all, system, lighting, connection, or multimedia.
    #[arg(long, value_enum, default_value = "all")]
    pub category: ShortcutCategory,
}

#[derive(Debug, clap::Args)]
pub struct ManualArgs {
    /// Manual section to return.
    #[arg(long, value_enum, default_value = "all")]
    pub topic: ManualTopic,
}

#[derive(Debug, clap::Args)]
pub struct DeviceArgs {
    #[command(subcommand)]
    pub action: DeviceAction,
}

#[derive(Debug, Subcommand)]
pub enum DeviceAction {
    /// Read battery, charging, firmware, connection, and onboard profile status.
    Status,
}

#[derive(Debug, clap::Args)]
pub struct SettingsArgs {
    #[command(subcommand)]
    pub action: SettingsAction,
}

#[derive(Debug, Subcommand)]
pub enum SettingsAction {
    /// Show report rate, sleep, Win lock, and Mac mode.
    Get,

    /// Change performance or system settings; preserves unrelated fields.
    Set(SettingsSetArgs),
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum Toggle {
    On,
    Off,
}

impl From<Toggle> for bool {
    fn from(value: Toggle) -> Self {
        matches!(value, Toggle::On)
    }
}

#[derive(Debug, clap::Args)]
pub struct SettingsSetArgs {
    /// Keyboard report rate in Hz: 1000, 2000, 4000, or 8000.
    #[arg(long, value_name = "HZ", value_parser = parse_report_rate)]
    pub report_rate: Option<u32>,

    /// Auto-sleep delay in minutes: 60..1800 in 30-minute steps.
    #[arg(long, value_name = "MINUTES", value_parser = parse_sleep_minutes)]
    pub sleep_minutes: Option<u16>,

    /// Disable automatic sleep entirely.
    #[arg(long, value_enum, value_name = "on|off")]
    pub never_sleep: Option<Toggle>,

    /// Lock the Windows key.
    #[arg(long, value_enum, value_name = "on|off")]
    pub win_lock: Option<Toggle>,

    /// Switch the default key layer between Windows and macOS.
    #[arg(long, value_enum, value_name = "on|off")]
    pub mac_mode: Option<Toggle>,

    /// Show the exact HID report without writing it to the keyboard.
    #[arg(long)]
    pub dry_run: bool,
}

#[derive(Debug, clap::Args)]
pub struct EffectsArgs {
    /// Lighting zone: backlight, indicator, or ambient.
    #[arg(long, value_name = "ZONE")]
    pub zone: Zone,
}

#[derive(Debug, clap::Args)]
pub struct LightArgs {
    #[command(subcommand)]
    pub action: LightAction,
}

#[derive(Debug, Subcommand)]
pub enum LightAction {
    /// Show the active effect and effective on/off state.
    Status(StatusArgs),

    /// Read saved parameters for one effect.
    Get(GetArgs),

    /// Change effect parameters and activate the effect.
    Set(SetArgs),

    /// Activate an already saved effect without changing its parameters.
    Use(UseArgs),

    /// Turn off one zone's global output while keeping saved parameters.
    Off(ZoneMutationArgs),

    /// Turn on one zone using its active saved effect.
    On(ZoneMutationArgs),
}

#[derive(Debug, clap::Args)]
pub struct StatusArgs {
    /// Limit output to one zone; omit to show all three.
    #[arg(long, value_name = "ZONE")]
    pub zone: Option<Zone>,
}

#[derive(Debug, clap::Args)]
pub struct GetArgs {
    /// Lighting zone: backlight, indicator, or ambient.
    #[arg(long, value_name = "ZONE")]
    pub zone: Zone,

    /// Effect name, Chinese label, or numeric ID; defaults to active effect.
    #[arg(long, value_name = "EFFECT")]
    pub effect: Option<String>,
}

#[derive(Debug, clap::Args)]
pub struct SetArgs {
    /// Lighting zone: backlight, indicator, or ambient.
    #[arg(long, value_name = "ZONE")]
    pub zone: Zone,

    /// Effect name, Chinese label, or numeric ID; defaults to active effect.
    #[arg(long, value_name = "EFFECT")]
    pub effect: Option<String>,

    /// #RRGGBB, #RGB, or a basic color name such as red, green, blue, white.
    #[arg(long, value_name = "COLOR", conflicts_with = "random_color")]
    pub color: Option<String>,

    /// Brightness percentage, 0..100.
    #[arg(long, value_name = "PERCENT", value_parser = clap::value_parser!(u8).range(0..=100))]
    pub brightness: Option<u8>,

    /// Animation speed from 1 (slowest) to 5 (fastest).
    #[arg(long, value_name = "LEVEL", value_parser = clap::value_parser!(u8).range(1..=5))]
    pub speed: Option<u8>,

    /// Raw protocol direction value, 0..5; supported values vary by effect.
    #[arg(long, value_name = "VALUE", value_parser = clap::value_parser!(u8).range(0..=5))]
    pub direction: Option<u8>,

    /// Use the keyboard's random-color mode.
    #[arg(long)]
    pub random_color: bool,

    /// Show the exact HID reports without writing them to the keyboard.
    #[arg(long)]
    pub dry_run: bool,
}

#[derive(Debug, clap::Args)]
pub struct UseArgs {
    /// Lighting zone: backlight, indicator, or ambient.
    #[arg(long, value_name = "ZONE")]
    pub zone: Zone,

    /// Effect name, Chinese label, or numeric ID.
    #[arg(long, value_name = "EFFECT")]
    pub effect: String,

    /// Show the exact HID reports without writing them to the keyboard.
    #[arg(long)]
    pub dry_run: bool,
}

#[derive(Debug, clap::Args)]
pub struct ZoneMutationArgs {
    /// Lighting zone: backlight, indicator, or ambient.
    #[arg(long, value_name = "ZONE")]
    pub zone: Zone,

    /// Show the exact HID reports without writing them to the keyboard.
    #[arg(long)]
    pub dry_run: bool,
}

#[derive(Debug, clap::Args)]
pub struct CompletionsArgs {
    /// Target shell.
    #[arg(value_enum)]
    pub shell: Shell,
}

fn parse_pid(value: &str) -> Result<u16, String> {
    parse_integer(value).map_err(|_| {
        format!("invalid product ID '{value}'; use decimal or 0x-prefixed hexadecimal")
    })
}

fn parse_timeout(value: &str) -> Result<u32, String> {
    let parsed = value
        .parse::<u32>()
        .map_err(|_| format!("invalid timeout '{value}'; use an integer number of milliseconds"))?;
    if !(1..=60_000).contains(&parsed) {
        return Err("timeout must be between 1 and 60000 milliseconds".to_owned());
    }
    Ok(parsed)
}

fn parse_report_rate(value: &str) -> Result<u32, String> {
    let parsed = value
        .parse::<u32>()
        .map_err(|_| format!("invalid report rate '{value}'; use 1000, 2000, 4000, or 8000"))?;
    if [1000, 2000, 4000, 8000].contains(&parsed) {
        Ok(parsed)
    } else {
        Err(format!(
            "unsupported report rate {parsed}; use 1000, 2000, 4000, or 8000"
        ))
    }
}

fn parse_sleep_minutes(value: &str) -> Result<u16, String> {
    let parsed = value
        .parse::<u16>()
        .map_err(|_| format!("invalid sleep time '{value}'; use minutes from 60 to 1800"))?;
    if !(60..=1800).contains(&parsed) || parsed % 30 != 0 {
        return Err("sleep time must be 60..1800 minutes in 30-minute steps".to_owned());
    }
    Ok(parsed)
}

fn parse_ttl(value: &str) -> Result<Duration, String> {
    let text = value.trim().to_ascii_lowercase();
    let (number, multiplier) = if let Some(number) = text.strip_suffix("ms") {
        (number, 1u64)
    } else if let Some(number) = text.strip_suffix('s') {
        (number, 1000)
    } else if let Some(number) = text.strip_suffix('m') {
        (number, 60_000)
    } else if let Some(number) = text.strip_suffix('h') {
        (number, 3_600_000)
    } else {
        return Err("invalid TTL; use a unit such as 500ms, 5s, 2m, or 1h".to_owned());
    };
    let amount = number
        .parse::<u64>()
        .map_err(|_| format!("invalid TTL '{value}'; use an integer followed by ms, s, m, or h"))?;
    let milliseconds = amount
        .checked_mul(multiplier)
        .ok_or_else(|| "TTL is too large".to_owned())?;
    if !(100..=86_400_000).contains(&milliseconds) {
        return Err("TTL must be between 100ms and 24h".to_owned());
    }
    Ok(Duration::from_millis(milliseconds))
}
