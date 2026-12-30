use std::env;
use std::ffi::OsString;
use std::time::Instant;

use clap::{CommandFactory, Parser};
use serde_json::{Value, json};

use crate::args::{
    Cli, Command, DeviceAction, FnAction, IndicatorAction, IndicatorSceneAction, LightAction,
    ProfileAction, SchemeAction, SetArgs, SettingsAction, SettingsSetArgs,
};
use crate::device::{Keyboard, SettingsPatch};
use crate::error::{AppError, EXIT_OK};
use crate::indicator;
use crate::manual;
use crate::output::Warning;
use crate::output::{
    Palette, select_fields, success_json, with_next_steps, write_stderr, write_stdout,
};
use crate::protocol::{CUSTOM_COLOR_INDEX, EffectParams, RANDOM_COLOR_INDEX, Zone, parse_color};
use crate::render::{self, Rendered};
use crate::schemes;

pub fn run() -> u8 {
    let started = Instant::now();
    let raw_args: Vec<OsString> = env::args_os().collect();
    let json_requested = raw_args.iter().any(|argument| argument == "--json");
    let no_color = raw_args.iter().any(|argument| argument == "--no-color");
    let cli = match Cli::try_parse_from(&raw_args) {
        Ok(cli) => cli,
        Err(error) => {
            if error.use_stderr() {
                let app_error = AppError::usage(
                    error.to_string().trim().to_owned(),
                    "Run: mchose-k87 --help",
                );
                return emit_error(&app_error, json_requested, no_color);
            }
            return match write_stdout(error.to_string().trim_end()) {
                Ok(()) => EXIT_OK,
                Err(write_error) => write_error.exit_code,
            };
        }
    };

    if let Some(Command::InternalIndicatorWorker(args)) = &cli.command {
        return match indicator::run_worker(args.revision) {
            Ok(()) => EXIT_OK,
            Err(error) => error.exit_code,
        };
    }

    if cli.help_json {
        return emit_help_json(&cli, started);
    }
    if cli.command.is_none() {
        let help = Cli::command().render_long_help().to_string();
        return match write_stdout(help.trim_end()) {
            Ok(()) => EXIT_OK,
            Err(error) => error.exit_code,
        };
    }
    if cli.fields.is_some() && !cli.json {
        let error = AppError::usage(
            "--fields requires --json",
            "Add --json or remove --fields. Example: mchose-k87 light status --json --fields zone,effect_id",
        );
        return emit_error(&error, cli.json, cli.no_color);
    }

    match execute(&cli).and_then(|rendered| emit_rendered(&cli, rendered, started)) {
        Ok(()) => EXIT_OK,
        Err(error) if error.code == "BROKEN_PIPE" => error.exit_code,
        Err(error) => emit_error(&error, cli.json, cli.no_color),
    }
}

