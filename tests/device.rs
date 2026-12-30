use std::collections::{HashMap, VecDeque};

use mchose_k87::device::{InterfaceInfo, Keyboard, SettingsPatch, Transport};
use mchose_k87::error::AppError;
use mchose_k87::protocol::{
    CMD_GET_BASE_INFO, CMD_GET_BATTERY, CMD_GET_FW_VERSION, CMD_GET_LIGHT, CMD_GET_PROFILE,
    CMD_SET_LIGHT, CMD_SET_MODE, CMD_SET_PROFILE, CMD_SWITCH_PROFILE, EffectParams, REPORT_ID,
    Zone, decode_packet, xor_checksum,
};

struct FakeTransport {
    states: HashMap<(u8, u8), EffectParams>,
    profile: Vec<u8>,
    replies: VecDeque<Vec<u8>>,
    writes: usize,
    active_profile: u8,
}

impl FakeTransport {
    fn new() -> Self {
        let mut states = HashMap::new();
        states.insert((0x20, 2), params(true, 40, 4, 0, 1, [255, 0, 0]));
        states.insert((0x20, 8), params(true, 100, 4, 9, 0, [255, 0, 0]));
        states.insert((0x40, 3), params(true, 50, 4, 9, 0, [255, 0, 0]));
        states.insert((0x60, 2), params(true, 100, 4, 0, 0, [255, 0, 0]));
        states.insert((0x60, 3), params(true, 20, 4, 9, 0, [0, 255, 0]));
        Self {
            states,
            profile: vec![0, 0, 6, 0, 2, 3, 2, 1, 0, 0x22, 0],
            replies: VecDeque::new(),
            writes: 0,
            active_profile: 0,
        }
    }

    fn reply(&mut self, request: &mchose_k87::protocol::Packet, payload: &[u8]) {
        let mut body = vec![
            1,
            3,
            payload.len() as u8,
            request.command as u8,
            (request.command >> 8) as u8,
            0,
            request.sequence,
        ];
        body.extend_from_slice(payload);
        let checksum = xor_checksum(&body);
        let mut report = vec![REPORT_ID];
        report.extend_from_slice(&body);
        report.push(checksum);
        report.resize(64, 0);
        self.replies.push_back(report);
    }
}

impl Transport for FakeTransport {
    fn write_report(&mut self, report: &[u8]) -> Result<usize, AppError> {
        self.writes += 1;
        let request = decode_packet(report)?;
        let payload = &request.payload;
        match request.command {
            CMD_GET_LIGHT => {
                let params = self
                    .states
                    .get(&(payload[0], payload[1]))
                    .copied()
                    .expect("fixture state exists");
                self.reply(&request, &params.to_bytes());
            }
            CMD_SET_LIGHT => {
                self.states.insert(
                    (payload[0], payload[1]),
                    EffectParams::from_bytes(&payload[2..10])?,
                );
                self.reply(&request, &[0]);
            }
            CMD_SET_MODE => {
                self.profile[3 + payload[1] as usize] = payload[2];
                self.reply(&request, &[0]);
            }
            CMD_GET_PROFILE => {
                let profile = self.profile.clone();
                self.reply(&request, &profile);
            }
            CMD_SET_PROFILE => {
                self.profile = payload.clone();
                self.reply(&request, &[0]);
            }
            CMD_GET_BASE_INFO => {
                let profile_info = (3 << 2) | self.active_profile;
                self.reply(
                    &request,
                    &[
                        55,
                        56,
                        35,
                        32,
                        3,
                        2,
                        0,
                        0,
                        0,
                        16,
                        2,
                        0,
                        99,
                        0,
                        profile_info,
                        228,
                        0,
                        213,
                        155,
                        245,
                    ],
                );
            }
            CMD_GET_FW_VERSION => {
                let reply: &[u8] = if payload.first() == Some(&0) {
                    &[70, 0, 0, 0]
                } else {
                    &[50, 0, 0, 0]
                };
                self.reply(&request, reply);
            }
            CMD_GET_BATTERY => self.reply(&request, &[0, 99]),
            CMD_SWITCH_PROFILE => {
                self.active_profile = payload[0];
                self.reply(&request, &[0, 0, self.active_profile]);
            }
            command => panic!("unexpected command {command:#06x}"),
        }
        Ok(report.len())
    }

