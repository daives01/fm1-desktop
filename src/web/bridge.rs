use crate::{diag::Diag, midi::Controls, session::Sink};
use std::io;

pub enum Service {}

#[derive(Clone)]
pub enum BridgeSink {}

impl Service {
    pub fn start(_: Diag, _: impl Fn() + Send + 'static) -> io::Result<Self> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub fn attached(&self) -> Option<u32> {
        match *self {}
    }

    pub fn sink(&self) -> Option<BridgeSink> {
        match *self {}
    }

    pub fn route(&self, _: Option<Controls>) {
        match *self {}
    }

    pub fn selection(&self) -> Option<usize> {
        match *self {}
    }

    pub fn library<'a>(&self, _: impl Iterator<Item = &'a str> + Clone, _: Option<usize>) {
        match *self {}
    }

    pub fn frame(&self, _: &[u8]) {
        match *self {}
    }

    pub fn firmware(&self, _: &str) {
        match *self {}
    }
}

impl Sink for BridgeSink {
    fn rate(&self) -> u32 {
        match *self {}
    }

    fn queued(&self) -> Option<usize> {
        match *self {}
    }

    fn push(&mut self, _: &[[f32; 2]]) {
        match *self {}
    }

    fn failed(&mut self) -> bool {
        match *self {}
    }
}
