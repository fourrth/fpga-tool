//! Project-local serial command schema (`[dev]` in `fpga.toml`).
//!
//! The wire format is always bytes. The field types only describe how the host
//! CLI encodes a command and how the generated RTL wrapper exposes it.

use std::collections::BTreeSet;

use serde::Deserialize;

use crate::error::{Error, Result};

/// Serial/command configuration.
#[derive(Debug, Clone, Deserialize)]
pub struct DevConfig {
    #[serde(default = "default_baud")]
    pub baud: u32,
    #[serde(default = "default_max_payload")]
    pub max_payload: usize,
    #[serde(default, alias = "command")]
    pub commands: Vec<DevCommand>,
}

/// One registered command.
#[derive(Debug, Clone, Deserialize)]
pub struct DevCommand {
    pub name: String,
    pub opcode: u8,
    #[serde(default)]
    pub request: Vec<DevField>,
    #[serde(default)]
    pub response: Vec<DevField>,
}

/// One field in a command request/response.
#[derive(Debug, Clone, Deserialize)]
pub struct DevField {
    pub name: String,
    #[serde(rename = "type")]
    pub type_name: String,
    #[serde(default)]
    pub width: Option<u16>,
    #[serde(default)]
    pub signed: Option<bool>,
    /// `1`/omitted = scalar, integer = fixed array, `"auto"` = count from length.
    #[serde(default)]
    pub count: Option<CountSpec>,
}

/// Count syntax in TOML.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum CountSpec {
    Auto(String),
    Fixed(usize),
}

/// Resolved field type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldType {
    Bits { width: u16, signed: bool },
    Bytes,
}

/// Resolved repetition count.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldCount {
    Scalar,
    Fixed(usize),
    Auto,
}

impl DevConfig {
    pub fn validate(&self) -> Result<()> {
        if self.baud == 0 {
            return Err(Error::Manifest("dev.baud must be greater than zero".into()));
        }
        if !(1..=64).contains(&self.max_payload) {
            return Err(Error::Manifest(
                "dev.max_payload must be between 1 and 64".into(),
            ));
        }

        let mut names = BTreeSet::new();
        let mut opcodes = BTreeSet::new();
        for command in &self.commands {
            let name = command.name.trim();
            if name.is_empty() {
                return Err(Error::Manifest("dev command name must not be empty".into()));
            }
            if !name
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
                || name.starts_with(|ch: char| ch.is_ascii_digit())
            {
                return Err(Error::Manifest(format!(
                    "dev command name '{name}' must be a SystemVerilog identifier"
                )));
            }
            if !names.insert(name.to_string()) {
                return Err(Error::Manifest(format!(
                    "duplicate dev command name '{name}'"
                )));
            }
            if command.opcode == 0x00 || command.opcode == 0x55 || command.opcode == 0xAA {
                return Err(Error::Manifest(format!(
                    "dev command '{name}' uses reserved opcode 0x{:02x}",
                    command.opcode
                )));
            }
            if !opcodes.insert(command.opcode) {
                return Err(Error::Manifest(format!(
                    "duplicate dev opcode 0x{:02x}",
                    command.opcode
                )));
            }

            validate_fields(&command.request, "request", name, self.max_payload)?;
            validate_fields(&command.response, "response", name, self.max_payload)?;
        }
        Ok(())
    }

    pub fn command(&self, name: &str) -> Option<&DevCommand> {
        self.commands.iter().find(|command| command.name == name)
    }

    pub fn next_opcode(&self) -> Option<u8> {
        (1u8..=0xFE).find(|opcode| {
            *opcode != 0x55
                && *opcode != 0xAA
                && !self
                    .commands
                    .iter()
                    .any(|command| command.opcode == *opcode)
        })
    }
}