    fn read_report(&mut self, _timeout_ms: i32) -> Result<Vec<u8>, AppError> {
        Ok(self.replies.pop_front().unwrap_or_default())
    }
}

fn params(
    enabled: bool,
    brightness: u8,
    speed_raw: u8,
    color_index: u8,
    direction: u8,
    rgb: [u8; 3],
) -> EffectParams {
    EffectParams {
        enabled,
        brightness,
        speed_raw,
        color_index,
        direction,
        red: rgb[0],
        green: rgb[1],
        blue: rgb[2],
    }
}

fn keyboard() -> Keyboard<FakeTransport> {
    let interface = InterfaceInfo {
        vendor_id: "0x3837".to_owned(),
        product_id: "0x1015".to_owned(),
        product: "MCHOSE K87 V3 2.4G".to_owned(),
        manufacturer: "MCHOSE".to_owned(),
        serial: "TEST".to_owned(),
        firmware_release: 50,
        usage_page: "0xFF80".to_owned(),
        usage: "0x01".to_owned(),
        interface: 2,
    };
    Keyboard::new(FakeTransport::new(), interface, false, 1000)
}

#[test]
fn apply_effect_enables_previously_closed_backlight_output() {
    let mut keyboard = keyboard();
    let effect = Zone::Backlight.resolve_effect("solid").unwrap();
    let requested = params(true, 80, 4, 9, 0, [255, 255, 255]);
    let result = keyboard
        .apply_effect(Zone::Backlight, effect, requested, false)
        .unwrap();
    assert!(result.changed);
    assert!(result.enabled);
    assert_eq!(result.params.brightness, 80);
    assert_eq!(result.params.color.as_deref(), Some("#FFFFFF"));
    assert_eq!(keyboard.transport().profile[9] & 0xF0, 0x30);
    assert_eq!(keyboard.status(Zone::Backlight).unwrap().effect_id, 8);
}

#[test]
fn disable_clears_only_global_output_flag_and_preserves_saved_effect() {
    let mut keyboard = keyboard();
    let original = keyboard.transport().states[&(0x40, 3)];
    let result = keyboard.disable_zone(Zone::Indicator, false).unwrap();
    assert!(result.changed);
    assert!(!result.enabled);
    assert_eq!(keyboard.transport().profile[9] & 0xF0, 0x00);
    assert_eq!(keyboard.transport().states[&(0x40, 3)], original);
    let status = keyboard.status(Zone::Indicator).unwrap();
    assert!(!status.zone_enabled);
    assert!(!status.params.enabled);
    assert!(status.params.stored_enabled);
}

#[test]
fn dry_run_reports_exact_plan_without_mutating_device() {
    let mut keyboard = keyboard();
    let effect = Zone::Ambient.resolve_effect("solid").unwrap();
    let requested = params(true, 35, 4, 9, 0, [0, 128, 255]);
    let before_profile = keyboard.transport().profile.clone();
    let before_state = keyboard.transport().states[&(0x60, 3)];
    let result = keyboard
        .apply_effect(Zone::Ambient, effect, requested, true)
        .unwrap();
    assert!(result.dry_run);
    assert!(result.changed);
    assert_eq!(result.planned_reports.len(), 3);
    assert_eq!(result.planned_reports[0].action, "set_effect_params");
    assert_eq!(result.planned_reports[1].action, "set_effect_mode");
    assert_eq!(result.planned_reports[2].action, "enable_zone_output");
    assert_eq!(keyboard.transport().profile, before_profile);
    assert_eq!(keyboard.transport().states[&(0x60, 3)], before_state);
    assert_eq!(
        keyboard.transport().writes,
        2,
        "dry-run performs only read queries"
    );
}

