//! Encoding/decoding for the project-local `[dev]` command ABI.
//!
//! Wire format:
//!   request:  0xAA | opcode | length | payload | crc_lo | crc_hi
//!   response: 0x55 | status | length | payload | crc_lo | crc_hi
//! CRC-16/CCITT-FALSE covers opcode/status, length and payload.

use std::collections::BTreeMap;

use fpga_core::{DevCommand, DevConfig, FieldCount, FieldType};

use crate::error::{Error, Result};

pub const MAGIC_REQ: u8 = 0xAA;
pub const MAGIC_RESP: u8 = 0x55;
pub const STATUS_OK: u8 = 0x00;
pub const STATUS_BAD_CRC: u8 = 0x01;
pub const STATUS_BAD_OPCODE: u8 = 0x02;
pub const STATUS_BAD_LENGTH: u8 = 0x03;

/// Parsed command values, keyed by field name.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FieldValues {
    pub fields: BTreeMap<String, FieldValue>,
}

/// A field's host-side value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FieldValue {
    /// One or more numeric values (arrays use more than one).
    Bits(Vec<u64>),
    /// Opaque bytes.
    Bytes(Vec<u8>),
}

impl FieldValues {
    pub fn insert(&mut self, name: impl Into<String>, value: FieldValue) {
        self.fields.insert(name.into(), value);
    }

    pub fn get(&self, name: &str) -> Option<&FieldValue> {
        self.fields.get(name)
    }
}

/// A decoded response frame.
#[derive(Debug, Clone)]
pub struct DevResponse {
    pub status: u8,
    pub payload: Vec<u8>,
    pub values: FieldValues,
}

/// CRC-16/CCITT-FALSE.
pub fn crc16(data: &[u8], mut crc: u16) -> u16 {
    for byte in data {
        crc ^= u16::from(*byte) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x1021
            } else {
                crc << 1
            };
        }
    }
    crc
}

/// Parse command-line-style field arguments for one command.
///
/// Supported forms:
///   --values 1,2,3
///   --data "hello"
///   --data-hex 00ff10
///   --a 1,2 --b 3,4
pub fn parse_field_args(command: &DevCommand, args: &[String]) -> Result<FieldValues> {
    let mut raw: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        let Some(name) = arg.strip_prefix("--") else {
            return Err(Error::Dev(format!(
                "unexpected argument '{arg}'; use --<field> <value>'"
            )));
        };
        if name.is_empty() {
            return Err(Error::Dev("empty field argument".into()));
        }
        let (name, hex) = match name.strip_suffix("-hex") {
            Some(base) => (base, true),
            None => (name, false),
        };
        let field = command
            .request
            .iter()
            .find(|field| field.name == name)
            .ok_or_else(|| {
                Error::Dev(format!(
                    "command '{}' has no request field '{name}'",
                    command.name
                ))
            })?;
        let value = args
            .get(index + 1)
            .ok_or_else(|| Error::Dev(format!("--{name} needs a value")))?;
        if hex && field.field_type().map_err(Error::Dev)? != FieldType::Bytes {
            return Err(Error::Dev(format!(
                "--{name}-hex is only valid for bytes fields"
            )));
        }
        raw.entry(name.to_string()).or_default().push(if hex {
            format!("hex:{value}")
        } else {
            value.clone()
        });
        index += 2;
    }

    let mut values = FieldValues::default();
    for field in &command.request {
        let field_type = field.field_type().map_err(Error::Dev)?;
        let count = field.field_count().map_err(Error::Dev)?;
        let provided = raw.remove(&field.name);
        if field_type == FieldType::Bytes {
            let value = provided
                .and_then(|items| items.into_iter().next())
                .ok_or_else(|| Error::Dev(format!("missing --{} <text>", field.name)))?;
            let bytes = if let Some(hex) = value.strip_prefix("hex:") {
                parse_hex(hex)?
            } else {
                value.into_bytes()
            };
            values.insert(field.name.clone(), FieldValue::Bytes(bytes));
            continue;
        }

        let items = provided.ok_or_else(|| {
            Error::Dev(format!(
                "missing --{} <value> for command '{}'",
                field.name, command.name
            ))
        })?;
        let mut numbers = Vec::new();
        for item in items {
            for part in item.split(',') {
                let part = part.trim();
                if part.is_empty() {
                    continue;
                }
                numbers.push(parse_number(part, field_type)?);
            }
        }
        match count {
            FieldCount::Scalar if numbers.len() != 1 => {
                return Err(Error::Dev(format!(
                    "field '{}' expects one value, got {}",
                    field.name,
                    numbers.len()
                )))
            }
            FieldCount::Fixed(expected) if numbers.len() != expected => {
                return Err(Error::Dev(format!(
                    "field '{}' expects {expected} values, got {}",
                    field.name,
                    numbers.len()
                )))
            }
            FieldCount::Auto | FieldCount::Fixed(_) | FieldCount::Scalar => {}
        }
        values.insert(field.name.clone(), FieldValue::Bits(numbers));
    }

    if let Some((name, _)) = raw.into_iter().next() {
        return Err(Error::Dev(format!("unknown field '{name}'")));
    }
    Ok(values)
}

