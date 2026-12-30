use std::fmt;

use serde::Serialize;
use serde_json::Value;

pub const EXIT_OK: u8 = 0;
pub const EXIT_GENERAL: u8 = 1;
pub const EXIT_USAGE: u8 = 2;
pub const EXIT_NOT_FOUND: u8 = 3;
pub const EXIT_PERMISSION: u8 = 4;
pub const EXIT_TEMPORARY: u8 = 75;
pub const EXIT_PROTOCOL: u8 = 76;

#[derive(Debug, Clone)]
pub struct AppError {
    pub code: &'static str,
    pub message: String,
    pub fix: String,
    pub transient: bool,
    pub exit_code: u8,
    pub details: Option<Value>,
}

impl AppError {
    pub fn new(
        code: &'static str,
        message: impl Into<String>,
        fix: impl Into<String>,
        exit_code: u8,
    ) -> Self {
        Self {
            code,
            message: message.into(),
            fix: fix.into(),
            transient: false,
            exit_code,
            details: None,
        }
    }

    pub fn usage(message: impl Into<String>, fix: impl Into<String>) -> Self {
        Self::new("USAGE_ERROR", message, fix, EXIT_USAGE)
    }

    pub fn input(message: impl Into<String>, fix: impl Into<String>) -> Self {
        Self::new("INPUT_INVALID", message, fix, EXIT_USAGE)
    }

    pub fn device_not_found(message: impl Into<String>) -> Self {
        Self::new(
            "DEVICE_NOT_FOUND",
            message,
            "Connect the K87 V3 with its USB cable or 2.4G receiver, then run: mchose-k87 devices",
            EXIT_NOT_FOUND,
        )
    }

    pub fn protocol(message: impl Into<String>) -> Self {
        Self::new(
            "PROTOCOL_ERROR",
            message,
            "Reconnect the keyboard and update to the latest M HUB firmware. If it persists, run with --verbose and open an issue.",
            EXIT_PROTOCOL,
        )
    }

    pub fn timeout(message: impl Into<String>) -> Self {
        let mut error = Self::new(
            "HID_TIMEOUT",
            message,
            "Wake the keyboard, reconnect its 2.4G receiver or USB cable, then retry with a larger --timeout-ms if needed.",
            EXIT_TEMPORARY,
        );
        error.transient = true;
        error
    }

    pub fn hid_io(message: impl Into<String>) -> Self {
        Self::new(
            "HID_IO_ERROR",
            message,
            "Close M HUB, reconnect the keyboard, and run: mchose-k87 devices",
            EXIT_GENERAL,
        )
    }

    pub fn permission(message: impl Into<String>) -> Self {
        Self::new(
            "PERMISSION_DENIED",
            message,
            "Close other keyboard utilities and run from a normal desktop session, then retry: mchose-k87 info",
            EXIT_PERMISSION,
        )
    }

    pub fn not_found(message: impl Into<String>, fix: impl Into<String>) -> Self {
        Self::new("RESOURCE_NOT_FOUND", message, fix, EXIT_NOT_FOUND)
    }

    pub fn conflict(message: impl Into<String>, fix: impl Into<String>) -> Self {
        Self::new("RESOURCE_CONFLICT", message, fix, 5)
    }

    pub fn config(message: impl Into<String>, fix: impl Into<String>) -> Self {
        Self::new("CONFIG_INVALID", message, fix, 78)
    }

    pub fn with_details(mut self, details: Value) -> Self {
        self.details = Some(details);
        self
    }

    pub fn payload(&self) -> ErrorPayload<'_> {
        ErrorPayload {
            status: "error",
            error: ErrorBody {
                code: self.code,
                message: &self.message,
                fix: &self.fix,
                transient: self.transient,
                details: self.details.as_ref(),
            },
        }
    }
}

impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}] {}", self.code, self.message)
    }
}

impl std::error::Error for AppError {}

impl From<hidapi::HidError> for AppError {
    fn from(error: hidapi::HidError) -> Self {
        let message = error.to_string();
        if message.to_ascii_lowercase().contains("permission") {
            Self::permission(message)
        } else {
            Self::hid_io(message)
        }
    }
}

#[derive(Serialize)]
pub struct ErrorPayload<'a> {
    pub status: &'static str,
    pub error: ErrorBody<'a>,
}

#[derive(Serialize)]
pub struct ErrorBody<'a> {
    pub code: &'static str,
    pub message: &'a str,
    pub fix: &'a str,
    pub transient: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<&'a Value>,
}