impl DevField {
    /// Resolve the field's wire/port type.
    pub fn field_type(&self) -> std::result::Result<FieldType, String> {
        let name = &self.name;
        if self.type_name == "bytes" {
            if self.width.is_some() || self.signed.is_some() || self.count.is_some() {
                return Err(format!(
                    "dev field '{name}': bytes fields do not take width/signed/count"
                ));
            }
            return Ok(FieldType::Bytes);
        }

        if self.type_name == "bits" {
            let width = self
                .width
                .ok_or_else(|| format!("dev field '{name}': bits requires width"))?;
            if !(1..=64).contains(&width) {
                return Err(format!(
                    "dev field '{name}': width must be between 1 and 64"
                ));
            }
            return Ok(FieldType::Bits {
                width,
                signed: self.signed.unwrap_or(false),
            });
        }

        let (width, signed) = match self.type_name.as_str() {
            "u8" => (8, false),
            "u16" => (16, false),
            "u32" => (32, false),
            "u64" => (64, false),
            "i8" => (8, true),
            "i16" => (16, true),
            "i32" => (32, true),
            "i64" => (64, true),
            other => return Err(format!("dev field '{name}': unknown type '{other}'")),
        };
        if self.width.is_some() || self.signed.is_some() {
            return Err(format!(
                "dev field '{name}': width/signed are implied by type '{0}'",
                self.type_name
            ));
        }
        Ok(FieldType::Bits { width, signed })
    }

    /// Resolve the field's repetition count.
    pub fn field_count(&self) -> std::result::Result<FieldCount, String> {
        if self.type_name == "bytes" {
            return Ok(FieldCount::Auto);
        }
        Ok(match &self.count {
            None => FieldCount::Scalar,
            Some(CountSpec::Fixed(0)) => {
                return Err(format!(
                    "dev field '{}': fixed count must be greater than zero",
                    self.name
                ))
            }
            Some(CountSpec::Fixed(count)) => FieldCount::Fixed(*count),
            Some(CountSpec::Auto(value)) if value == "auto" => FieldCount::Auto,
            Some(CountSpec::Auto(value)) => {
                return Err(format!(
                    "dev field '{}': count must be an integer or \"auto\", got '{value}'",
                    self.name
                ))
            }
        })
    }

    /// Bytes occupied by one element.
    pub fn element_bytes(&self) -> std::result::Result<usize, String> {
        match self.field_type()? {
            FieldType::Bits { width, .. } => Ok(usize::from(width).div_ceil(8)),
            FieldType::Bytes => Ok(1),
        }
    }

    /// Maximum element count that fits in the payload.
    pub fn max_count(&self, max_payload: usize) -> std::result::Result<usize, String> {
        let element = self.element_bytes()?;
        Ok((max_payload / element).max(1))
    }
}

