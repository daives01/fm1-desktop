use wasm_bindgen::prelude::*;
#[wasm_bindgen]
extern "C" {
    pub fn fm1_start(bytes: &[u8]);
    pub fn fm1_stop();
    pub fn fm1_input(kind: i32, id: i32, value: i32);
    pub fn fm1_frame() -> Vec<u8>;
    pub fn fm1_error() -> String;
}
