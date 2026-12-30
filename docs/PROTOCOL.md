# K87 V3 lighting HID protocol

本文记录本项目已经通过 M HUB 网页版抓包与真实 K87 V3 2.4G 响应验证的灯光协议子集。它是厂商私有协议，不是公开标准。

## Device interface

- Vendor ID: `0x3837`
- 2.4G product ID: `0x1015`
- Product: `MCHOSE K87 V3 2.4G`
- HID usage page: `0xFF80`
- HID usage: `0x01`
- Output report ID: `0x4D`
- Input report ID: `0x4D`
- Report data length after report ID: `63` bytes

2.4G 接收器还会暴露键盘、鼠标、音乐灯效等其他 HID collection。CLI 只打开 `0xFF80/0x01` 的厂商灯光 collection。

## Frame format

WebHID `sendReport(0x4D, data)` 的 `data`，或 hidapi 报告去掉首字节 report ID 后，格式如下：

| Offset | Size | Field |
| --- | ---: | --- |
| 0 | 1 | version，当前为 `1` |
| 1 | 1 | flags，当前请求为 `3` |
| 2 | 1 | payload length |
| 3 | 2 | command，小端序 |
| 5 | 1 | business code，当前为 `0` |
| 6 | 1 | sequence，`0..255` 循环递增 |
| 7 | N | payload |
| 7+N | 1 | checksum |

Checksum 是 `version` 之后所有字节的 XOR，包括 header 其余部分和 payload，不包含 version 自身。hidapi 写入时需要在最前面加 report ID，并补零到 64 字节（1 + 63）。

例：读取指示灯“常亮”参数，sequence `161`：

```text
01 03 03 00 02 00 a1 40 03 01 e1
```

## Commands

### `0x0200` — read effect parameters

Payload:

```text
[config_index, effect_id, 1]
```

Response payload 为 8 字节灯光配置。

### `0x0303` — write effect parameters

Payload:

```text
[config_index, effect_id, enabled, brightness, speed, color_index, direction, r, g, b]
```

设备成功时返回单字节 `00`。

8 字节配置：

| Byte | Meaning | Range |
| ---: | --- | --- |
| 0 | enabled | `0` 或 `1` |
| 1 | brightness | `0..100` |
| 2 | speed | `0..4`；UI 显示为 `1..5` 档 |
| 3 | color index | `9` 为自定义 RGB，`8` 为随机色 |
| 4 | direction | `0..5`，是否有效取决于灯效 |
| 5 | red | `0..255` |
| 6 | green | `0..255` |
| 7 | blue | `0..255` |

自定义颜色时 color index 必须为 `9`，设备使用后面的 RGB 字节。预设色与随机色由设备内置逻辑决定。

### `0x0302` — activate effect mode

Payload:

```text
[profile_index, band_index, effect_id]
```

当前 `profile_index=0`。成功返回 `00`。

### `0x0205` — read profile configuration

Payload: `[profile_index]`，当前为 `[0]`。

Response payload 为 11 字节：

| Byte | Meaning |
| ---: | --- |
| 0 | profile index |
| 1 | mode bits |
| 2 | sleep time |
| 3 | key layer (`1` = Mac) |
| 4 | backlight effect ID |
| 5 | indicator effect ID |
| 6 | ambient effect ID |
| 7 | max user custom effect |
| 8 | Win lock |
| 9 | light config type + output enable bits |
| 10 | report rate |

Byte 9 的低 4 位是 light config type；高 4 位是三路总输出开关：

| Bit | Output |
| ---: | --- |
| 0 | 背光灯 |
| 1 | 指示灯 |
| 2 | 环绕灯 |

因此必须同时满足：

1. Profile byte 9 中该区域对应 bit 已设置。
2. 该灯效参数中的 `enabled=1` 且亮度大于 0。
3. Profile byte 4/5/6 选择了目标灯效。

只写 `0x0303` 和 `0x0302` 而没有设置 byte 9 的 bit，会出现“参数读回正确但灯不亮”。`light off` 只清除 byte 9 的 bit，不破坏已保存的灯效参数。

### `0x030B` — write profile configuration

Payload 为 `[profile_index]` 加修改后的 10 字节 profile 内容，共 11 字节。成功返回 `00`。CLI 会保留所有无关字段，只修改目标区域的输出 bit。

## Zones

| Zone | `band_index` | `config_index` | Profile effect byte | Output bit |
| --- | ---: | ---: | ---: | ---: |
| backlight | 1 | `0x20` | 4 | `0x01` |
| indicator | 2 | `0x40` | 5 | `0x02` |
| ambient | 3 | `0x60` | 6 | `0x04` |

## Effects

### Indicator and ambient

| ID | Canonical name | Chinese label |
| ---: | --- | --- |
| 1 | `flow` | 流光 |
| 2 | `rainbow` | 七彩循环 |
| 3 | `solid` | 常亮 |
| 4 | `breathing` | 呼吸 |

### Backlight

| ID | Canonical name | Chinese label |
| ---: | --- | --- |
| 1 | `horizontal_wave` | 横向波浪 |
| 2 | `vertical_wave` | 纵向波浪 |
| 3 | `center_spread` | 中心扩散 |
| 4 | `star_twinkle` | 星光闪烁 |
| 5 | `breathing` | 呼吸 |
| 6 | `rainbow` | 七彩循环 |
| 7 | `disco` | 迪斯科 |
| 8 | `solid` | 常亮 |
| 9 | `linear_gradient` | 线性渐变 |
| 10 | `rise_fall` | 底部升降 |
| 11 | `rebound` | 往复回弹 |
| 12 | `center_spin` | 中心回旋 |
| 13 | `diagonal_flow` | 斜向流光 |
| 14 | `laser_rain` | 激光雨 |
| 15 | `dot_twinkle` | 光点闪烁 |
| 16 | `fireworks` | 烟花 |
| 17 | `triangle_rebound` | 三角回弹 |
| 18 | `steady_ripple` | 常亮涟漪 |
| 19 | `key_ripple` | 按键涟漪 |
| 20 | `key_trail` | 按键残影 |
| 21 | `key_fireworks` | 按键烟花 |
| 22 | `key_light_columns` | 按键光柱 |

## Verified write sequence

CLI 在真正需要修改时按以下顺序执行：

1. 读取 profile 与目标灯效的已保存参数。
2. 仅在参数不同的时候发送 `0x0303`。
3. 仅在当前模式不同的时候发送 `0x0302`。
4. 仅在区域总输出关闭时发送 `0x030B` 打开对应 bit。
5. 重新读取 profile 与参数，校验读回值。

完全相同的设置重复执行不会再次写入，因此操作是幂等的。