fn execute(cli: &Cli) -> Result<Rendered, AppError> {
    let palette = Palette::stdout(cli.no_color, cli.json);
    match cli.command.as_ref().expect("command checked by run") {
        Command::Doctor => execute_doctor(cli, &palette),
        Command::Devices => {
            let devices = crate::device::enumerate_supported(cli.pid)?;
            Ok(render::devices(&devices, &palette))
        }
        Command::Device(args) => match args.action {
            DeviceAction::Status => {
                let mut keyboard = open_keyboard(cli)?;
                let status = keyboard.device_status()?;
                Ok(render::device_status(&status, &palette))
            }
        },
        Command::Info => {
            let mut keyboard = open_keyboard(cli)?;
            let profile = keyboard.profile_config()?;
            Ok(render::info(&keyboard.interface, profile, &palette))
        }
        Command::Effects(args) => Ok(render::effects(args.zone)),
        Command::Completions(args) => Ok(completions(args.shell)),
        Command::Light(args) => match &args.action {
            LightAction::Status(args) => {
                let mut keyboard = open_keyboard(cli)?;
                let zones = args
                    .zone
                    .map_or_else(|| Zone::ALL.to_vec(), |zone| vec![zone]);
                let results = zones
                    .iter()
                    .map(|zone| keyboard.status(*zone))
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(render::statuses(&results, &palette))
            }
            LightAction::Get(args) => {
                let mut keyboard = open_keyboard(cli)?;
                let effect = match &args.effect {
                    Some(value) => args.zone.resolve_effect(value)?,
                    None => args.zone.resolve_effect(
                        &keyboard
                            .profile_config()?
                            .active_effects()
                            .get(args.zone)
                            .to_string(),
                    )?,
                };
                let params = keyboard.get_effect_params(args.zone, effect.id)?;
                Ok(render::get(args.zone, effect, params, &palette))
            }
            LightAction::Set(args) => execute_set(cli, args, &palette),
            LightAction::Use(args) => {
                let mut keyboard = open_keyboard(cli)?;
                let effect = args.zone.resolve_effect(&args.effect)?;
                let transaction = if !args.dry_run && args.zone == Zone::Indicator {
                    Some(indicator::begin_transaction()?)
                } else {
                    None
                };
                let result = keyboard.use_effect(args.zone, effect, args.dry_run)?;
                if let Some(transaction) = transaction {
                    transaction.cancel_and_finish()?;
                }
                Ok(render::mutation(&result, &palette))
            }
            LightAction::Off(args) => {
                let mut keyboard = open_keyboard(cli)?;
                let transaction = if !args.dry_run && args.zone == Zone::Indicator {
                    Some(indicator::begin_transaction()?)
                } else {
                    None
                };
                let result = keyboard.disable_zone(args.zone, args.dry_run)?;
                if let Some(transaction) = transaction {
                    transaction.cancel_and_finish()?;
                }
                Ok(render::disable(&result, &palette))
            }
            LightAction::On(args) => execute_on(cli, args.zone, args.dry_run, &palette),
        },
        Command::Settings(args) => match &args.action {
            SettingsAction::Get => {
                let mut keyboard = open_keyboard(cli)?;
                let settings = keyboard.settings()?;
                Ok(render::settings(&settings, &palette))
            }
            SettingsAction::Set(args) => execute_settings_set(cli, args, &palette),
        },
        Command::Profile(args) => match &args.action {
            ProfileAction::List => {
                let mut keyboard = open_keyboard(cli)?;
                let info = keyboard.profile_slots()?;
                Ok(render::profiles(&info, &palette))
            }
            ProfileAction::Switch(args) => {
                let mut keyboard = open_keyboard(cli)?;
                let transaction = if !args.dry_run {
                    Some(indicator::begin_transaction()?)
                } else {
                    None
                };
                let result = keyboard.switch_profile(args.slot, args.dry_run)?;
                if let Some(transaction) = transaction {
                    transaction.cancel_and_finish()?;
                }
                Ok(render::profile_switch(&result, &palette))
            }
        },
        Command::Scheme(args) => match &args.action {
            SchemeAction::List => schemes::list(),
            SchemeAction::Save(args) => {
                let mut keyboard = open_keyboard(cli)?;
                schemes::save(&mut keyboard, &args.name)
            }
            SchemeAction::Get(args) => schemes::get(&args.name),
            SchemeAction::Rename(args) => schemes::rename(&args.from, &args.to),
            SchemeAction::Delete(args) => {
                if !args.yes {
                    return Err(AppError::usage(
                        format!(
                            "refusing to delete custom scheme '{}' without confirmation",
                            args.name
                        ),
                        format!(
                            "Repeat the command with --yes: mchose-k87 scheme delete --name '{}' --yes",
                            args.name
                        ),
                    ));
                }
                schemes::delete(&args.name)
            }
            SchemeAction::Apply(args) => {
                let mut keyboard = open_keyboard(cli)?;
                let transaction = if !args.dry_run {
                    Some(indicator::begin_transaction()?)
                } else {
                    None
                };
                let rendered = schemes::apply(&mut keyboard, &args.name, args.dry_run)?;
                if let Some(transaction) = transaction {
                    transaction.cancel_and_finish()?;
                }
                Ok(rendered)
            }
        },
        Command::Indicator(args) => match &args.action {
            IndicatorAction::Set(args) => {
                let definition = indicator::IndicatorDefinition::build(
                    args.style.effect,
                    args.style.color.as_deref(),
                    args.style.brightness,
                    args.style.speed,
                )?;
                let mut keyboard = open_keyboard(cli)?;
                indicator::apply_indicator(&mut keyboard, None, &definition, args.ttl, args.dry_run)
            }
            IndicatorAction::Apply(args) => {
                let definition = indicator::scene_definition(&args.name)?;
                let mut keyboard = open_keyboard(cli)?;
                indicator::apply_indicator(
                    &mut keyboard,
                    Some(&args.name),
                    &definition,
                    args.ttl,
                    args.dry_run,
                )
            }
            IndicatorAction::Off(args) => {
                let mut keyboard = open_keyboard(cli)?;
                indicator::apply_indicator(
                    &mut keyboard,
                    None,
                    &indicator::IndicatorDefinition::Off,
                    None,
                    args.dry_run,
                )
            }
            IndicatorAction::Status => {
                let mut keyboard = open_keyboard(cli)?;
                indicator::status_indicator(&mut keyboard)
            }
            IndicatorAction::Scene(args) => match &args.action {
                IndicatorSceneAction::Save(args) => {
                    let definition = indicator::IndicatorDefinition::build(
                        args.style.effect,
                        args.style.color.as_deref(),
                        args.style.brightness,
                        args.style.speed,
                    )?;
                    indicator::scene_save(&args.name, definition)
                }
                IndicatorSceneAction::List => indicator::scene_list(),
                IndicatorSceneAction::Get(args) => indicator::scene_get(&args.name),
                IndicatorSceneAction::Rename(args) => indicator::scene_rename(&args.from, &args.to),
                IndicatorSceneAction::Delete(args) => {
                    if !args.yes {
                        return Err(AppError::usage(
                            format!(
                                "refusing to delete indicator scene '{}' without confirmation",
                                args.name
                            ),
                            format!(
                                "Repeat with --yes: mchose-k87 indicator scene delete --name '{}' --yes",
                                args.name
                            ),
                        ));
                    }
                    indicator::scene_delete(&args.name)
                }
            },
        },
        Command::InternalIndicatorWorker(_) => {
            unreachable!("worker handled before command dispatch")
        }
        Command::Fn(args) => match &args.action {
            FnAction::List(args) => {
                Ok(manual::render_shortcuts(args.mode, args.category, &palette))
            }
        },
        Command::Manual(args) => manual::render_manual(args.topic, &palette),
    }
}

