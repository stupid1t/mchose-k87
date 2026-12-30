use std::collections::BTreeMap;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use hidapi::{HidApi, HidDevice, HidError};
use serde::Serialize;

use crate::error::AppError;
use crate::protocol::{
    ActiveEffects, CMD_GET_LIGHT, CMD_GET_PROFILE, CMD_SET_LIGHT, CMD_SET_MODE, CMD_SET_PROFILE,
    EffectDefinition, EffectParams, Packet, ProfileConfig, SUPPORTED_PRODUCT_IDS, VENDOR_ID, Zone,
    decode_packet, encode_packet, product_name, report_bytes,
};

pub const VENDOR_USAGE_PAGE: u16 = 0xFF80;
pub const VENDOR_USAGE: u16 = 0x01;

#[derive(Debug, Clone, Serialize)]
pub struct InterfaceInfo {
    pub vendor_id: String,
    pub product_id: String,
    pub product: String,
    pub manufacturer: String,
    pub serial: String,
    pub firmware_release: u16,
    pub usage_page: String,
    pub usage: String,
    pub interface: i32,
}

impl InterfaceInfo {
    fn from_hid(info: &hidapi::DeviceInfo) -> Self {
        Self {
            vendor_id: format!("0x{:04X}", info.vendor_id()),
            product_id: format!("0x{:04X}", info.product_id()),
            product: info
                .product_string()
                .unwrap_or_else(|| product_name(info.product_id()))
                .to_owned(),
            manufacturer: info.manufacturer_string().unwrap_or("MCHOSE").to_owned(),
            serial: info.serial_number().unwrap_or("").to_owned(),
            firmware_release: info.release_number(),
            usage_page: format!("0x{:04X}", info.usage_page()),
            usage: format!("0x{:02X}", info.usage()),
            interface: info.interface_number(),
        }
    }
}

pub fn enumerate_supported(pid: Option<u16>) -> Result<Vec<InterfaceInfo>, AppError> {
    let api = HidApi::new()?;
    let pids = pid.map_or_else(|| SUPPORTED_PRODUCT_IDS.to_vec(), |value| vec![value]);
    let devices = api
        .device_list()
        .filter(|info| {
            info.vendor_id() == VENDOR_ID
                && pids.contains(&info.product_id())
                && info.usage_page() == VENDOR_USAGE_PAGE
                && info.usage() == VENDOR_USAGE
        })
        .map(InterfaceInfo::from_hid)
        .collect();
    Ok(devices)
}

pub trait Transport {
    fn write_report(&mut self, report: &[u8]) -> Result<usize, AppError>;
    fn read_report(&mut self, timeout_ms: i32) -> Result<Vec<u8>, AppError>;
}

pub struct HidApiTransport {
    device: HidDevice,
}

impl Transport for HidApiTransport {
    fn write_report(&mut self, report: &[u8]) -> Result<usize, AppError> {
        self.device.write(report).map_err(AppError::from)
    }

    fn read_report(&mut self, timeout_ms: i32) -> Result<Vec<u8>, AppError> {
        let mut buffer = [0u8; 64];
        let count = self
            .device
            .read_timeout(&mut buffer, timeout_ms)
            .map_err(AppError::from)?;
        Ok(buffer[..count].to_vec())
    }
}

pub struct Keyboard<T: Transport> {
    transport: T,
    pub interface: InterfaceInfo,
    sequence: u8,
    verbose: bool,
    timeout_ms: i32,
}

