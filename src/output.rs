use std::env;
use std::io::{self, IsTerminal, Write};
use std::time::Duration;

use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::error::{AppError, EXIT_GENERAL};

pub const OUTPUT_SCHEMA_VERSION: &str = "1.0";

#[derive(Debug, Clone, Serialize)]
pub struct Warning {
    pub code: &'static str,
    pub message: String,
    pub fix: String,
}

#[derive(Serialize)]
struct SuccessEnvelope<'a> {
    status: &'static str,
    data: &'a Value,
    warnings: &'a [Warning],
    metadata: Metadata,
    #[serde(skip_serializing_if = "Option::is_none")]
    dry_run: Option<bool>,
}

#[derive(Serialize)]
struct Metadata {
    schema_version: &'static str,
    duration_ms: u64,
}

pub fn success_json(
    data: &Value,
    warnings: &[Warning],
    elapsed: Duration,
    dry_run: Option<bool>,
) -> Result<String, AppError> {
    let envelope = SuccessEnvelope {
        status: "ok",
        data,
        warnings,
        metadata: Metadata {
            schema_version: OUTPUT_SCHEMA_VERSION,
            duration_ms: elapsed.as_millis().min(u128::from(u64::MAX)) as u64,
        },
        dry_run,
    };
    serde_json::to_string_pretty(&envelope).map_err(|error| {
        AppError::new(
            "OUTPUT_SERIALIZATION_ERROR",
            error.to_string(),
            "Report this as a CLI bug.",
            EXIT_GENERAL,
        )
    })
}

pub fn select_fields(value: &Value, fields: Option<&str>) -> Result<Value, AppError> {
    let Some(fields) = fields else {
        return Ok(value.clone());
    };
    if fields.trim().eq_ignore_ascii_case("all") {
        return Ok(value.clone());
    }
    let requested = fields
        .split(',')
        .map(str::trim)
        .filter(|field| !field.is_empty())
        .collect::<Vec<_>>();
    if requested.is_empty() {
        return Err(AppError::input(
            "--fields cannot be empty",
            "Use comma-separated top-level fields, for example: --fields zone,effect_id,params",
        ));
    }
    match value {
        Value::Object(object) => filter_object(object, &requested),
        Value::Array(items) => {
            let mut output = Vec::with_capacity(items.len());
            for item in items {
                let Some(object) = item.as_object() else {
                    return Err(AppError::input(
                        "--fields requires objects in list output",
                        "Run the command without --fields to see its full shape",
                    ));
                };
                output.push(filter_object(object, &requested)?);
            }
            Ok(Value::Array(output))
        }
        _ => Err(AppError::input(
            "--fields cannot be applied to scalar output",
            "Run the command without --fields or request --json",
        )),
    }
}

fn filter_object(object: &Map<String, Value>, requested: &[&str]) -> Result<Value, AppError> {
    let unknown = requested
        .iter()
        .copied()
        .filter(|field| !object.contains_key(*field))
        .collect::<Vec<_>>();
    if !unknown.is_empty() {
        let available = object.keys().cloned().collect::<Vec<_>>().join(", ");
        return Err(AppError::input(
            format!("unknown output field(s): {}", unknown.join(", ")),
            format!("Available fields: {available}"),
        ));
    }
    let mut filtered = Map::new();
    for field in requested {
        filtered.insert((*field).to_owned(), object[*field].clone());
    }
    Ok(Value::Object(filtered))
}

pub fn with_next_steps(mut data: Value, next_steps: &[String]) -> Value {
    if !next_steps.is_empty() {
        if let Some(object) = data.as_object_mut() {
            object.insert("next_steps".to_owned(), json!(next_steps));
        }
    }
    data
}

pub struct Palette {
    enabled: bool,
}

impl Palette {
    pub fn stdout(no_color: bool, json_mode: bool) -> Self {
        Self {
            enabled: should_color(no_color, json_mode, io::stdout().is_terminal()),
        }
    }

    pub fn stderr(no_color: bool, json_mode: bool) -> Self {
        Self {
            enabled: should_color(no_color, json_mode, io::stderr().is_terminal()),
        }
    }

    pub fn green(&self, text: &str) -> String {
        self.paint("32", text)
    }

    pub fn red(&self, text: &str) -> String {
        self.paint("31", text)
    }

    pub fn yellow(&self, text: &str) -> String {
        self.paint("33", text)
    }

    pub fn cyan(&self, text: &str) -> String {
        self.paint("36", text)
    }

    pub fn dim(&self, text: &str) -> String {
        self.paint("2", text)
    }

    pub fn bold(&self, text: &str) -> String {
        self.paint("1", text)
    }

    fn paint(&self, code: &str, text: &str) -> String {
        if self.enabled {
            format!("\x1b[{code}m{text}\x1b[0m")
        } else {
            text.to_owned()
        }
    }
}

fn should_color(no_color: bool, json_mode: bool, is_terminal: bool) -> bool {
    if no_color || json_mode {
        return false;
    }
    if env::var_os("FORCE_COLOR").is_some_and(|value| !value.is_empty()) {
        return true;
    }
    if env::var_os("NO_COLOR").is_some_and(|value| !value.is_empty()) {
        return false;
    }
    if env::var("TERM").is_ok_and(|value| value == "dumb") {
        return false;
    }
    if env::var("CI").is_ok_and(|value| value == "true" || value == "1") {
        return false;
    }
    is_terminal
}

pub fn write_stdout(text: &str) -> Result<(), AppError> {
    let mut stdout = io::stdout().lock();
    if let Err(error) = writeln!(stdout, "{text}").and_then(|_| stdout.flush()) {
        if error.kind() == io::ErrorKind::BrokenPipe {
            return Err(AppError::new("BROKEN_PIPE", "output pipe closed", "", 141));
        }
        return Err(AppError::new(
            "OUTPUT_WRITE_ERROR",
            error.to_string(),
            "Check stdout redirection permissions.",
            EXIT_GENERAL,
        ));
    }
    Ok(())
}

pub fn write_stderr(text: &str) -> Result<(), AppError> {
    let mut stderr = io::stderr().lock();
    writeln!(stderr, "{text}")
        .and_then(|_| stderr.flush())
        .map_err(|error| {
            AppError::new(
                "OUTPUT_WRITE_ERROR",
                error.to_string(),
                "Check stderr redirection permissions.",
                EXIT_GENERAL,
            )
        })
}