/// Build a complete request frame.
pub fn build_request(
    dev: &DevConfig,
    command: &DevCommand,
    values: &FieldValues,
) -> Result<Vec<u8>> {
    let mut payload = Vec::new();
    let mut auto_count: Option<usize> = None;

    for field in &command.request {
        let field_type = field.field_type().map_err(Error::Dev)?;
        let count = field.field_count().map_err(Error::Dev)?;
        let value = values
            .get(&field.name)
            .ok_or_else(|| Error::Dev(format!("missing field '{}'", field.name)))?;
        match (field_type, value) {
            (FieldType::Bytes, FieldValue::Bytes(bytes)) => {
                payload.extend_from_slice(bytes);
            }
            (FieldType::Bits { width, signed }, FieldValue::Bits(numbers)) => {
                match count {
                    FieldCount::Scalar if numbers.len() != 1 => {
                        return Err(Error::Dev(format!(
                            "field '{}' expects one value",
                            field.name
                        )))
                    }
                    FieldCount::Fixed(expected) if numbers.len() != expected => {
                        return Err(Error::Dev(format!(
                            "field '{}' expects {expected} values",
                            field.name
                        )))
                    }
                    FieldCount::Auto => {
                        if let Some(count) = auto_count {
                            if count != numbers.len() {
                                return Err(Error::Dev(format!(
                                    "auto fields must have the same count; '{}' has {}",
                                    field.name,
                                    numbers.len()
                                )));
                            }
                        } else {
                            auto_count = Some(numbers.len());
                        }
                    }
                    _ => {}
                }
                for number in numbers {
                    encode_bits(&mut payload, *number, width, signed)?;
                }
            }
            _ => {
                return Err(Error::Dev(format!(
                    "field '{}' has the wrong value kind",
                    field.name
                )))
            }
        }
    }

    if payload.len() > dev.max_payload {
        return Err(Error::Dev(format!(
            "request is {} bytes; max_payload is {}",
            payload.len(),
            dev.max_payload
        )));
    }
    if payload.len() > 255 {
        return Err(Error::Dev("request exceeds the 8-bit length field".into()));
    }

    let mut frame = Vec::with_capacity(payload.len() + 5);
    frame.push(MAGIC_REQ);
    frame.push(command.opcode);
    frame.push(payload.len() as u8);
    frame.extend_from_slice(&payload);
    let crc = crc16(&frame[1..], 0xFFFF);
    frame.push(crc as u8);
    frame.push((crc >> 8) as u8);
    Ok(frame)
}

/// Decode a complete response frame (including magic and CRC).
pub fn decode_response(command: &DevCommand, frame: &[u8]) -> Result<DevResponse> {
    if frame.len() < 5 {
        return Err(Error::Dev("response frame is too short".into()));
    }
    if frame[0] != MAGIC_RESP {
        return Err(Error::Dev(format!("bad response magic 0x{:02x}", frame[0])));
    }
    let status = frame[1];
    let length = frame[2] as usize;
    if frame.len() != length + 5 {
        return Err(Error::Dev(format!(
            "response length says {length}, frame has {} payload bytes",
            frame.len().saturating_sub(5)
        )));
    }
    let payload = &frame[3..3 + length];
    let expected = crc16(&frame[1..3 + length], 0xFFFF);
    let got = u16::from(frame[3 + length]) | (u16::from(frame[4 + length]) << 8);
    if expected != got {
        return Err(Error::Dev(format!(
            "response CRC mismatch: got 0x{got:04x}, expected 0x{expected:04x}"
        )));
    }

    let values = decode_fields(command, payload)?;
    Ok(DevResponse {
        status,
        payload: payload.to_vec(),
        values,
    })
}

