use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::error::AppError;

pub const VENDOR_ID: u16 = 0x3837;
pub const SUPPORTED_PRODUCT_IDS: &[u16] = &[0x1015];
pub const REPORT_ID: u8 = 0x4D;
pub const REPORT_SIZE: usize = 63;
pub const VERSION: u8 = 1;
pub const REQUEST_FLAGS: u8 = 3;
pub const HEADER_SIZE: usize = 7;

pub const CMD_GET_LIGHT: u16 = 0x0200;
pub const CMD_SET_LIGHT: u16 = 0x0303;
pub const CMD_SET_MODE: u16 = 0x0302;
pub const CMD_GET_PROFILE: u16 = 0x0205;
pub const CMD_SET_PROFILE: u16 = 0x030B;
pub const CMD_GET_BASE_INFO: u16 = 0x0900;
pub const CMD_GET_FW_VERSION: u16 = 0x0901;
pub const CMD_GET_BATTERY: u16 = 0x0904;
pub const CMD_SWITCH_PROFILE: u16 = 0x0906;

pub const CUSTOM_COLOR_INDEX: u8 = 9;
pub const RANDOM_COLOR_INDEX: u8 = 8;

pub fn product_name(pid: u16) -> &'static str {
    match pid {
        0x1015 => "MCHOSE K87 V3 2.4G",
        _ => "MCHOSE HID device",
    }
}

pub fn xor_checksum(data: &[u8]) -> u8 {
    data.iter().skip(1).fold(0u8, |value, byte| value ^ byte)
}

pub fn encode_packet(command: u16, payload: &[u8], sequence: u8) -> Result<Vec<u8>, AppError> {
    if HEADER_SIZE + payload.len() + 1 > REPORT_SIZE {
        return Err(AppError::protocol("lighting report is too long"));
    }
    let mut frame = Vec::with_capacity(HEADER_SIZE + payload.len() + 1);
    frame.extend_from_slice(&[
        VERSION,
        REQUEST_FLAGS,
        payload.len() as u8,
        command as u8,
        (command >> 8) as u8,
        0,
        sequence,
    ]);
    frame.extend_from_slice(payload);
    frame.push(xor_checksum(&frame));
    Ok(frame)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Packet {
    pub version: u8,
    pub flags: u8,
    pub length: u8,
    pub command: u16,
    pub business_code: u8,
    pub sequence: u8,
    pub payload: Vec<u8>,
    pub checksum: u8,
}

pub fn decode_packet(report: &[u8]) -> Result<Packet, AppError> {
    if report.first() != Some(&REPORT_ID) {
        return Err(AppError::protocol("unexpected HID report ID"));
    }
    let raw = &report[1..];
    if raw.len() < HEADER_SIZE + 1 {
        return Err(AppError::protocol(
            "HID response is shorter than the protocol header",
        ));
    }
    let length = raw[2] as usize;
    let expected_size = HEADER_SIZE + length + 1;
    if raw.len() < expected_size {
        return Err(AppError::protocol(
            "HID response is shorter than its declared length",
        ));
    }
    let frame = &raw[..expected_size];
    let checksum = *frame.last().expect("frame has a checksum byte");
    if xor_checksum(&frame[..frame.len() - 1]) != checksum {
        return Err(AppError::protocol("HID response checksum mismatch"));
    }
    Ok(Packet {
        version: frame[0],
        flags: frame[1],
        length: frame[2],
        command: u16::from_le_bytes([frame[3], frame[4]]),
        business_code: frame[5],
        sequence: frame[6],
        payload: frame[HEADER_SIZE..frame.len() - 1].to_vec(),
        checksum,
    })
}

pub fn report_bytes(frame: &[u8]) -> Vec<u8> {
    let mut report = vec![REPORT_ID];
    report.extend_from_slice(frame);
    report.resize(REPORT_SIZE + 1, 0);
    report
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Zone {
    Backlight,
    Indicator,
    Ambient,
}

impl Zone {
    pub const ALL: [Zone; 3] = [Zone::Backlight, Zone::Indicator, Zone::Ambient];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Backlight => "backlight",
            Self::Indicator => "indicator",
            Self::Ambient => "ambient",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Backlight => "背光灯",
            Self::Indicator => "指示灯",
            Self::Ambient => "环绕灯",
        }
    }

    pub const fn band_index(self) -> u8 {
        match self {
            Self::Backlight => 1,
            Self::Indicator => 2,
            Self::Ambient => 3,
        }
    }

    pub const fn config_index(self) -> u8 {
        match self {
            Self::Backlight => 0x20,
            Self::Indicator => 0x40,
            Self::Ambient => 0x60,
        }
    }

    pub const fn zone_bit(self) -> u8 {
        match self {
            Self::Backlight => 0x01,
            Self::Indicator => 0x02,
            Self::Ambient => 0x04,
        }
    }

    pub const fn effects(self) -> &'static [EffectDefinition] {
        match self {
            Self::Backlight => BACKLIGHT_EFFECTS,
            Self::Indicator | Self::Ambient => SIDE_EFFECTS,
        }
    }

    pub fn all_effects(self) -> impl Iterator<Item = EffectDefinition> {
        self.effects().iter().copied().chain(
            (self == Self::Backlight)
                .then_some(SPECIAL_BACKLIGHT_EFFECTS)
                .into_iter()
                .flatten()
                .copied(),
        )
    }

    pub fn find_effect(self, id: u8) -> Option<EffectDefinition> {
        self.all_effects().find(|effect| effect.id == id)
    }

    pub fn resolve_effect(self, value: &str) -> Result<EffectDefinition, AppError> {
        if let Ok(id) = parse_integer(value) {
            return self
                .all_effects()
                .find(|effect| u16::from(effect.id) == id)
                .ok_or_else(|| {
                    AppError::input(
                        format!("{} does not support effect ID {value}", self.label()),
                        format!("Run: mchose-k87 effects --zone {}", self.name()),
                    )
                });
        }
        let wanted = normalize_name(value);
        self.all_effects()
            .find(|effect| normalize_name(effect.name) == wanted || effect.label == value.trim())
            .ok_or_else(|| {
                let choices = self
                    .effects()
                    .iter()
                    .map(|effect| effect.name)
                    .collect::<Vec<_>>()
                    .join(", ");
                AppError::input(
                    format!("unknown {} effect '{value}'", self.label()),
                    format!("Choose one of: {choices}"),
                )
            })
    }
}

