use crate::fs;
use anyhow::{Context, Result, anyhow};
use fm1_soc::machine::Machine;
use std::path::{Path, PathBuf};

const FILE: &str = "flash.sectors";
const SECTOR: usize = 4096;
const RECORD: usize = 4 + SECTOR;

pub struct Flash {
    path: Option<PathBuf>,
    saved: Vec<u8>,
}

impl Flash {
    pub fn open(dir: Option<&Path>) -> Result<Self> {
        let path = dir.map(|dir| dir.join(FILE));
        let saved = match path.as_ref().map(fs::read).transpose() {
            Ok(bytes) => bytes.unwrap_or_default(),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(error) => return Err(error).context("Read saved flash"),
        };
        Ok(Self { path, saved })
    }

    pub fn restore(&self, machine: &mut Machine) -> Result<()> {
        let sectors: Vec<(u32, &[u8])> = self
            .saved
            .as_chunks::<RECORD>()
            .0
            .iter()
            .map(|record| {
                let (at, data) = record.split_at(4);
                (u32::from_le_bytes(at.try_into().unwrap_or_default()), data)
            })
            .collect();
        let restored = if self.saved.len().is_multiple_of(RECORD) {
            machine.restore_sectors(&sectors).map_err(|e| anyhow!(e))
        } else {
            Err(anyhow!("{} is not whole sectors", self.saved.len()))
        };
        if let (Err(_), Some(path)) = (&restored, &self.path) {
            fs::rename(path, path.with_extension("unreadable"))?;
        }
        restored.context("The saved flash was set aside as flash.unreadable")
    }

    pub fn save(&mut self, machine: &Machine) -> Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        let bytes: Vec<u8> = machine
            .changed_sectors()
            .iter()
            .flat_map(|(at, data)| at.to_le_bytes().into_iter().chain(data.iter().copied()))
            .collect();
        if bytes == self.saved {
            return Ok(());
        }
        crate::paths::replace(path, &bytes)?;
        self.saved = bytes;
        Ok(())
    }
}
