use crate::diag::Diag;
use std::path::Path;

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    pub url: String,
}

pub fn disabled() -> bool {
    true
}

pub fn check(_: &Path, _: &str, _: &Diag) -> Option<Release> {
    None
}