fn execute_settings_set(
    cli: &Cli,
    args: &SettingsSetArgs,
    palette: &Palette,
) -> Result<Rendered, AppError> {
    if args.report_rate.is_none()
        && args.sleep_minutes.is_none()
        && args.never_sleep.is_none()
        && args.win_lock.is_none()
        && args.mac_mode.is_none()
    {
        return Err(AppError::usage(
            "settings set has nothing to change",
            "Pass --report-rate, --sleep-minutes, --never-sleep, --win-lock, or --mac-mode. Preview with --dry-run.",
        ));
    }
    let patch = SettingsPatch {
        report_rate_hz: args.report_rate,
        sleep_minutes: args.sleep_minutes,
        never_sleep: args.never_sleep.map(Into::into),
        win_lock: args.win_lock.map(Into::into),
        mac_mode: args.mac_mode.map(Into::into),
    };
    let mut keyboard = open_keyboard(cli)?;
    let result = keyboard.apply_settings(patch, args.dry_run)?;
    Ok(render::settings_mutation(&result, palette))
}

fn execute_doctor(cli: &Cli, palette: &Palette) -> Result<Rendered, AppError> {
    let mut checks = vec![json!({
        "name": "binary",
        "ok": true,
        "detail": format!("mchose-k87 {} ({}/{})", env!("CARGO_PKG_VERSION"), env::consts::OS, env::consts::ARCH),
    })];
    let interfaces = crate::device::enumerate_supported(cli.pid)?;
    let device_found = !interfaces.is_empty();
    checks.push(json!({
        "name": "hid_backend",
        "ok": true,
        "detail": if cfg!(windows) { "windows-native HID backend available" } else { "HID backend available" },
    }));
    checks.push(json!({
        "name": "configuration",
        "ok": true,
        "detail": "no config, login, or credentials required",
    }));
    checks.push(json!({
        "name": "device",
        "ok": device_found,
        "detail": if device_found { format!("{} supported lighting interface(s) found", interfaces.len()) } else { "no K87 V3 USB/2.4G lighting interface found".to_owned() },
    }));

    let mut profile_value = Value::Null;
    let mut healthy = device_found;
    if device_found {
        match open_keyboard(cli).and_then(|mut keyboard| keyboard.profile_config()) {
            Ok(profile) => {
                checks.push(json!({
                    "name": "read_only_protocol_probe",
                    "ok": true,
                    "detail": format!("profile {} responded with active effects backlight={}, indicator={}, ambient={}", profile.profile_index, profile.backlight_effect, profile.indicator_effect, profile.ambient_effect),
                }));
                profile_value =
                    serde_json::to_value(profile.active_effects()).unwrap_or(Value::Null);
            }
            Err(error) => {
                healthy = false;
                checks.push(json!({
                    "name": "read_only_protocol_probe",
                    "ok": false,
                    "detail": error.message,
                    "fix": error.fix,
                }));
            }
        }
    }
    let data = json!({
        "healthy": healthy,
        "version": env!("CARGO_PKG_VERSION"),
        "os": env::consts::OS,
        "arch": env::consts::ARCH,
        "auth_required": false,
        "device_found": device_found,
        "interface_count": interfaces.len(),
        "active_effects": profile_value,
        "checks": checks,
    });
    let mut lines = vec![palette.bold(&format!(
        "mchose-k87 doctor · {}",
        if healthy {
            "healthy"
        } else {
            "attention needed"
        }
    ))];
    for check in data["checks"].as_array().expect("checks is an array") {
        let ok = check["ok"].as_bool().unwrap_or(false);
        let mark = if ok {
            palette.green("✓")
        } else {
            palette.red("✗")
        };
        lines.push(format!(
            "  {mark} {}: {}",
            check["name"].as_str().unwrap_or("check"),
            check["detail"].as_str().unwrap_or("")
        ));
    }
    let mut rendered = Rendered::new(
        data,
        lines.join("\n"),
        if healthy {
            "healthy".to_owned()
        } else {
            "unhealthy".to_owned()
        },
        if healthy {
            vec![
                "Inspect lighting: mchose-k87 info".to_owned(),
                "Read state: mchose-k87 light status --json".to_owned(),
            ]
        } else {
            vec!["Connect USB/2.4G and retry: mchose-k87 doctor --json".to_owned()]
        },
    );
    if !healthy {
        rendered.warnings.push(Warning {
            code: "DOCTOR_UNHEALTHY",
            message: "One or more readiness checks failed.".to_owned(),
            fix: "Connect the keyboard with USB or 2.4G and verify that no other utility blocks its HID interface.".to_owned(),
        });
    }
    Ok(rendered)
}