fn decode_fields(command: &DevCommand, payload: &[u8]) -> Result<FieldValues> {
    let mut values = FieldValues::default();
    let mut offset = 0usize;

    // Count auto response arrays from the bytes remaining after fixed fields.
    let fixed_after: usize = command
        .response
        .iter()
        .filter(|field| {
            matches!(
                field.field_count(),
                Ok(FieldCount::Scalar | FieldCount::Fixed(_))
            )
        })
        .map(|field| {
            let element = field.element_bytes().unwrap_or(1);
            match field.field_count().unwrap_or(FieldCount::Scalar) {
                FieldCount::Scalar => element,
                FieldCount::Fixed(count) => element * count,
                FieldCount::Auto => 0,
            }
        })
        .sum();
    let auto_element_bytes: usize = command
        .response
        .iter()
        .filter(|field| matches!(field.field_count(), Ok(FieldCount::Auto)))
        .map(|field| field.element_bytes().unwrap_or(1))
        .sum();
    let auto_count = if auto_element_bytes == 0 {
        0
    } else {
        payload
            .len()
            .saturating_sub(fixed_after)
            .checked_div(auto_element_bytes)
            .ok_or_else(|| Error::Dev("cannot determine auto array count".into()))?
    };

    for field in &command.response {
        let field_type = field.field_type().map_err(Error::Dev)?;
        let count = field.field_count().map_err(Error::Dev)?;
        match field_type {
            FieldType::Bytes => {
                if offset > payload.len() {
                    return Err(Error::Dev("response payload ended early".into()));
                }
                values.insert(
                    field.name.clone(),
                    FieldValue::Bytes(payload[offset..].to_vec()),
                );
                offset = payload.len();
            }
            FieldType::Bits { width, signed } => {
                let count = match count {
                    FieldCount::Scalar => 1,
                    FieldCount::Fixed(count) => count,
                    FieldCount::Auto => auto_count,
                };
                let bytes = usize::from(width).div_ceil(8);
                let mut numbers = Vec::with_capacity(count);
                for _ in 0..count {
                    if offset + bytes > payload.len() {
                        return Err(Error::Dev(format!(
                            "response field '{}' is truncated",
                            field.name
                        )));
                    }
                    numbers.push(decode_bits(&payload[offset..offset + bytes], width, signed));
                    offset += bytes;
                }
                values.insert(field.name.clone(), FieldValue::Bits(numbers));
            }
        }
    }

    if offset != payload.len() {
        return Err(Error::Dev(format!(
            "response has {} trailing byte(s)",
            payload.len() - offset
        )));
    }
    Ok(values)
}

fn encode_bits(out: &mut Vec<u8>, value: u64, width: u16, signed: bool) -> Result<()> {
    let bytes = usize::from(width).div_ceil(8);
    if signed {
        let bits = u32::from(width);
        let min = -(1i128 << (bits - 1));
        let max = (1i128 << (bits - 1)) - 1;
        let signed_value = value as i64 as i128;
        if signed_value < min || signed_value > max {
            return Err(Error::Dev(format!(
                "value {signed_value} does not fit in signed {width} bits"
            )));
        }
    } else if usize::from(width) < 64 {
        let max = (1u64 << width) - 1;
        if value > max {
            return Err(Error::Dev(format!(
                "value {value} does not fit in unsigned {width} bits"
            )));
        }
    }
    for index in 0..bytes {
        out.push((value >> (8 * index)) as u8);
    }
    Ok(())
}

fn decode_bits(bytes: &[u8], width: u16, signed: bool) -> u64 {
    let mut value = 0u64;
    for (index, byte) in bytes.iter().enumerate().take(8) {
        value |= u64::from(*byte) << (8 * index);
    }
    if signed && width < 64 {
        let sign = 1u64 << (width - 1);
        if value & sign != 0 {
            value |= !((1u64 << width) - 1);
        }
    }
    value
}

fn parse_number(text: &str, field_type: FieldType) -> Result<u64> {
    let FieldType::Bits { width, signed } = field_type else {
        return Err(Error::Dev("numeric value used for bytes field".into()));
    };
    let (negative, body) = match text.strip_prefix('-') {
        Some(body) => (true, body),
        None => (false, text),
    };
    let parsed = if let Some(hex) = body.strip_prefix("0x") {
        u64::from_str_radix(hex, 16)
    } else if let Some(bin) = body.strip_prefix("0b") {
        u64::from_str_radix(bin, 2)
    } else {
        body.parse::<u64>()
    }
    .map_err(|_| Error::Dev(format!("invalid numeric value '{text}'")))?;
    let value = if negative {
        if !signed {
            return Err(Error::Dev(format!(
                "negative value '{text}' used for unsigned {width}-bit field"
            )));
        }
        parsed.wrapping_neg()
    } else {
        parsed
    };
    if !signed && usize::from(width) < 64 && value > (1u64 << width) - 1 {
        return Err(Error::Dev(format!(
            "value '{text}' does not fit in {width} bits"
        )));
    }
    if signed {
        let bits = u32::from(width);
        let min = -(1i128 << (bits - 1));
        let max = (1i128 << (bits - 1)) - 1;
        let signed_value = value as i64 as i128;
        if signed_value < min || signed_value > max {
            return Err(Error::Dev(format!(
                "value '{text}' does not fit in signed {width} bits"
            )));
        }
    }
    Ok(value)
}