impl Keyboard<HidApiTransport> {
    pub fn open(pid: Option<u16>, verbose: bool, timeout_ms: u32) -> Result<Self, AppError> {
        let api = HidApi::new().map_err(|error| {
            if error
                .to_string()
                .to_ascii_lowercase()
                .contains("permission")
            {
                AppError::permission(error.to_string())
            } else {
                AppError::hid_io(error.to_string())
            }
        })?;
        let pids = pid.map_or_else(|| SUPPORTED_PRODUCT_IDS.to_vec(), |value| vec![value]);
        let info = api
            .device_list()
            .find(|info| {
                info.vendor_id() == VENDOR_ID
                    && pids.contains(&info.product_id())
                    && info.usage_page() == VENDOR_USAGE_PAGE
                    && info.usage() == VENDOR_USAGE
            })
            .ok_or_else(|| {
                let expected =
                    pid.map_or_else(|| "0x1015".to_owned(), |value| format!("0x{value:04X}"));
                AppError::device_not_found(format!(
                    "no K87 V3 lighting HID interface was found (expected PID {expected})"
                ))
            })?;
        let interface = InterfaceInfo::from_hid(info);
        let device = info.open_device(&api).map_err(|error: HidError| {
            let message = error.to_string();
            if message.to_ascii_lowercase().contains("permission") {
                AppError::permission(message)
            } else {
                AppError::hid_io(message)
            }
        })?;
        let seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .subsec_nanos() as u8;
        Ok(Self {
            transport: HidApiTransport { device },
            interface,
            sequence: seed,
            verbose,
            timeout_ms: i32::try_from(timeout_ms).unwrap_or(i32::MAX),
        })
    }
}

impl<T: Transport> Keyboard<T> {
    pub fn new(transport: T, interface: InterfaceInfo, verbose: bool, timeout_ms: u32) -> Self {
        Self {
            transport,
            interface,
            sequence: 0,
            verbose,
            timeout_ms: timeout_ms.min(i32::MAX as u32) as i32,
        }
    }

    pub fn transport(&self) -> &T {
        &self.transport
    }

    fn next_sequence(&mut self) -> u8 {
        let current = self.sequence;
        self.sequence = self.sequence.wrapping_add(1);
        current
    }

    fn log_frame(&self, label: &str, bytes: &[u8]) {
        if self.verbose {
            let visible = &bytes[..bytes.len().min(24)];
            eprintln!("[hid] {label} {}", hex_bytes(visible));
        }
    }