fn open_keyboard(cli: &Cli) -> Result<Keyboard<crate::device::HidApiTransport>, AppError> {
    Keyboard::open(cli.pid, cli.verbose, cli.timeout_ms)
}

fn execute_set(cli: &Cli, args: &SetArgs, palette: &Palette) -> Result<Rendered, AppError> {
    if args.effect.is_none()
        && args.color.is_none()
        && args.brightness.is_none()
        && args.speed.is_none()
        && args.direction.is_none()
        && !args.random_color
    {
        return Err(AppError::usage(
            "light set has nothing to change",
            "Pass --effect, --color, --brightness, --speed, --direction, or --random-color. Preview with --dry-run.",
        ));
    }
    let mut keyboard = open_keyboard(cli)?;
    let profile = keyboard.profile_config()?;
    let effect = match &args.effect {
        Some(value) => args.zone.resolve_effect(value)?,
        None => args
            .zone
            .resolve_effect(&profile.active_effects().get(args.zone).to_string())?,
    };
    let stored = keyboard.get_effect_params(args.zone, effect.id)?;
    let brightness = args.brightness.unwrap_or({
        if stored.enabled || stored.brightness > 0 {
            stored.brightness
        } else {
            100
        }
    });
    let speed_raw = args.speed.map_or(stored.speed_raw, |value| value - 1);
    let direction = args.direction.unwrap_or(stored.direction);
    let mut color_index = stored.color_index;
    let (mut red, mut green, mut blue) = (stored.red, stored.green, stored.blue);
    if let Some(color) = &args.color {
        [red, green, blue] = parse_color(color)?;
        color_index = CUSTOM_COLOR_INDEX;
    } else if args.random_color {
        color_index = RANDOM_COLOR_INDEX;
    }
    let params = EffectParams {
        enabled: true,
        brightness,
        speed_raw,
        color_index,
        direction,
        red,
        green,
        blue,
    };
    let transaction = if !args.dry_run && args.zone == Zone::Indicator {
        Some(indicator::begin_transaction()?)
    } else {
        None
    };
    let result = keyboard.apply_effect(args.zone, effect, params, args.dry_run)?;
    if let Some(transaction) = transaction {
        transaction.cancel_and_finish()?;
    }
    Ok(render::mutation(&result, palette))
}

