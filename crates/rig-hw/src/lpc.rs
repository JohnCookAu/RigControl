//! The `LpcIO` PawnIO module: Super I/O configuration registers and the
//! I/O ports of the chip's hardware monitor. The module itself only allows
//! the Super I/O register/data ports and the address ranges ("BARs") the chip reports.

use crate::pawnio::Module;
use crate::Result;

static BLOB: &[u8] = include_bytes!("../modules/LpcIO.bin");

/// Super I/O register ports for slot 0 and slot 1.
pub const SLOT_PORTS: [u16; 2] = [0x2E, 0x4E];

pub struct LpcIo {
    m: Module,
    reg_port: u16,
}

impl LpcIo {
    pub fn open() -> Result<Self> {
        Ok(Self { m: Module::load("LpcIO", BLOB)?, reg_port: SLOT_PORTS[0] })
    }

    pub fn select_slot(&mut self, slot: u8) -> Result<()> {
        self.m.execute("ioctl_select_slot", &[slot as u64], 0)?;
        self.reg_port = SLOT_PORTS[slot as usize];
        Ok(())
    }

    pub fn reg_port(&self) -> u16 {
        self.reg_port
    }

    /// Whitelist the chip's I/O ranges so `inb`/`outb` may use them.
    pub fn find_bars(&self) -> Result<()> {
        self.m.execute("ioctl_find_bars", &[], 0).map(|_| ())
    }

    pub fn inb(&self, port: u16) -> Result<u8> {
        Ok(self.m.execute("ioctl_pio_inb", &[port as u64], 1)?.first().copied().unwrap_or(0) as u8)
    }

    pub fn outb(&self, port: u16, value: u8) -> Result<()> {
        self.m.execute("ioctl_pio_outb", &[port as u64, value as u64], 0).map(|_| ())
    }

    /// Read a Super I/O configuration register.
    pub fn sio_inb(&self, reg: u8) -> Result<u8> {
        Ok(self.m.execute("ioctl_superio_inb", &[reg as u64], 1)?.first().copied().unwrap_or(0) as u8)
    }

    /// Read a 16-bit configuration register pair (`reg` is the high byte).
    pub fn sio_inw(&self, reg: u8) -> Result<u16> {
        Ok(self.m.execute("ioctl_superio_inw", &[reg as u64], 1)?.first().copied().unwrap_or(0) as u16)
    }

    pub fn sio_outb(&self, reg: u8, value: u8) -> Result<()> {
        self.m.execute("ioctl_superio_outb", &[reg as u64, value as u64], 0).map(|_| ())
    }

    /// Enter configuration mode (Winbond/Nuvoton: 0x87 twice).
    pub fn enter(&self) -> Result<()> {
        self.outb(self.reg_port, 0x87)?;
        self.outb(self.reg_port, 0x87)
    }

    /// Leave configuration mode.
    pub fn exit(&self) -> Result<()> {
        self.outb(self.reg_port, 0xAA)
    }
}