impl fmt::Display for Zone {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl FromStr for Zone {
    type Err = AppError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let normalized = normalize_name(value);
        match normalized.as_str() {
            "backlight" | "back" | "main" | "背光灯" | "背光" => Ok(Self::Backlight),
            "indicator" | "status" | "side" | "指示灯" => Ok(Self::Indicator),
            "ambient" | "ambience" | "surround" | "side2" | "环绕灯" | "氛围灯" => {
                Ok(Self::Ambient)
            }
            _ => Err(AppError::input(
                format!("unknown lighting zone '{value}'"),
                "Use --zone backlight, --zone indicator, or --zone ambient",
            )),
        }
    }
}

fn normalize_name(value: &str) -> String {
    value
        .trim()
        .to_ascii_lowercase()
        .chars()
        .map(|character| {
            if character == '-' || character.is_whitespace() {
                '_'
            } else {
                character
            }
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct EffectDefinition {
    pub id: u8,
    pub name: &'static str,
    pub label: &'static str,
}

pub const BACKLIGHT_EFFECTS: &[EffectDefinition] = &[
    EffectDefinition {
        id: 1,
        name: "horizontal_wave",
        label: "横向波浪",
    },
    EffectDefinition {
        id: 2,
        name: "vertical_wave",
        label: "纵向波浪",
    },
    EffectDefinition {
        id: 3,
        name: "center_spread",
        label: "中心扩散",
    },
    EffectDefinition {
        id: 4,
        name: "star_twinkle",
        label: "星光闪烁",
    },
    EffectDefinition {
        id: 5,
        name: "breathing",
        label: "呼吸",
    },
    EffectDefinition {
        id: 6,
        name: "rainbow",
        label: "七彩循环",
    },
    EffectDefinition {
        id: 7,
        name: "disco",
        label: "迪斯科",
    },
    EffectDefinition {
        id: 8,
        name: "solid",
        label: "常亮",
    },
    EffectDefinition {
        id: 9,
        name: "linear_gradient",
        label: "线性渐变",
    },
    EffectDefinition {
        id: 10,
        name: "rise_fall",
        label: "底部升降",
    },
    EffectDefinition {
        id: 11,
        name: "rebound",
        label: "往复回弹",
    },
    EffectDefinition {
        id: 12,
        name: "center_spin",
        label: "中心回旋",
    },
    EffectDefinition {
        id: 13,
        name: "diagonal_flow",
        label: "斜向流光",
    },
    EffectDefinition {
        id: 14,
        name: "laser_rain",
        label: "激光雨",
    },
    EffectDefinition {
        id: 15,
        name: "dot_twinkle",
        label: "光点闪烁",
    },
    EffectDefinition {
        id: 16,
        name: "fireworks",
        label: "烟花",
    },
    EffectDefinition {
        id: 17,
        name: "triangle_rebound",
        label: "三角回弹",
    },
    EffectDefinition {
        id: 18,
        name: "steady_ripple",
        label: "常亮涟漪",
    },
    EffectDefinition {
        id: 19,
        name: "key_ripple",
        label: "按键涟漪",
    },
    EffectDefinition {
        id: 20,
        name: "key_trail",
        label: "按键残影",
    },
    EffectDefinition {
        id: 21,
        name: "key_fireworks",
        label: "按键烟花",
    },
    EffectDefinition {
        id: 22,
        name: "key_light_columns",
        label: "按键光柱",
    },
];

pub const SIDE_EFFECTS: &[EffectDefinition] = &[
    EffectDefinition {
        id: 1,
        name: "flow",
        label: "流光",
    },
    EffectDefinition {
        id: 2,
        name: "rainbow",
        label: "七彩循环",
    },
    EffectDefinition {
        id: 3,
        name: "solid",
        label: "常亮",
    },
    EffectDefinition {
        id: 4,
        name: "breathing",
        label: "呼吸",
    },
];

const SPECIAL_BACKLIGHT_EFFECTS: &[EffectDefinition] = &[
    EffectDefinition {
        id: 65,
        name: "custom_static",
        label: "自定义静态",
    },
    EffectDefinition {
        id: 128,
        name: "gif",
        label: "GIF",
    },
];

pub fn parse_integer(value: &str) -> Result<u16, std::num::ParseIntError> {
    let text = value.trim();
    if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        u16::from_str_radix(hex, 16)
    } else {
        text.parse::<u16>()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct EffectParams {
    pub enabled: bool,
    pub brightness: u8,
    pub speed_raw: u8,
    pub color_index: u8,
    pub direction: u8,
    pub red: u8,
    pub green: u8,
    pub blue: u8,
}

impl EffectParams {
    pub fn to_bytes(self) -> [u8; 8] {
        [
            u8::from(self.enabled),
            self.brightness,
            self.speed_raw,
            self.color_index,
            self.direction,
            self.red,
            self.green,
            self.blue,
        ]
    }

    pub fn from_bytes(value: &[u8]) -> Result<Self, AppError> {
        if value.len() != 8 {
            return Err(AppError::protocol(format!(
                "expected 8 effect bytes, received {}",
                value.len()
            )));
        }
        if value[1] > 100 {
            return Err(AppError::protocol(format!(
                "device returned invalid brightness {}",
                value[1]
            )));
        }
        if value[2] > 4 {
            return Err(AppError::protocol(format!(
                "device returned invalid speed {}",
                value[2]
            )));
        }
        if value[0] > 1 {
            return Err(AppError::protocol(format!(
                "device returned invalid enabled flag {}",
                value[0]
            )));
        }
        Ok(Self {
            enabled: value[0] == 1,
            brightness: value[1],
            speed_raw: value[2],
            color_index: value[3],
            direction: value[4],
            red: value[5],
            green: value[6],
            blue: value[7],
        })
    }

    pub fn color(self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.red, self.green, self.blue)
    }

    pub fn speed(self) -> u8 {
        self.speed_raw + 1
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ActiveEffects {
    pub backlight: u8,
    pub indicator: u8,
    pub ambient: u8,
}

impl ActiveEffects {
    pub fn get(&self, zone: Zone) -> u8 {
        match zone {
            Zone::Backlight => self.backlight,
            Zone::Indicator => self.indicator,
            Zone::Ambient => self.ambient,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProfileConfig {
    pub profile_index: u8,
    pub mode_byte: u8,
    pub sleep_time: u8,
    pub key_layer: u8,
    pub backlight_effect: u8,
    pub indicator_effect: u8,
    pub ambient_effect: u8,
    pub max_user_custom_effect: u8,
    pub win_lock: u8,
    pub effect_type: u8,
    pub report_rate: u8,
}

impl ProfileConfig {
    pub fn from_bytes(payload: &[u8]) -> Result<Self, AppError> {
        if payload.len() < 11 {
            return Err(AppError::protocol(format!(
                "unexpected profile data length {}; expected 11",
                payload.len()
            )));
        }
        Ok(Self {
            profile_index: payload[0],
            mode_byte: payload[1],
            sleep_time: payload[2],
            key_layer: payload[3],
            backlight_effect: payload[4],
            indicator_effect: payload[5],
            ambient_effect: payload[6],
            max_user_custom_effect: payload[7],
            win_lock: payload[8],
            effect_type: payload[9],
            report_rate: payload[10],
        })
    }

    pub fn to_bytes(self) -> [u8; 11] {
        [
            self.profile_index,
            self.mode_byte,
            self.sleep_time,
            self.key_layer,
            self.backlight_effect,
            self.indicator_effect,
            self.ambient_effect,
            self.max_user_custom_effect,
            self.win_lock,
            self.effect_type,
            self.report_rate,
        ]
    }

    pub fn active_effects(&self) -> ActiveEffects {
        ActiveEffects {
            backlight: self.backlight_effect,
            indicator: self.indicator_effect,
            ambient: self.ambient_effect,
        }
    }

    pub fn zone_enabled(&self, zone: Zone) -> bool {
        ((self.effect_type >> 4) & zone.zone_bit()) != 0
    }

    pub fn with_zone_enabled(&self, zone: Zone, enabled: bool) -> Self {
        let bits = (self.effect_type >> 4) & 0x0F;
        let updated = if enabled {
            bits | zone.zone_bit()
        } else {
            bits & !zone.zone_bit()
        };
        let mut copy = *self;
        copy.effect_type = (self.effect_type & 0x0F) | (updated << 4);
        copy
    }
}

const NAMED_COLORS: &[(&str, [u8; 3])] = &[
    ("red", [255, 0, 0]),
    ("green", [0, 255, 0]),
    ("blue", [0, 0, 255]),
    ("white", [255, 255, 255]),
    ("yellow", [255, 255, 0]),
    ("orange", [255, 128, 0]),
    ("purple", [128, 0, 255]),
    ("pink", [255, 105, 180]),
    ("cyan", [0, 255, 255]),
    ("magenta", [255, 0, 255]),
    ("warm_white", [255, 216, 168]),
];

pub fn parse_color(value: &str) -> Result<[u8; 3], AppError> {
    let normalized = normalize_name(value);
    if let Some((_, rgb)) = NAMED_COLORS.iter().find(|(name, _)| *name == normalized) {
        return Ok(*rgb);
    }
    let text = value.trim().trim_start_matches('#');
    let expanded = match text.len() {
        3 if text.bytes().all(|byte| byte.is_ascii_hexdigit()) => text
            .chars()
            .flat_map(|character| [character, character])
            .collect::<String>(),
        6 if text.bytes().all(|byte| byte.is_ascii_hexdigit()) => text.to_owned(),
        _ => {
            let names = NAMED_COLORS
                .iter()
                .map(|(name, _)| *name)
                .collect::<Vec<_>>()
                .join(", ");
            return Err(AppError::input(
                format!("invalid color '{value}'"),
                format!("Use #RRGGBB, #RGB, or one of: {names}"),
            ));
        }
    };
    let red = u8::from_str_radix(&expanded[0..2], 16).expect("validated hex color");
    let green = u8::from_str_radix(&expanded[2..4], 16).expect("validated hex color");
    let blue = u8::from_str_radix(&expanded[4..6], 16).expect("validated hex color");
    Ok([red, green, blue])
}
