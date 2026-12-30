use clap::{Parser, Subcommand};
use clap_complete::Shell;

use crate::protocol::{Zone, parse_integer};

const EXAMPLES: &str = "EXAMPLES
  $ mchose-k87 devices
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
    about = "Control MCHOSE K87 V3 lighting from the terminal",
    long_about = "A fast, script-friendly lighting controller for the MCHOSE K87 V3 keyboard.\n\nWorks with the keyboard's vendor HID interface in USB/2.4G mode. Bluetooth is not supported by the vendor lighting interface.",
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

    /// Show the connected keyboard, firmware, and active effects.
    Info,

    /// List available effects for a lighting zone.
    Effects(EffectsArgs),

    /// Read or change keyboard lighting.
    Light(LightArgs),

    /// Generate shell completions (bash, zsh, fish, powershell, elvish).
    Completions(CompletionsArgs),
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
