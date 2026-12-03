//! Host-side `dev` use cases.

use std::time::{Duration, Instant};

use fpga_core::{Board, DevCommand};

use crate::dev_codec::{
    build_request, decode_response, parse_field_args, DevResponse, FieldValues, MAGIC_RESP,
};
use crate::error::{Error, Result};
use crate::project::Project;
use crate::services::{SerialConfig, SerialPortInfo};

/// Result of one dev command.
#[derive(Debug, Clone)]
pub struct DevReport {
    pub port: String,
    pub baud: u32,
    pub response: DevResponse,
}

/// Select the board UART from discovered ports.
pub fn select_port(
    board: Board,
    explicit: Option<&str>,
    ports: &[SerialPortInfo],
) -> Result<String> {
    if let Some(port) = explicit {
        return Ok(port.to_string());
    }
    let uart = board
        .uart
        .ok_or_else(|| Error::Dev(format!("board '{}' has no UART metadata", board.id)))?;
    let matching: Vec<&SerialPortInfo> = ports
        .iter()
        .filter(|port| port.vid == Some(uart.vid) && port.pid == Some(uart.pid))
        .collect();
    if let Some(interface) = uart.interface {
        let by_interface: Vec<&SerialPortInfo> = matching
            .iter()
            .copied()
            .filter(|port| port.interface == Some(interface))
            .collect();
        if let [port] = by_interface.as_slice() {
            return Ok(port.device.clone());
        }
    }
    match matching.as_slice() {
        [port] => Ok(port.device.clone()),
        [] if ports.len() == 1 => Ok(ports[0].device.clone()),
        [] => Err(Error::Dev(format!(
            "no {} UART found; run `fpga dev ports` or pass --port",
            board.id
        ))),
        many => {
            let list = many
                .iter()
                .map(|port| format!("{} ({})", port.device, port.description))
                .collect::<Vec<_>>()
                .join(", ");
            Err(Error::Dev(format!(
                "multiple {:04x}:{:04x} serial ports found: {list}; pass --port",
                uart.vid, uart.pid
            )))
        }
    }
}

/// List serial ports for a project's board.
pub fn ports(
    _project: &Project,
    serial: Option<&dyn crate::services::SerialTransport>,
) -> Result<Vec<SerialPortInfo>> {
    let serial = serial.ok_or_else(|| Error::Dev("serial support is not configured".into()))?;
    let ports = serial.ports()?;
    if ports.is_empty() {
        return Err(Error::Dev("no serial ports found".into()));
    }
    Ok(ports)
}

/// Run one project command.
pub fn invoke(
    project: &Project,
    serial: Option<&dyn crate::services::SerialTransport>,
    command_name: &str,
    args: &[String],
    port: Option<&str>,
    baud: Option<u32>,
) -> Result<DevReport> {
    let dev = project
        .manifest
        .dev
        .as_ref()
        .ok_or_else(|| Error::Dev("project has no [dev] section".into()))?;
    let command = dev
        .command(command_name)
        .ok_or_else(|| Error::Dev(format!("unknown dev command '{command_name}'")))?;

    let values = parse_field_args(command, args)?;
    let frame = build_request(dev, command, &values)?;

    let serial = serial.ok_or_else(|| Error::Dev("serial support is not configured".into()))?;
    let ports = serial.ports()?;
    let port = select_port(project.board, port, &ports)?;
    let baud = baud.unwrap_or(dev.baud);
    let timeout_ms = 2_000;
    let mut connection = serial.open(&SerialConfig {
        port: port.clone(),
        baud,
        timeout_ms,
    })?;
    connection.write_all(&frame)?;
    connection.flush()?;

    let response_frame = read_frame(connection.as_mut(), Duration::from_millis(timeout_ms))?;
    let response = decode_response(command, &response_frame)?;
    Ok(DevReport {
        port,
        baud,
        response,
    })
}

/// List command names and short signatures.
pub fn command_list(project: &Project) -> Result<Vec<String>> {
    let dev = project
        .manifest
        .dev
        .as_ref()
        .ok_or_else(|| Error::Dev("project has no [dev] section".into()))?;
    Ok(dev
        .commands
        .iter()
        .map(|command| format!("{}{}", command.name, signature(command)))
        .collect())
}

pub fn response_values(report: &DevReport) -> &FieldValues {
    &report.response.values
}

fn signature(command: &DevCommand) -> String {
    let request = command
        .request
        .iter()
        .map(|field| format!("--{} <{}>", field.name, field.type_name))
        .collect::<Vec<_>>()
        .join(" ");
    if request.is_empty() {
        String::new()
    } else {
        format!(" {request}")
    }
}