fn parse_hex(text: &str) -> Result<Vec<u8>> {
    let text = text.trim();
    if !text.len().is_multiple_of(2) {
        return Err(Error::Dev(
            "hex values need an even number of digits".into(),
        ));
    }
    (0..text.len())
        .step_by(2)
        .map(|index| {
            u8::from_str_radix(&text[index..index + 2], 16)
                .map_err(|_| Error::Dev(format!("invalid hex byte '{}'", &text[index..index + 2])))
        })
        .collect()
}

pub fn status_name(status: u8) -> String {
    match status {
        STATUS_OK => "OK".to_string(),
        STATUS_BAD_CRC => "BAD_CRC".to_string(),
        STATUS_BAD_OPCODE => "BAD_OPCODE".to_string(),
        STATUS_BAD_LENGTH => "BAD_LENGTH".to_string(),
        other => format!("UNKNOWN(0x{other:02x})"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fpga_core::{DevField, Manifest};

    const MANIFEST: &str = r#"
[project]
name = "compute"
board = "basys3"
top = "dev_top"

[dev]
baud = 115200
max_payload = 64

[[dev.command]]
name = "ping"
opcode = 0x01

[[dev.command]]
name = "echo"
opcode = 0x02
request = [{ name = "data", type = "bytes" }]
response = [{ name = "data", type = "bytes" }]

[[dev.command]]
name = "sumsq"
opcode = 0x03
request = [{ name = "values", type = "i32", count = "auto" }]
response = [{ name = "result", type = "i64" }]

[[dev.command]]
name = "dot"
opcode = 0x04
request = [
    { name = "a", type = "i32", count = "auto" },
    { name = "b", type = "i32", count = "auto" },
]
response = [{ name = "result", type = "i64" }]
"#;

    fn manifest() -> Manifest {
        Manifest::parse(MANIFEST).expect("manifest")
    }

    #[test]
    fn crc_known_vector() {
        assert_eq!(crc16(b"123456789", 0xFFFF), 0x29B1);
    }

    #[test]
    fn encodes_sumsq() {
        let manifest = manifest();
        let dev = manifest.dev.as_ref().unwrap();
        let command = dev.command("sumsq").unwrap();
        let values = parse_field_args(command, &["--values".into(), "3,-4,5".into()]).unwrap();
        let frame = build_request(dev, command, &values).unwrap();
        assert_eq!(frame[0], 0xAA);
        assert_eq!(frame[1], 0x03);
        assert_eq!(frame[2], 12);
        assert_eq!(&frame[3..7], &[3, 0, 0, 0]);
        assert_eq!(&frame[7..11], &[0xFC, 0xFF, 0xFF, 0xFF]);
    }

    #[test]
    fn encodes_dot_parallel_arrays() {
        let manifest = manifest();
        let dev = manifest.dev.as_ref().unwrap();
        let command = dev.command("dot").unwrap();
        let values = parse_field_args(
            command,
            &["--a".into(), "1,2".into(), "--b".into(), "3,4".into()],
        )
        .unwrap();
        let frame = build_request(dev, command, &values).unwrap();
        assert_eq!(frame[2], 16);
    }

    #[test]
    fn decodes_scalar_i64_response() {
        let manifest = manifest();
        let dev = manifest.dev.as_ref().unwrap();
        let command = dev.command("sumsq").unwrap();
        let mut payload = 50i64.to_le_bytes().to_vec();
        let mut frame = vec![0x55, 0x00, payload.len() as u8];
        frame.append(&mut payload);
        let crc = crc16(&frame[1..], 0xFFFF);
        frame.extend_from_slice(&crc.to_le_bytes());
        let response = decode_response(command, &frame).unwrap();
        assert_eq!(response.status, 0);
        assert_eq!(
            response.values.get("result"),
            Some(&FieldValue::Bits(vec![50]))
        );
    }

    #[test]
    fn rejects_bad_crc() {
        let manifest = manifest();
        let command = manifest.dev.as_ref().unwrap().command("ping").unwrap();
        let frame = [0x55, 0x00, 0x00, 0x00, 0x00];
        assert!(decode_response(command, &frame).is_err());
    }

    #[test]
    fn parses_hex_bytes() {
        let manifest = manifest();
        let command = manifest.dev.as_ref().unwrap().command("echo").unwrap();
        let values = parse_field_args(command, &["--data-hex".into(), "00ff".into()]).unwrap();
        assert_eq!(
            values.get("data"),
            Some(&FieldValue::Bytes(vec![0x00, 0xff]))
        );
    }

    #[test]
    fn bits_21_is_three_bytes() {
        let field = DevField {
            name: "x".into(),
            type_name: "bits".into(),
            width: Some(22),
            signed: None,
            count: None,
        };
        assert_eq!(field.element_bytes().unwrap(), 3);
    }
}
