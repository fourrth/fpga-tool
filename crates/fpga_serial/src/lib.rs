//! `serialport` adapter: serial enumeration and byte I/O.

#![forbid(unsafe_code)]

use std::io::{Read, Write};
use std::time::Duration;

use fpga_app::{
    Error, Result, SerialConfig, SerialConnection, SerialPortInfo, SerialTransport, ToolInfo,
};
use serialport::{SerialPortInfo as RawPortInfo, SerialPortType};

/// Cross-platform serial adapter.
#[derive(Debug, Default, Clone, Copy)]
pub struct SerialAdapter;

impl SerialAdapter {
    pub fn new() -> Self {
        Self
    }
}

impl SerialTransport for SerialAdapter {
    fn probe(&self) -> ToolInfo {
        match serialport::available_ports() {
            Ok(ports) => {
                ToolInfo::available("serialport", Some(format!("{} port(s)", ports.len())))
            }
            Err(error) => ToolInfo::missing("serialport", error.to_string()),
        }
    }

    fn ports(&self) -> Result<Vec<SerialPortInfo>> {
        let ports = serialport::available_ports()
            .map_err(|error| Error::Tool(format!("serial enumeration failed: {error}")))?;
        Ok(ports.into_iter().map(port_info).collect())
    }

    fn open(&self, config: &SerialConfig) -> Result<Box<dyn SerialConnection>> {
        let port = serialport::new(&config.port, config.baud)
            .timeout(Duration::from_millis(config.timeout_ms))
            .open()
            .map_err(|error| {
                Error::Tool(format!(
                    "failed to open {} at {} baud: {error}",
                    config.port, config.baud
                ))
            })?;
        Ok(Box::new(Port(port)))
    }
}

fn port_info(port: RawPortInfo) -> SerialPortInfo {
    let (vid, pid, interface, serial_number, description) = match port.port_type {
        SerialPortType::UsbPort(usb) => (
            Some(usb.vid),
            Some(usb.pid),
            usb.interface,
            usb.serial_number,
            usb.product
                .or(usb.manufacturer)
                .unwrap_or_else(|| "USB serial".to_string()),
        ),
        SerialPortType::BluetoothPort => (None, None, None, None, "Bluetooth serial".to_string()),
        SerialPortType::PciPort => (None, None, None, None, "PCI serial".to_string()),
        SerialPortType::Unknown => (None, None, None, None, "serial".to_string()),
    };
    #[cfg(target_os = "linux")]
    let interface = interface.or_else(|| linux_interface(&port.port_name));
    SerialPortInfo {
        device: port.port_name,
        description,
        vid,
        pid,
        interface,
        serial_number,
    }
}

struct Port(Box<dyn serialport::SerialPort>);

impl SerialConnection for Port {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.0.read(buffer)
    }

    fn write_all(&mut self, buffer: &[u8]) -> std::io::Result<()> {
        self.0.write_all(buffer)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.0.flush()
    }
}

#[cfg(target_os = "linux")]
fn linux_interface(device: &str) -> Option<u8> {
    use std::path::PathBuf;

    let name = std::path::Path::new(device).file_name()?.to_str()?;
    let sys = PathBuf::from("/sys/class/tty").join(name).join("device");
    let tty = std::fs::canonicalize(sys).ok()?;
    let interface = tty.parent()?.join("bInterfaceNumber");
    let text = std::fs::read_to_string(interface).ok()?;
    u8::from_str_radix(text.trim(), 16).ok()
}
