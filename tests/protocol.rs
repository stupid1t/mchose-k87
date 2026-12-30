use mchose_k87::protocol::{
    CMD_GET_LIGHT, EffectParams, ProfileConfig, Zone, decode_packet, encode_packet, parse_color,
    parse_integer, xor_checksum,
};

#[test]
fn brightness_packet_matches_verified_web_driver_capture() {
    let packet = encode_packet(0x0200, &[64, 3, 1], 161).unwrap();
    assert_eq!(packet, vec![1, 3, 3, 0, 2, 0, 161, 64, 3, 1, 225]);
}

#[test]
fn custom_color_packet_matches_verified_web_driver_capture() {
    let payload = [64, 3, 1, 51, 4, 9, 0, 18, 52, 86];
    let packet = encode_packet(0x0303, &payload, 172).unwrap();
    assert_eq!(
        packet,
        vec![
            1, 3, 10, 3, 3, 0, 172, 64, 3, 1, 51, 4, 9, 0, 18, 52, 86, 169
        ]
    );
}

#[test]
fn decodes_real_device_response() {
    let raw = [0x4D, 1, 3, 8, 0, 2, 0, 2, 1, 51, 4, 9, 0, 18, 52, 86, 68];
    let packet = decode_packet(&raw).unwrap();
    assert_eq!(packet.command, CMD_GET_LIGHT);
    assert_eq!(packet.sequence, 2);
    assert_eq!(
        EffectParams::from_bytes(&packet.payload).unwrap(),
        EffectParams {
            enabled: true,
            brightness: 51,
            speed_raw: 4,
            color_index: 9,
            direction: 0,
            red: 18,
            green: 52,
            blue: 86,
        }
    );
}

#[test]
fn rejects_corrupted_response_and_oversized_payload() {
    let raw = [0x4D, 1, 3, 8, 0, 2, 0, 2, 1, 51, 4, 9, 0, 18, 52, 86, 0];
    assert!(decode_packet(&raw).is_err());
    assert!(encode_packet(0x0303, &[0; 56], 1).is_err());
}

#[test]
fn effect_parameters_round_trip() {
    let params = EffectParams {
        enabled: true,
        brightness: 100,
        speed_raw: 3,
        color_index: 9,
        direction: 2,
        red: 0x12,
        green: 0x34,
        blue: 0x56,
    };
    assert_eq!(
        EffectParams::from_bytes(&params.to_bytes()).unwrap(),
        params
    );
    assert_eq!(params.color(), "#123456");
    assert_eq!(params.speed(), 4);
}

#[test]
fn profile_output_flags_are_independent() {
    let bytes = [0, 0, 6, 0, 8, 3, 3, 1, 0, 0x03, 0];
    let mut profile = ProfileConfig::from_bytes(&bytes).unwrap();
    assert!(!profile.zone_enabled(Zone::Backlight));
    assert!(!profile.zone_enabled(Zone::Indicator));
    assert!(!profile.zone_enabled(Zone::Ambient));

    profile = profile.with_zone_enabled(Zone::Backlight, true);
    assert_eq!(profile.effect_type, 0x13);
    assert!(profile.zone_enabled(Zone::Backlight));
    assert!(!profile.zone_enabled(Zone::Indicator));

    profile = profile.with_zone_enabled(Zone::Ambient, true);
    assert_eq!(profile.effect_type, 0x53);
    profile = profile.with_zone_enabled(Zone::Backlight, false);
    assert_eq!(profile.effect_type, 0x43);
    assert!(profile.zone_enabled(Zone::Ambient));
}

#[test]
fn parses_colors_in_multiple_safe_formats() {
    assert_eq!(parse_color("#123456").unwrap(), [0x12, 0x34, 0x56]);
    assert_eq!(parse_color("00ff00").unwrap(), [0, 255, 0]);
    assert_eq!(parse_color("#abc").unwrap(), [0xAA, 0xBB, 0xCC]);
    assert_eq!(parse_color("red").unwrap(), [255, 0, 0]);
    assert!(parse_color("#12").is_err());
    assert!(parse_color("red;rm").is_err());
}

#[test]
fn resolves_zones_and_effects_by_name_label_and_id() {
    assert_eq!("指示灯".parse::<Zone>().unwrap(), Zone::Indicator);
    assert_eq!(Zone::Indicator.resolve_effect("常亮").unwrap().id, 3);
    assert_eq!(
        Zone::Backlight.resolve_effect("vertical-wave").unwrap().id,
        2
    );
    assert_eq!(Zone::Ambient.resolve_effect("0x3").unwrap().name, "solid");
    assert_eq!(parse_integer("0x1015").unwrap(), 0x1015);
    assert_eq!(xor_checksum(&[1, 3, 3, 0, 2, 0, 161, 64, 3, 1]), 225);
}