    pub fn request(&mut self, command: u16, payload: &[u8]) -> Result<Vec<u8>, AppError> {
        let sequence = self.next_sequence();
        let frame = encode_packet(command, payload, sequence)?;
        let report = report_bytes(&frame);
        self.log_frame("TX", &report);
        let written = self.transport.write_report(&report)?;
        if written != report.len() {
            return Err(AppError::hid_io(format!(
                "short HID write: wrote {written} of {} bytes",
                report.len()
            )));
        }
        let deadline = Instant::now() + Duration::from_millis(self.timeout_ms.max(1) as u64);
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            let timeout = i32::try_from(remaining.as_millis())
                .unwrap_or(i32::MAX)
                .max(1);
            let raw = self.transport.read_report(timeout)?;
            if raw.is_empty() {
                continue;
            }
            self.log_frame("RX", &raw);
            let response: Packet = match decode_packet(&raw) {
                Ok(packet) => packet,
                Err(_) => continue,
            };
            if response.command != command || response.sequence != sequence {
                continue;
            }
            if response.version != 1 {
                return Err(AppError::protocol(format!(
                    "unsupported response version {}",
                    response.version
                )));
            }
            return Ok(response.payload);
        }
        Err(AppError::timeout(format!(
            "keyboard did not answer command 0x{command:04X} within {} ms",
            self.timeout_ms
        )))
    }

    pub fn profile_config(&mut self) -> Result<ProfileConfig, AppError> {
        let payload = self.request(CMD_GET_PROFILE, &[0])?;
        ProfileConfig::from_bytes(&payload)
    }

    pub fn get_effect_params(
        &mut self,
        zone: Zone,
        effect_id: u8,
    ) -> Result<EffectParams, AppError> {
        let payload = self.request(CMD_GET_LIGHT, &[zone.config_index(), effect_id, 1])?;
        EffectParams::from_bytes(&payload)
    }

    fn require_ok(&self, action: &str, payload: &[u8]) -> Result<(), AppError> {
        if payload.first() == Some(&0) {
            Ok(())
        } else {
            Err(AppError::protocol(format!(
                "device rejected {action}: {payload:?}"
            )))
        }
    }

    fn set_effect_params(
        &mut self,
        zone: Zone,
        effect_id: u8,
        params: EffectParams,
    ) -> Result<(), AppError> {
        let mut payload = vec![zone.config_index(), effect_id];
        payload.extend_from_slice(&params.to_bytes());
        let response = self.request(CMD_SET_LIGHT, &payload)?;
        self.require_ok("lighting parameters", &response)
    }

    fn set_effect_mode(&mut self, zone: Zone, effect_id: u8) -> Result<(), AppError> {
        let response = self.request(CMD_SET_MODE, &[0, zone.band_index(), effect_id])?;
        self.require_ok("lighting mode", &response)
    }

    fn set_profile_config(&mut self, profile: ProfileConfig) -> Result<(), AppError> {
        let response = self.request(CMD_SET_PROFILE, &profile.to_bytes())?;
        self.require_ok("profile output flags", &response)
    }

    fn plan(
        &mut self,
        action: &str,
        command: u16,
        payload: &[u8],
    ) -> Result<PlannedReport, AppError> {
        let sequence = self.next_sequence();
        let frame = encode_packet(command, payload, sequence)?;
        let report = report_bytes(&frame);
        Ok(PlannedReport {
            action: action.to_owned(),
            command: format!("0x{command:04X}"),
            sequence,
            report: hex_bytes(&report),
        })
    }

    pub fn apply_effect(
        &mut self,
        zone: Zone,
        effect: EffectDefinition,
        params: EffectParams,
        dry_run: bool,
    ) -> Result<MutationResult, AppError> {
        let before_profile = self.profile_config()?;
        let before_stored = self.get_effect_params(zone, effect.id)?;
        let mode_matches = before_profile.active_effects().get(zone) == effect.id;
        let output_enabled = before_profile.zone_enabled(zone);
        let params_match = before_stored == params;
        let already_done = mode_matches && output_enabled && params_match;
        if already_done {
            return Ok(MutationResult {
                zone,
                effect,
                enabled: true,
                dry_run,
                changed: false,
                params: ParamsView::from_params(params, params.enabled),
                active: before_profile.active_effects(),
                planned_reports: Vec::new(),
            });
        }

        let mut planned = Vec::new();
        let mut predicted_profile = before_profile;
        if !params_match {
            if dry_run {
                let mut payload = vec![zone.config_index(), effect.id];
                payload.extend_from_slice(&params.to_bytes());
                planned.push(self.plan("set_effect_params", CMD_SET_LIGHT, &payload)?);
            } else {
                self.set_effect_params(zone, effect.id, params)?;
            }
        }
        if !mode_matches {
            if dry_run {
                planned.push(self.plan(
                    "set_effect_mode",
                    CMD_SET_MODE,
                    &[0, zone.band_index(), effect.id],
                )?);
            } else {
                self.set_effect_mode(zone, effect.id)?;
            }
            predicted_profile = with_active_effect(predicted_profile, zone, effect.id);
        }
        if !output_enabled {
            predicted_profile = predicted_profile.with_zone_enabled(zone, true);
            if dry_run {
                planned.push(self.plan(
                    "enable_zone_output",
                    CMD_SET_PROFILE,
                    &predicted_profile.to_bytes(),
                )?);
            } else {
                self.set_profile_config(predicted_profile)?;
            }
        }

        if dry_run {
            return Ok(MutationResult {
                zone,
                effect,
                enabled: true,
                dry_run: true,
                changed: true,
                params: ParamsView::from_params(params, params.enabled),
                active: predicted_profile.active_effects(),
                planned_reports: planned,
            });
        }

        let after_profile = self.profile_config()?;
        let after_stored = self.get_effect_params(zone, effect.id)?;
        if after_stored != params {
            return Err(AppError::protocol(
                "read-back parameters do not match the requested values",
            ));
        }
        if after_profile.active_effects().get(zone) != effect.id {
            return Err(AppError::protocol(format!(
                "device did not activate effect {} (active ID is {})",
                effect.id,
                after_profile.active_effects().get(zone)
            )));
        }
        if !after_profile.zone_enabled(zone) {
            return Err(AppError::protocol(format!(
                "device did not enable the {} output",
                zone.label()
            )));
        }
        Ok(MutationResult {
            zone,
            effect,
            enabled: true,
            dry_run: false,
            changed: true,
            params: ParamsView::from_params(after_stored, true),
            active: after_profile.active_effects(),
            planned_reports: Vec::new(),
        })
    }

    pub fn use_effect(
        &mut self,
        zone: Zone,
        effect: EffectDefinition,
        dry_run: bool,
    ) -> Result<MutationResult, AppError> {
        let before_profile = self.profile_config()?;
        let stored = self.get_effect_params(zone, effect.id)?;
        let mode_matches = before_profile.active_effects().get(zone) == effect.id;
        let output_enabled = before_profile.zone_enabled(zone);
        if mode_matches && output_enabled {
            return Ok(MutationResult {
                zone,
                effect,
                enabled: stored.enabled && stored.brightness > 0,
                dry_run,
                changed: false,
                params: ParamsView::from_params(stored, stored.enabled && stored.brightness > 0),
                active: before_profile.active_effects(),
                planned_reports: Vec::new(),
            });
        }
        let mut planned = Vec::new();
        let mut predicted_profile = before_profile;
        if !mode_matches {
            if dry_run {
                planned.push(self.plan(
                    "set_effect_mode",
                    CMD_SET_MODE,
                    &[0, zone.band_index(), effect.id],
                )?);
            } else {
                self.set_effect_mode(zone, effect.id)?;
            }
            predicted_profile = with_active_effect(predicted_profile, zone, effect.id);
        }
        if !output_enabled {
            predicted_profile = predicted_profile.with_zone_enabled(zone, true);
            if dry_run {
                planned.push(self.plan(
                    "enable_zone_output",
                    CMD_SET_PROFILE,
                    &predicted_profile.to_bytes(),
                )?);
            } else {
                self.set_profile_config(predicted_profile)?;
            }
        }
        if dry_run {
            return Ok(MutationResult {
                zone,
                effect,
                enabled: stored.enabled && stored.brightness > 0,
                dry_run: true,
                changed: true,
                params: ParamsView::from_params(stored, stored.enabled && stored.brightness > 0),
                active: predicted_profile.active_effects(),
                planned_reports: planned,
            });
        }
        let after_profile = self.profile_config()?;
        if after_profile.active_effects().get(zone) != effect.id
            || !after_profile.zone_enabled(zone)
        {
            return Err(AppError::protocol(
                "device did not activate the requested effect and output",
            ));
        }
        Ok(MutationResult {
            zone,
            effect,
            enabled: stored.enabled && stored.brightness > 0,
            dry_run: false,
            changed: true,
            params: ParamsView::from_params(stored, stored.enabled && stored.brightness > 0),
            active: after_profile.active_effects(),
            planned_reports: Vec::new(),
        })
    }

    pub fn disable_zone(&mut self, zone: Zone, dry_run: bool) -> Result<DisableResult, AppError> {
        let before = self.profile_config()?;
        let effect_id = before.active_effects().get(zone);
        let effect = zone
            .effects()
            .iter()
            .copied()
            .find(|item| item.id == effect_id);
        if !before.zone_enabled(zone) {
            return Ok(DisableResult {
                zone,
                effect_id,
                effect,
                enabled: false,
                dry_run,
                changed: false,
                active: before.active_effects(),
                planned_reports: Vec::new(),
            });
        }
        let updated = before.with_zone_enabled(zone, false);
        let mut planned = Vec::new();
        if dry_run {
            planned.push(self.plan("disable_zone_output", CMD_SET_PROFILE, &updated.to_bytes())?);
        } else {
            self.set_profile_config(updated)?;
            let after = self.profile_config()?;
            if after.zone_enabled(zone) {
                return Err(AppError::protocol(format!(
                    "device did not disable the {} output",
                    zone.label()
                )));
            }
        }
        Ok(DisableResult {
            zone,
            effect_id,
            effect,
            enabled: false,
            dry_run,
            changed: true,
            active: updated.active_effects(),
            planned_reports: planned,
        })
    }

    pub fn status(&mut self, zone: Zone) -> Result<StatusResult, AppError> {
        let profile = self.profile_config()?;
        let effect_id = profile.active_effects().get(zone);
        let effect = zone
            .effects()
            .iter()
            .copied()
            .find(|item| item.id == effect_id);
        let stored = self.get_effect_params(zone, effect_id)?;
        let zone_enabled = profile.zone_enabled(zone);
        let effective = zone_enabled && stored.enabled && stored.brightness > 0;
        Ok(StatusResult {
            zone,
            effect_id,
            effect,
            active: profile.active_effects(),
            zone_enabled,
            params: ParamsView::from_params(stored, effective),
        })
    }
}