fn read_frame(
    connection: &mut dyn crate::services::SerialConnection,
    timeout: Duration,
) -> Result<Vec<u8>> {
    let deadline = Instant::now() + timeout;
    let mut magic = [0u8; 1];
    loop {
        match connection.read(&mut magic) {
            Ok(1) if magic[0] == MAGIC_RESP => break,
            Ok(1) => continue,
            Ok(_) => return Err(Error::Dev("serial read returned no data".into())),
            Err(error) if error.kind() == std::io::ErrorKind::TimedOut => {
                if Instant::now() >= deadline {
                    return Err(Error::Dev(
                        "timed out waiting for the FPGA response; is the bitstream loaded?".into(),
                    ));
                }
            }
            Err(error) => return Err(Error::Dev(format!("serial read failed: {error}"))),
        }
    }

    let mut header = [0u8; 2];
    read_exact(connection, &mut header, deadline)?;
    let status = header[0];
    let length = usize::from(header[1]);
    let mut frame = Vec::with_capacity(length + 5);
    frame.push(MAGIC_RESP);
    frame.push(status);
    frame.push(header[1]);
    let mut payload = vec![0u8; length];
    read_exact(connection, &mut payload, deadline)?;
    frame.extend_from_slice(&payload);
    let mut crc = [0u8; 2];
    read_exact(connection, &mut crc, deadline)?;
    frame.extend_from_slice(&crc);
    Ok(frame)
}

