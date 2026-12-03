//! Board support data for v0.1.

/// Vendor-neutral board description.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Board {
    /// Short board id used in `fpga.toml` and `target/<id>/`.
    pub id: &'static str,
    /// FPGA part passed to synthesis.
    pub part: &'static str,
    /// Board name understood by openFPGALoader.
    pub programmer_board: &'static str,
    /// Board oscillator frequency.
    pub clock_hz: u64,
    /// Native constraint file extension for this board's flow.
    pub constraint_ext: &'static str,
    /// USB UART used by the `dev` command, when known.
    pub uart: Option<UartInfo>,
}

/// USB UART identity for board auto-detection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UartInfo {
    pub vid: u16,
    pub pid: u16,
    /// USB interface number for the UART (FT2232H channel B is 1).
    pub interface: Option<u8>,
    pub baud: u32,
}

/// Digilent Basys 3 (Artix-7 XC7A35T).
pub const BASYS3: Board = Board {
    id: "basys3",
    part: "xc7a35tcpg236-1",
    programmer_board: "basys3",
    clock_hz: 100_000_000,
    constraint_ext: "xdc",
    uart: Some(UartInfo {
        vid: 0x0403,
        pid: 0x6010,
        interface: Some(1),
        baud: 115_200,
    }),
};

/// Boards known to this build.
pub const SUPPORTED_BOARDS: &[Board] = &[BASYS3];

impl Board {
    /// Look up a board by its short id.
    pub fn by_name(id: &str) -> Option<Board> {
        SUPPORTED_BOARDS
            .iter()
            .copied()
            .find(|board| board.id == id)
    }

    /// Comma-separated list used in error messages.
    pub fn supported_names() -> String {
        SUPPORTED_BOARDS
            .iter()
            .map(|board| board.id)
            .collect::<Vec<_>>()
            .join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks_up_basys3() {
        let board = Board::by_name("basys3").expect("basys3 exists");
        assert_eq!(board.part, "xc7a35tcpg236-1");
        assert_eq!(board.programmer_board, "basys3");
        assert_eq!(board.clock_hz, 100_000_000);
        assert_eq!(board.uart.unwrap().vid, 0x0403);
    }

    #[test]
    fn unknown_board_is_none() {
        assert!(Board::by_name("not-a-board").is_none());
    }
}