fn with_active_effect(mut profile: ProfileConfig, zone: Zone, effect_id: u8) -> ProfileConfig {
    match zone {
        Zone::Backlight => profile.backlight_effect = effect_id,
        Zone::Indicator => profile.indicator_effect = effect_id,
        Zone::Ambient => profile.ambient_effect = effect_id,
    }
    profile
}

pub fn hex_bytes(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<Vec<_>>()
        .join(" ")
}

#[derive(Debug, Clone, Serialize)]
pub struct PlannedReport {
    pub action: String,
    pub command: String,
    pub sequence: u8,
    pub report: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ParamsView {
    pub enabled: bool,
    pub stored_enabled: bool,
    pub brightness: u8,
    pub speed: u8,
    pub speed_raw: u8,
    pub color_index: u8,
    pub color: Option<String>,
    pub rgb: [u8; 3],
    pub direction: u8,
}

impl ParamsView {
    pub(crate) fn from_params(params: EffectParams, effective_enabled: bool) -> Self {
        Self {
            enabled: effective_enabled,
            stored_enabled: params.enabled,
            brightness: params.brightness,
            speed: params.speed(),
            speed_raw: params.speed_raw,
            color_index: params.color_index,
            color: (params.color_index == crate::protocol::CUSTOM_COLOR_INDEX)
                .then(|| params.color()),
            rgb: [params.red, params.green, params.blue],
            direction: params.direction,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct MutationResult {
    pub zone: Zone,
    pub effect: EffectDefinition,
    pub enabled: bool,
    pub dry_run: bool,
    pub changed: bool,
    pub params: ParamsView,
    pub active: ActiveEffects,
    pub planned_reports: Vec<PlannedReport>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DisableResult {
    pub zone: Zone,
    pub effect_id: u8,
    pub effect: Option<EffectDefinition>,
    pub enabled: bool,
    pub dry_run: bool,
    pub changed: bool,
    pub active: ActiveEffects,
    pub planned_reports: Vec<PlannedReport>,
}

#[derive(Debug, Clone, Serialize)]
pub struct StatusResult {
    pub zone: Zone,
    pub effect_id: u8,
    pub effect: Option<EffectDefinition>,
    pub active: ActiveEffects,
    pub zone_enabled: bool,
    pub params: ParamsView,
}

pub type ActiveMap = BTreeMap<String, u8>;