fn read_exact(
    connection: &mut dyn crate::services::SerialConnection,
    buffer: &mut [u8],
    deadline: Instant,
) -> Result<()> {
    let mut offset = 0;
    while offset < buffer.len() {
        match connection.read(&mut buffer[offset..]) {
            Ok(0) => return Err(Error::Dev("serial connection closed".into())),
            Ok(count) => offset += count,
            Err(error) if error.kind() == std::io::ErrorKind::TimedOut => {
                if Instant::now() >= deadline {
                    return Err(Error::Dev("timed out reading the FPGA response".into()));
                }
            }
            Err(error) => return Err(Error::Dev(format!("serial read failed: {error}"))),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use fpga_core::BASYS3;

    fn port(device: &str, vid: Option<u16>, pid: Option<u16>) -> SerialPortInfo {
        SerialPortInfo {
            device: device.into(),
            description: "test".into(),
            vid,
            pid,
            interface: None,
            serial_number: None,
        }
    }

    #[test]
    fn selects_explicit_or_single_ftdi() {
        let ports = vec![
            port("COM3", Some(0x0403), Some(0x6010)),
            port("COM9", Some(0x1234), Some(0x5678)),
        ];
        assert_eq!(select_port(BASYS3, Some("COM9"), &ports).unwrap(), "COM9");
        assert!(select_port(BASYS3, None, &ports).is_ok());
    }

    #[test]
    fn falls_back_to_single_port() {
        let ports = vec![port("/dev/ttyUSB0", None, None)];
        assert_eq!(select_port(BASYS3, None, &ports).unwrap(), "/dev/ttyUSB0");
    }

    #[test]
    fn prefers_ftdi_interface_b() {
        let mut a = port("ttyUSB0", Some(0x0403), Some(0x6010));
        a.interface = Some(0);
        let mut b = port("ttyUSB1", Some(0x0403), Some(0x6010));
        b.interface = Some(1);
        assert_eq!(select_port(BASYS3, None, &[a, b]).unwrap(), "ttyUSB1");
    }

    #[test]
    fn rejects_ambiguous_ftdi_ports() {
        let ports = vec![
            port("COM3", Some(0x0403), Some(0x6010)),
            port("COM4", Some(0x0403), Some(0x6010)),
        ];
        assert!(select_port(BASYS3, None, &ports).is_err());
    }
}

/// Result of registering a new command.
#[derive(Debug, Clone)]
pub struct NewCommandReport {
    pub name: String,
    pub opcode: u8,
    pub stub: Option<std::path::PathBuf>,
    pub generated: Vec<std::path::PathBuf>,
}

/// Append a typed command to `fpga.toml`, create a stub, and regenerate RTL.
pub fn new_command(
    cwd: &std::path::Path,
    name: &str,
    request: &[String],
    response: &[String],
    opcode: Option<u8>,
) -> Result<NewCommandReport> {
    let manifest_path = cwd.join("fpga.toml");
    let original = std::fs::read_to_string(&manifest_path)?;
    let manifest = fpga_core::Manifest::parse(&original)?;
    let dev = manifest
        .dev
        .as_ref()
        .ok_or_else(|| Error::Dev("project has no [dev] section".into()))?;
    if dev.command(name).is_some() {
        return Err(Error::Dev(format!("dev command '{name}' already exists")));
    }
    let opcode = opcode
        .or_else(|| dev.next_opcode())
        .ok_or_else(|| Error::Dev("no free dev opcode".into()))?;

    let request_fields = request
        .iter()
        .map(|field| parse_field_spec(field))
        .collect::<Result<Vec<_>>>()?;
    let response_fields = response
        .iter()
        .map(|field| parse_field_spec(field))
        .collect::<Result<Vec<_>>>()?;

    let mut addition = format!("\n[[dev.command]]\nname = \"{name}\"\nopcode = 0x{opcode:02x}\n");
    if !request_fields.is_empty() {
        addition.push_str(&format!(
            "request = {}\n",
            field_array_toml(&request_fields)
        ));
    }
    if !response_fields.is_empty() {
        addition.push_str(&format!(
            "response = {}\n",
            field_array_toml(&response_fields)
        ));
    }
    let updated = format!("{original}{addition}");
    if let Err(error) = fpga_core::Manifest::parse(&updated) {
        return Err(error.into());
    }
    std::fs::write(&manifest_path, &updated)?;

    let result = (|| -> Result<NewCommandReport> {
        let mut project = Project::load(cwd)?;
        let command = project
            .manifest
            .dev
            .as_ref()
            .and_then(|dev| dev.command(name))
            .ok_or_else(|| Error::Dev(format!("new command '{name}' was not registered")))?
            .clone();
        let stub = if crate::devgen::needs_wrapper(&command) {
            Some(crate::devgen::create_stub(&project, &command)?)
        } else {
            None
        };
        let generated = project.sync_dev()?;
        Ok(NewCommandReport {
            name: name.to_string(),
            opcode: command.opcode,
            stub,
            generated,
        })
    })();
    if result.is_err() {
        let _ = std::fs::write(&manifest_path, original);
    }
    result
}

fn parse_field_spec(spec: &str) -> Result<fpga_core::DevField> {
    let (name, type_spec) = spec
        .split_once(':')
        .ok_or_else(|| Error::Dev(format!("field '{spec}' must be name:type")))?;
    if name.is_empty() {
        return Err(Error::Dev(format!("field '{spec}' has an empty name")));
    }
    let (base, count) = if let Some(base) = type_spec.strip_suffix("[]") {
        (base, Some(fpga_core::CountSpec::Auto("auto".to_string())))
    } else if let Some(open) = type_spec.rfind('[') {
        if !type_spec.ends_with(']') {
            return Err(Error::Dev(format!("bad array type '{type_spec}'")));
        }
        let count = type_spec[open + 1..type_spec.len() - 1]
            .parse::<usize>()
            .map_err(|_| Error::Dev(format!("bad array count in '{type_spec}'")))?;
        (&type_spec[..open], Some(fpga_core::CountSpec::Fixed(count)))
    } else {
        (type_spec, None)
    };

    let (type_name, width, signed) = if base == "bytes" {
        ("bytes".to_string(), None, None)
    } else if let Some(width) = base.strip_prefix("bits:") {
        let width = width
            .parse::<u16>()
            .map_err(|_| Error::Dev(format!("bad width in '{type_spec}'")))?;
        ("bits".to_string(), Some(width), None)
    } else if matches!(
        base,
        "u8" | "u16" | "u32" | "u64" | "i8" | "i16" | "i32" | "i64"
    ) {
        (base.to_string(), None, None)
    } else {
        return Err(Error::Dev(format!("unknown field type '{base}'")));
    };
    Ok(fpga_core::DevField {
        name: name.to_string(),
        type_name,
        width,
        signed,
        count,
    })
}

fn field_array_toml(fields: &[fpga_core::DevField]) -> String {
    let entries = fields
        .iter()
        .map(|field| {
            let mut parts = vec![
                format!("name = \"{}\"", field.name),
                format!("type = \"{}\"", field.type_name),
            ];
            if let Some(width) = field.width {
                parts.push(format!("width = {width}"));
            }
            if let Some(count) = &field.count {
                match count {
                    fpga_core::CountSpec::Auto(_) => parts.push("count = \"auto\"".to_string()),
                    fpga_core::CountSpec::Fixed(value) => parts.push(format!("count = {value}")),
                }
            }
            format!("{{ {} }}", parts.join(", "))
        })
        .collect::<Vec<_>>()
        .join(", ");
    format!("[{entries}]")
}
