(module
  (memory (export "memory") 8)
  (func (export "vibe_sdk_version") (result i32) i32.const 1)
  (func (export "vibe_wasm_init") (param f32))
  (func (export "vibe_wasm_io") (result i32) i32.const 1024)
  (func (export "vibe_wasm_event") (param i32 i32 i32 f32 i32))
  (func (export "vibe_wasm_audio") (param i32 i32))
  (func (export "vibe_wasm_draw") (result i32)
    (local $i i32)
    loop $fill
      i32.const 8192 local.get $i i32.const 1 i32.shl i32.add
      i32.const 0x2945 i32.const 0x04df
      local.get $i i32.const 480 i32.rem_u i32.const 40 i32.div_u
      local.get $i i32.const 480 i32.div_u i32.const 40 i32.div_u i32.add i32.const 1 i32.and
      select i32.store16
      local.get $i i32.const 1 i32.add local.tee $i i32.const 153600 i32.lt_u br_if $fill
    end
    i32.const 8192))