fn execute_on(
    cli: &Cli,
    zone: Zone,
    dry_run: bool,
    palette: &Palette,
) -> Result<Rendered, AppError> {
    let mut keyboard = open_keyboard(cli)?;
    let profile = keyboard.profile_config()?;
    let effect_id = profile.active_effects().get(zone);
    let effect = zone.find_effect(effect_id).ok_or_else(|| {
        AppError::protocol(format!(
            "{} is using unknown effect ID {effect_id}",
            zone.label()
        ))
    })?;
    let stored = keyboard.get_effect_params(zone, effect_id)?;
    let transaction = if !dry_run && zone == Zone::Indicator {
        Some(indicator::begin_transaction()?)
    } else {
        None
    };
    let result = if stored.enabled && stored.brightness > 0 {
        keyboard.use_effect(zone, effect, dry_run)?
    } else {
        let mut params = stored;
        params.enabled = true;
        if params.brightness == 0 {
            params.brightness = 100;
        }
        keyboard.apply_effect(zone, effect, params, dry_run)?
    };
    if let Some(transaction) = transaction {
        transaction.cancel_and_finish()?;
    }
    Ok(render::mutation(&result, palette))
}

fn completions(shell: clap_complete::Shell) -> Rendered {
    let mut command = Cli::command();
    let mut bytes = Vec::new();
    clap_complete::generate(shell, &mut command, "mchose-k87", &mut bytes);
    let script = String::from_utf8(bytes).expect("clap completions are UTF-8");
    let data = json!({"shell": shell.to_string(), "script": script});
    Rendered::new(
        data,
        script.trim_end().to_owned(),
        script.trim_end().to_owned(),
        Vec::new(),
    )
}

fn emit_rendered(cli: &Cli, rendered: Rendered, started: Instant) -> Result<(), AppError> {
    let mut data = with_next_steps(rendered.data, &rendered.next_steps);
    data = select_fields(&data, cli.fields.as_deref())?;
    if cli.json {
        let output = success_json(
            &data,
            &rendered.warnings,
            started.elapsed(),
            rendered.dry_run,
        )?;
        return write_stdout(&output);
    }
    let stderr_palette = Palette::stderr(cli.no_color, false);
    for warning in &rendered.warnings {
        write_stderr(&format!(
            "{}: {} {}\nFix: {}",
            stderr_palette.yellow("warning"),
            warning.code,
            warning.message,
            warning.fix
        ))?;
    }
    if cli.quiet {
        return write_stdout(&rendered.quiet);
    }
    let mut human = rendered.human;
    if !rendered.next_steps.is_empty() {
        human.push_str("\n\nNext steps:\n");
        for step in &rendered.next_steps {
            human.push_str("  ");
            human.push_str(step);
            human.push('\n');
        }
        human = human.trim_end().to_owned();
    }
    write_stdout(&human)
}

fn emit_error(error: &AppError, json_mode: bool, no_color: bool) -> u8 {
    if error.code == "BROKEN_PIPE" {
        return error.exit_code;
    }
    let written = if json_mode {
        serde_json::to_string_pretty(&error.payload())
            .map_err(|_| AppError::hid_io("cannot serialize error"))
            .and_then(|text| write_stderr(&text))
    } else {
        let palette = Palette::stderr(no_color, false);
        let message = format!(
            "{}\n{}\nFix: {}\nDocs: https://github.com/stupid1t/mchose-k87#troubleshooting",
            palette.red(&format!("mchose-k87: error [{}]", error.code)),
            error.message,
            error.fix
        );
        write_stderr(&message)
    };
    if written.is_err() {
        return error.exit_code;
    }
    error.exit_code
}

