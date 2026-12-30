use std::collections::BTreeMap;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use hidapi::{HidApi, HidDevice, HidError};
use serde::Serialize;

use crate::error::AppError;
use crate::protocol::{
    ActiveEffects, CMD_GET_BASE_INFO, CMD_GET_BATTERY, CMD_GET_FW_VERSION, CMD_GET_LIGHT,
    CMD_GET_PROFILE, CMD_SET_LIGHT, CMD_SET_MODE, CMD_SET_PROFILE, CMD_SWITCH_PROFILE,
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
        self.apply_effect_with_output(zone, effect, params, true, dry_run)
    }

    pub fn apply_effect_with_output(
        &mut self,
        zone: Zone,
        effect: EffectDefinition,
        params: EffectParams,
        desired_output: bool,
        dry_run: bool,
    ) -> Result<MutationResult, AppError> {
        let before_profile = self.profile_config()?;
        let before_stored = self.get_effect_params(zone, effect.id)?;
        let mode_matches = before_profile.active_effects().get(zone) == effect.id;
        let output_enabled = before_profile.zone_enabled(zone);
        let params_match = before_stored == params;
        let already_done = mode_matches && output_enabled == desired_output && params_match;
        let effective_enabled = desired_output && params.enabled && params.brightness > 0;
        if already_done {
            return Ok(MutationResult {
                zone,
                effect,
                enabled: effective_enabled,
                dry_run,
                changed: false,
                params: ParamsView::from_params(params, effective_enabled),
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
        if output_enabled != desired_output {
            predicted_profile = predicted_profile.with_zone_enabled(zone, desired_output);
            if dry_run {
                planned.push(self.plan(
                    if desired_output {
                        "enable_zone_output"
                    } else {
                        "disable_zone_output"
                    },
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
                enabled: effective_enabled,
                dry_run: true,
                changed: true,
                params: ParamsView::from_params(params, effective_enabled),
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
        if after_profile.zone_enabled(zone) != desired_output {
            return Err(AppError::protocol(format!(
                "device did not {} the {} output",
                if desired_output { "enable" } else { "disable" },
                zone.label(),
            )));
        }
        Ok(MutationResult {
            zone,
            effect,
            enabled: effective_enabled,
            dry_run: false,
            changed: true,
            params: ParamsView::from_params(after_stored, effective_enabled),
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
        let effect = zone.find_effect(effect_id);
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
        let effect = zone.find_effect(effect_id);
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

    fn firmware_version(&mut self, component: u8) -> Result<String, AppError> {
        let payload = self.request(CMD_GET_FW_VERSION, &[component])?;
        if payload.len() < 2 {
            return Err(AppError::protocol(format!(
                "unexpected firmware response length {}; expected at least 2",
                payload.len()
            )));
        }
        Ok(format!(
            "{:X}",
            u16::from_le_bytes([payload[0], payload[1]])
        ))
    }

    pub fn device_status(&mut self) -> Result<DeviceStatus, AppError> {
        let base = parse_base_info(&self.request(CMD_GET_BASE_INFO, &[])?)?;
        let firmware_keyboard = self.firmware_version(0)?;
        let firmware_receiver = self.firmware_version(1)?;
        let battery_payload = self.request(CMD_GET_BATTERY, &[])?;
        if battery_payload.len() < 2 {
            return Err(AppError::protocol(format!(
                "unexpected battery response length {}; expected at least 2",
                battery_payload.len()
            )));
        }
        let (charging, battery_percent) =
            parse_charging_status(battery_payload[0], battery_payload[1]);
        Ok(DeviceStatus {
            product: self.interface.product.clone(),
            firmware: FirmwareVersions {
                keyboard: firmware_keyboard,
                receiver: firmware_receiver,
            },
            battery: BatteryStatus {
                percent: battery_percent,
                charging_status: charging,
            },
            connection: parse_connection_status(base.connect_status),
            game_safe_mode: if base.game_safe_mode <= 1 {
                "off".to_owned()
            } else {
                "unknown".to_owned()
            },
            profile: base.profile,
            wheel_key_mode: match base.wheel_key_mode {
                0 => "volume",
                1 => "brightness",
                2 => "wheel",
                _ => "unknown",
            }
            .to_owned(),
            calibration_rgb: base.calibration_rgb,
        })
    }

    pub fn settings(&mut self) -> Result<SettingsView, AppError> {
        Ok(SettingsView::from_profile(self.profile_config()?))
    }

    pub fn apply_settings(
        &mut self,
        patch: SettingsPatch,
        dry_run: bool,
    ) -> Result<SettingsMutation, AppError> {
        let before = self.profile_config()?;
        let mut updated = before;
        if let Some(hz) = patch.report_rate_hz {
            let raw = report_rate_raw(hz).ok_or_else(|| {
                AppError::input(
                    format!("unsupported report rate {hz} Hz"),
                    "Use one of: 1000, 2000, 4000, 8000",
                )
            })?;
            updated.report_rate = raw;
        }
        if let Some(minutes) = patch.sleep_minutes {
            if !(60..=1800).contains(&minutes) || minutes % 30 != 0 {
                return Err(AppError::input(
                    format!("unsupported sleep time {minutes} minutes"),
                    "Use a value from 60 to 1800 minutes in 30-minute steps",
                ));
            }
            updated.sleep_time = (minutes / 30) as u8;
        }
        if let Some(never_sleep) = patch.never_sleep {
            if never_sleep {
                updated.mode_byte |= 0x02;
            } else {
                updated.mode_byte &= !0x02;
            }
        }
        if let Some(win_lock) = patch.win_lock {
            updated.win_lock = u8::from(win_lock);
        }
        if let Some(mac_mode) = patch.mac_mode {
            updated.key_layer = u8::from(mac_mode);
        }

        let settings = SettingsView::from_profile(updated);
        if updated == before {
            return Ok(SettingsMutation {
                dry_run,
                changed: false,
                settings,
                planned_reports: Vec::new(),
            });
        }
        let planned = if dry_run {
            vec![self.plan("set_profile_settings", CMD_SET_PROFILE, &updated.to_bytes())?]
        } else {
            self.set_profile_config(updated)?;
            let verified = self.profile_config()?;
            if verified != updated {
                return Err(AppError::protocol(
                    "read-back settings do not match the requested profile configuration",
                ));
            }
            Vec::new()
        };
        Ok(SettingsMutation {
            dry_run,
            changed: true,
            settings: SettingsView::from_profile(if dry_run {
                updated
            } else {
                self.profile_config()?
            }),
            planned_reports: planned,
        })
    }

    pub fn profile_slots(&mut self) -> Result<ProfileSlotInfo, AppError> {
        Ok(parse_base_info(&self.request(CMD_GET_BASE_INFO, &[])?)?.profile)
    }

    pub fn switch_profile(
        &mut self,
        slot: u8,
        dry_run: bool,
    ) -> Result<ProfileSwitchResult, AppError> {
        let before = self.profile_slots()?;
        if slot >= before.onboard_count {
            return Err(AppError::input(
                format!("onboard profile slot {slot} does not exist"),
                format!(
                    "Valid slots are 0..{} based on the device-reported onboard count",
                    before.onboard_count.saturating_sub(1)
                ),
            ));
        }
        if before.active_index == slot {
            return Ok(ProfileSwitchResult {
                previous_slot: before.active_index,
                active_slot: slot,
                onboard_count: before.onboard_count,
                dry_run,
                changed: false,
                planned_reports: Vec::new(),
            });
        }
        if dry_run {
            return Ok(ProfileSwitchResult {
                previous_slot: before.active_index,
                active_slot: slot,
                onboard_count: before.onboard_count,
                dry_run: true,
                changed: true,
                planned_reports: vec![self.plan(
                    "switch_onboard_profile",
                    CMD_SWITCH_PROFILE,
                    &[slot],
                )?],
            });
        }
        let response = self.request(CMD_SWITCH_PROFILE, &[slot])?;
        if response.first() != Some(&0) || response.get(2) != Some(&slot) {
            return Err(AppError::protocol(format!(
                "device rejected profile switch to slot {slot}: {response:?}"
            )));
        }
        let after = self.profile_slots()?;
        if after.active_index != slot {
            return Err(AppError::protocol(format!(
                "profile read-back mismatch: requested slot {slot}, active slot is {}",
                after.active_index
            )));
        }
        Ok(ProfileSwitchResult {
            previous_slot: before.active_index,
            active_slot: slot,
            onboard_count: after.onboard_count,
            dry_run: false,
            changed: true,
            planned_reports: Vec::new(),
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

#[derive(Debug, Clone, Serialize)]
pub struct FirmwareVersions {
    pub keyboard: String,
    pub receiver: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct BatteryStatus {
    pub percent: u8,
    pub charging_status: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProfileSlotInfo {
    pub active_index: u8,
    pub onboard_count: u8,
    pub order: Vec<u8>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DeviceStatus {
    pub product: String,
    pub firmware: FirmwareVersions,
    pub battery: BatteryStatus,
    pub connection: String,
    pub game_safe_mode: String,
    pub profile: ProfileSlotInfo,
    pub wheel_key_mode: String,
    pub calibration_rgb: [u8; 3],
}

struct RawBaseInfo {
    connect_status: u8,
    game_safe_mode: u8,
    profile: ProfileSlotInfo,
    wheel_key_mode: u8,
    calibration_rgb: [u8; 3],
}

fn parse_base_info(payload: &[u8]) -> Result<RawBaseInfo, AppError> {
    if payload.len() < 20 {
        return Err(AppError::protocol(format!(
            "unexpected base-info response length {}; expected at least 20",
            payload.len()
        )));
    }
    let profile_info = payload[14];
    let order_bits = payload[15];
    let onboard_count = (profile_info >> 2) & 0x07;
    Ok(RawBaseInfo {
        connect_status: payload[10],
        game_safe_mode: payload[13],
        profile: ProfileSlotInfo {
            active_index: profile_info & 0x03,
            onboard_count,
            order: (0..onboard_count)
                .map(|index| (order_bits >> (index * 2)) & 0x03)
                .collect(),
        },
        wheel_key_mode: payload[16],
        calibration_rgb: [payload[17], payload[18], payload[19]],
    })
}

fn parse_charging_status(raw: u8, percent: u8) -> (String, u8) {
    let status = match raw {
        0 => "not_charging",
        1 => "charging",
        2 => "full",
        _ => "unknown",
    };
    (status.to_owned(), percent)
}

fn parse_connection_status(raw: u8) -> String {
    match raw {
        1 => "wired",
        2 => "wireless_2_4g",
        _ => "unknown",
    }
    .to_owned()
}

pub const REPORT_RATES_HZ: [u32; 4] = [1000, 2000, 4000, 8000];

fn report_rate_raw(hz: u32) -> Option<u8> {
    REPORT_RATES_HZ
        .iter()
        .position(|candidate| *candidate == hz)
        .map(|index| index as u8)
}

#[derive(Debug, Clone, Serialize)]
pub struct SettingsView {
    pub profile_index: u8,
    pub report_rate_hz: u32,
    pub report_rate_raw: u8,
    pub sleep_minutes: u16,
    pub sleep_time_raw: u8,
    pub never_sleep: bool,
    pub win_lock: bool,
    pub mac_mode: bool,
}

impl SettingsView {
    fn from_profile(profile: ProfileConfig) -> Self {
        let report_rate_hz = REPORT_RATES_HZ
            .get(profile.report_rate as usize)
            .copied()
            .unwrap_or(0);
        Self {
            profile_index: profile.profile_index,
            report_rate_hz,
            report_rate_raw: profile.report_rate,
            sleep_minutes: u16::from(profile.sleep_time) * 30,
            sleep_time_raw: profile.sleep_time,
            never_sleep: (profile.mode_byte & 0x02) != 0,
            win_lock: profile.win_lock == 1,
            mac_mode: profile.key_layer == 1,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct SettingsPatch {
    pub report_rate_hz: Option<u32>,
    pub sleep_minutes: Option<u16>,
    pub never_sleep: Option<bool>,
    pub win_lock: Option<bool>,
    pub mac_mode: Option<bool>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SettingsMutation {
    pub dry_run: bool,
    pub changed: bool,
    pub settings: SettingsView,
    pub planned_reports: Vec<PlannedReport>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProfileSwitchResult {
    pub previous_slot: u8,
    pub active_slot: u8,
    pub onboard_count: u8,
    pub dry_run: bool,
    pub changed: bool,
    pub planned_reports: Vec<PlannedReport>,
}

pub type ActiveMap = BTreeMap<String, u8>;
