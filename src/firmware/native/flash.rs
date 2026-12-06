use anyhow::{Context, Result};
use fm1_soc::machine::Machine;
use std::{
    fs,
    path::{Path, PathBuf},
};

const FILE: &str = "flash.sectors";
const SECTOR: usize = 4096;
const RECORD: usize = 4 + SECTOR;

pub struct Flash {
    path: Option<PathBuf>,
    saved: Vec<u8>,
}

impl Flash {
    pub fn open(dir: Option<&Path>) -> Self {
        let path = dir.map(|dir| dir.join(FILE));
        let saved = path
            .as_ref()
            .and_then(|path| fs::read(path).ok())
            .unwrap_or_default();
        Self { path, saved }
    }

    pub fn restore(&self, machine: &mut Machine) {
        if !self.saved.len().is_multiple_of(RECORD) {
            return;
        }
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
        let _ = machine.restore_sectors(&sectors);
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
        let tmp = path.with_file_name(".write");
        fs::write(&tmp, &bytes).context("Cannot write flash")?;
        fs::rename(tmp, path).context("Cannot write flash")?;
        self.saved = bytes;
        Ok(())
    }
}