#[test]
fn repeating_the_same_set_is_idempotent() {
    let mut keyboard = keyboard();
    let effect = Zone::Indicator.resolve_effect("solid").unwrap();
    let requested = keyboard.transport().states[&(0x40, 3)];
    let result = keyboard
        .apply_effect(Zone::Indicator, effect, requested, false)
        .unwrap();
    assert!(!result.changed);
    assert!(result.planned_reports.is_empty());
    assert_eq!(
        keyboard.transport().writes,
        2,
        "only profile and parameter reads"
    );
}

#[test]
fn device_status_reads_battery_firmware_connection_and_profile_info() {
    let mut keyboard = keyboard();
    let status = keyboard.device_status().unwrap();
    assert_eq!(status.battery.percent, 99);
    assert_eq!(status.battery.charging_status, "not_charging");
    assert_eq!(status.connection, "wireless_2_4g");
    assert_eq!(status.firmware.keyboard, "46");
    assert_eq!(status.firmware.receiver, "32");
    assert_eq!(status.profile.active_index, 0);
    assert_eq!(status.profile.onboard_count, 3);
    assert_eq!(status.profile.order, vec![0, 1, 2]);
    assert_eq!(status.wheel_key_mode, "volume");
    assert_eq!(status.calibration_rgb, [213, 155, 245]);
}

#[test]
fn settings_are_decoded_from_profile_configuration() {
    let mut keyboard = keyboard();
    let settings = keyboard.settings().unwrap();
    assert_eq!(settings.report_rate_hz, 1000);
    assert_eq!(settings.sleep_minutes, 180);
    assert!(!settings.never_sleep);
    assert!(!settings.win_lock);
    assert!(!settings.mac_mode);
}

#[test]
fn settings_patch_preserves_unrelated_fields_and_supports_dry_run() {
    let mut keyboard = keyboard();
    let before = keyboard.transport().profile.clone();
    let patch = SettingsPatch {
        report_rate_hz: Some(2000),
        sleep_minutes: Some(240),
        never_sleep: Some(true),
        win_lock: Some(true),
        mac_mode: Some(false),
    };
    let planned = keyboard.apply_settings(patch.clone(), true).unwrap();
    assert!(planned.dry_run);
    assert!(planned.changed);
    assert_eq!(planned.settings.report_rate_hz, 2000);
    assert_eq!(planned.settings.sleep_minutes, 240);
    assert!(planned.settings.never_sleep);
    assert!(planned.settings.win_lock);
    assert_eq!(planned.planned_reports.len(), 1);
    assert_eq!(keyboard.transport().profile, before);

    let applied = keyboard.apply_settings(patch, false).unwrap();
    assert!(!applied.dry_run);
    assert!(applied.changed);
    assert_eq!(keyboard.transport().profile[10], 1);
    assert_eq!(keyboard.transport().profile[2], 8);
    assert_eq!(keyboard.transport().profile[1] & 0x02, 0x02);
    assert_eq!(keyboard.transport().profile[8], 1);
    assert_eq!(keyboard.settings().unwrap().report_rate_hz, 2000);
}

#[test]
fn onboard_profile_switch_is_verified_and_supports_dry_run() {
    let mut keyboard = keyboard();
    assert_eq!(keyboard.profile_slots().unwrap().active_index, 0);
    let planned = keyboard.switch_profile(1, true).unwrap();
    assert!(planned.dry_run);
    assert!(planned.changed);
    assert_eq!(planned.previous_slot, 0);
    assert_eq!(planned.active_slot, 1);
    assert_eq!(planned.planned_reports.len(), 1);
    assert_eq!(keyboard.profile_slots().unwrap().active_index, 0);

    let applied = keyboard.switch_profile(1, false).unwrap();
    assert!(!applied.dry_run);
    assert!(applied.changed);
    assert_eq!(keyboard.profile_slots().unwrap().active_index, 1);

    let invalid = keyboard.switch_profile(3, false).unwrap_err();
    assert_eq!(invalid.code, "INPUT_INVALID");
}
