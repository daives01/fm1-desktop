use super::{
    codec::{self, PIXELS},
    wire::{self, Reply, SEQUENCES},
};

const LONGEST_SYSEX: usize = 747;

pub struct Device {
    pub panel: Vec<u16>,
    pub shown: Vec<u16>,
    pub token: u32,
    pub sequence: u16,
    pub synced: bool,
    pub drop_next: bool,
}

impl Device {
    pub fn new(token: u32) -> Self {
        Self {
            panel: vec![0; PIXELS],
            shown: vec![0; PIXELS],
            token,
            sequence: 0,
            synced: false,
            drop_next: false,
        }
    }

    pub fn take(&mut self, message: &[u8]) -> Vec<Reply> {
        if message == wire::hello() {
            self.synced = true;
            return vec![Reply::Welcome {
                capacity: 16_128,
                token: self.token,
                sequence: self.sequence,
            }];
        }
        if std::mem::take(&mut self.drop_next) {
            return Vec::new();
        }
        let Some((sequence, show, update)) = wire::read_update(message) else {
            return Vec::new();
        };
        if !self.synced
            || message.len() > LONGEST_SYSEX
            || sequence != (self.sequence + 1) % SEQUENCES
            || codec::decode(&mut self.panel, update.start, &update.data).is_err()
        {
            self.synced = false;
            self.token += 1;
            return vec![Reply::Ack {
                sequence,
                refused: true,
            }];
        }
        self.sequence = sequence;
        let mut replies = vec![Reply::Ack {
            sequence,
            refused: false,
        }];
        if show {
            self.shown.clone_from(&self.panel);
            replies.push(Reply::Shown { sequence });
        }
        replies
    }
}