fn emit_help_json(cli: &Cli, started: Instant) -> u8 {
    let data = json!({
        "name": "mchose-k87",
        "version": env!("CARGO_PKG_VERSION"),
        "description": "Lighting, device-status, performance, and system control for the MCHOSE K87 V3 keyboard",
        "output_schema_version": crate::output::OUTPUT_SCHEMA_VERSION,
        "commands": {
            "doctor": {"description": "Diagnose binary, HID backend, device, and read-only protocol health", "auth_required": false, "exit_zero_when_diagnostics_complete": true},
            "devices": {"description": "List supported HID interfaces", "output": "array"},
            "info": {"description": "Show keyboard, firmware, and active effects", "output": "object"},
            "device status": {"description": "Read battery, charging, firmware, connection, profile-slot, wheel-key, and calibration status"},
            "effects": {"description": "List effects for a zone", "flags": {"zone": {"type": "string", "required": true, "enum": ["backlight", "indicator", "ambient"]}}},
            "light status": {"description": "Show active effect and effective output state", "flags": {"zone": {"type": "string", "required": false}}},
            "light get": {"description": "Read saved effect parameters", "flags": {"zone": {"type": "string", "required": true}, "effect": {"type": "string", "required": false}}},
            "light set": {"description": "Modify and activate an effect", "mutates": true, "supports_dry_run": true},
            "light use": {"description": "Activate a saved effect", "mutates": true, "supports_dry_run": true},
            "light off": {"description": "Disable one zone output", "mutates": true, "supports_dry_run": true},
            "light on": {"description": "Enable one zone output", "mutates": true, "supports_dry_run": true},
            "settings get": {"description": "Read report rate, sleep, Win lock, and Mac mode"},
            "settings set": {"description": "Change performance or system settings", "mutates": true, "supports_dry_run": true, "flags": {"report_rate": {"type": "integer", "enum": [1000, 2000, 4000, 8000]}, "sleep_minutes": {"type": "integer", "range": [60, 1800], "step": 30}, "never_sleep": {"type": "boolean"}, "win_lock": {"type": "boolean"}, "mac_mode": {"type": "boolean"}}},
            "profile list": {"description": "Show the active fixed onboard profile slot and slot count"},
            "profile switch": {"description": "Switch to another onboard profile slot by zero-based index", "mutates": true, "supports_dry_run": true},
            "scheme list/get/save/rename/delete/apply": {"description": "CRUD and apply local custom lighting schemes for all three zones", "mutates": true, "delete_requires_yes": true, "apply_supports_dry_run": true, "limit": 27},
            "fn list": {"description": "Query verified FN shortcuts", "filters": {"mode": ["all", "windows", "mac"], "category": ["all", "system", "lighting", "connection", "multimedia"]}},
            "manual": {"description": "Return embedded K87 V3 operation manual sections", "topics": ["all", "overview", "connection", "shortcuts", "lighting", "multimedia", "power", "driver", "charging"]},
            "indicator set/apply/off/status/scene": {"description": "Indicator-only raw state, user-defined scenes, optional TTL with built-in standby fallback", "mutates": true, "supports_dry_run": true, "ttl": {"automatic_fallback": {"effect": "rainbow", "brightness": 50, "speed": 3}, "stale_timer_rule": "newest write increments revision and invalidates older timers"}},
            "completions": {"description": "Generate shell completions", "arguments": {"shell": ["bash", "zsh", "fish", "powershell", "elvish"]}},
        },
        "global_flags": {
            "json": {"type": "boolean", "default": false},
            "quiet": {"type": "boolean", "default": false, "conflicts": ["json"]},
            "fields": {"type": "string", "requires": "json"},
            "no_color": {"type": "boolean", "default": false},
            "verbose": {"type": "boolean", "default": false},
            "pid": {"type": "integer", "default": "0x1015", "env": "MCHOSE_K87_PID"},
            "timeout_ms": {"type": "integer", "default": 1200, "env": "MCHOSE_K87_TIMEOUT_MS"},
        },
        "exit_codes": {"0": "success", "1": "general/HID I/O error", "2": "usage/input error", "3": "device not found", "4": "permission denied", "75": "temporary timeout", "76": "protocol error", "78": "configuration error", "141": "stdout pipe closed"},
        "examples": ["mchose-k87 doctor --json", "mchose-k87 indicator scene save --name busy --effect flow --color '#2563EB' --brightness 80 --speed 5", "mchose-k87 indicator apply --name busy --ttl 10s --json", "mchose-k87 indicator status --json", "mchose-k87 fn list --mode windows", "mchose-k87 manual --topic lighting --json", "mchose-k87 scheme apply --name office --dry-run --json"],
    });
    match success_json(&data, &[], started.elapsed(), None).and_then(|text| write_stdout(&text)) {
        Ok(()) => EXIT_OK,
        Err(error) => emit_error(&error, cli.json, cli.no_color),
    }
}