fn validate_fields(
    fields: &[DevField],
    side: &str,
    command: &str,
    max_payload: usize,
) -> Result<()> {
    let mut names = BTreeSet::new();
    let mut bytes_fields = 0usize;
    let mut auto_fields = 0usize;
    let mut fixed_bytes = 0usize;
    let mut auto_element_bytes = 0usize;

    for field in fields {
        if field.name.trim().is_empty() {
            return Err(Error::Manifest(format!(
                "dev command '{command}' {side}: field name must not be empty"
            )));
        }
        if !field
            .name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
        {
            return Err(Error::Manifest(format!(
                "dev command '{command}' {side}: field name '{}' must be an identifier",
                field.name
            )));
        }
        if !names.insert(field.name.clone()) {
            return Err(Error::Manifest(format!(
                "dev command '{command}' {side}: duplicate field '{}'",
                field.name
            )));
        }

        let field_type = field.field_type().map_err(Error::Manifest)?;
        let count = field.field_count().map_err(Error::Manifest)?;
        match field_type {
            FieldType::Bytes => {
                bytes_fields += 1;
                if fields.len() != 1 {
                    return Err(Error::Manifest(format!(
                        "dev command '{command}' {side}: a bytes field must be the only field"
                    )));
                }
            }
            FieldType::Bits { .. } => {
                let element = field.element_bytes().map_err(Error::Manifest)?;
                match count {
                    FieldCount::Scalar => fixed_bytes += element,
                    FieldCount::Fixed(n) => fixed_bytes += element.saturating_mul(n),
                    FieldCount::Auto => {
                        auto_fields += 1;
                        auto_element_bytes += element;
                    }
                }
            }
        }
    }

    if bytes_fields > 1 {
        return Err(Error::Manifest(format!(
            "dev command '{command}' {side}: at most one bytes field is supported"
        )));
    }
    if auto_fields > 0 && auto_element_bytes == 0 {
        return Err(Error::Manifest(format!(
            "dev command '{command}' {side}: auto field has zero element size"
        )));
    }
    if auto_fields > 0 && bytes_fields > 0 {
        return Err(Error::Manifest(format!(
            "dev command '{command}' {side}: bytes cannot be combined with auto arrays"
        )));
    }
    if auto_fields > 0 && fixed_bytes > 0 {
        return Err(Error::Manifest(format!(
            "dev command '{command}' {side}: auto arrays must be the only fields"
        )));
    }
    if side == "response" && auto_fields > 0 {
        return Err(Error::Manifest(format!(
            "dev command '{command}' response: auto arrays are not supported yet"
        )));
    }
    if auto_fields == 0 && fixed_bytes > max_payload {
        return Err(Error::Manifest(format!(
            "dev command '{command}' {side}: {fixed_bytes} bytes exceeds max_payload {max_payload}"
        )));
    }
    if fixed_bytes > max_payload {
        return Err(Error::Manifest(format!(
            "dev command '{command}' {side}: fixed fields exceed max_payload"
        )));
    }
    Ok(())
}

fn default_baud() -> u32 {
    115_200
}

fn default_max_payload() -> usize {
    64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> DevConfig {
        toml::from_str(text).expect("dev config")
    }

    #[test]
    fn accepts_bits_bytes_and_aliases() {
        let config = parse(
            r#"
baud = 115200
max_payload = 64

[[commands]]
name = "sumsq"
opcode = 0x03
request = [{ name = "values", type = "i32", count = "auto" }]
response = [{ name = "result", type = "i64" }]

[[commands]]
name = "echo"
opcode = 0x02
request = [{ name = "data", type = "bytes" }]
response = [{ name = "data", type = "bytes" }]

[[commands]]
name = "raw"
opcode = 0x06
request = [{ name = "tag", type = "bits", width = 22 }]
"#,
        );
        config.validate().expect("valid");
        assert_eq!(
            config.commands[0].request[0].field_type().unwrap(),
            FieldType::Bits {
                width: 32,
                signed: true
            }
        );
        assert_eq!(
            config.commands[2].request[0].field_type().unwrap(),
            FieldType::Bits {
                width: 22,
                signed: false
            }
        );
    }

    #[test]
    fn rejects_duplicate_opcodes_and_bad_widths() {
        let config = parse(
            r#"
[[commands]]
name = "a"
opcode = 1
request = [{ name = "x", type = "bits", width = 65 }]

[[commands]]
name = "b"
opcode = 1
"#,
        );
        assert!(config.validate().is_err());
    }

    #[test]
    fn rejects_bytes_mixed_with_other_fields() {
        let config = parse(
            r#"
[[commands]]
name = "bad"
opcode = 1
request = [
    { name = "a", type = "u8" },
    { name = "b", type = "bytes" },
]
"#,
        );
        assert!(config.validate().is_err());
    }

    #[test]
    fn allocates_next_opcode() {
        let config = parse(
            r#"
[[commands]]
name = "a"
opcode = 1
[[commands]]
name = "b"
opcode = 3
"#,
        );
        assert_eq!(config.next_opcode(), Some(2));
    }
}
