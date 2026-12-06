(module
  (import "env" "vibe_host_store" (func $store (param i32 i32 i32 i32 i32) (result i32)))
  (import "env" "vibe_host_log" (func $log (param i32 i32)))
  (memory (export "memory") 16 16 shared)
  (data (i32.const 100) "preset")
  (data (i32.const 120) "sound")
  (data (i32.const 256) "Cutoff\00Resonance\00Steps\00")
  (data (i32.const 512) "\00\00\00\00\00\01\00\00\00\00\00\00\00\00\80\3f")
  (data (i32.const 528) "\01\00\00\00\07\01\00\00\00\00\00\00\00\00\80\3f")
  (data (i32.const 544) "\02\00\00\00\11\01\00\00\00\00\00\00\00\00\80\41")
  (data (i32.const 640) "\00\00\00\3f\00\00\80\3e\00\00\80\40")
  (data (i32.const 700) "\a0\00\78\00\00\00\00\00\01\00")
  (data (i32.const 1100) "\ff\ff\e0\ff\ff\07\e0\07\1f\f8\00\f8\1f\00\00\00")
  (data (i32.const 1200) "fixture ready")
  (func (export "vibe_sdk_version") (result i32) i32.const 8)
  (func (export "vibe_wasm_init") (param f32)
    i32.const 1200 i32.const 13 call $log
    i32.const 0 i32.const 100 i32.const 6 i32.const 128 i32.const 5 call $store drop)
  (func (export "vibe_wasm_io") (result i32) i32.const 1024)
  (func $mark (param $at i32) (param $on i32)
    local.get $at local.get $on i32.const 0 i32.ne i32.store8)
  (func $crash unreachable)
  (func (export "vibe_wasm_event") (param $kind i32) (param $id i32) (param $down i32) (param f32) (param $midi i32)
    (local $status i32)
    local.get $kind i32.const 3 i32.eq local.get $id i32.const 31 i32.eq i32.and if call $crash end
    local.get $kind i32.const 18 i32.eq
    local.get $kind i32.const 3 i32.eq local.get $id i32.const 21 i32.eq i32.and local.get $down i32.and
    i32.or if
      i32.const 1 i32.const 100 i32.const 6 i32.const 120 i32.const 5 call $store drop
    end
    local.get $kind i32.const 5 i32.eq if
      local.get $midi i32.const 0xf0 i32.and local.set $status
      local.get $status i32.const 0x90 i32.eq local.get $status i32.const 0x80 i32.eq i32.or if
        i32.const 768 local.get $midi i32.const 8 i32.shr_u i32.const 0x7f i32.and i32.add
        local.get $status i32.const 0x90 i32.eq
        local.get $midi i32.const 16 i32.shr_u i32.const 0x7f i32.and i32.const 0 i32.ne i32.and
        call $mark
      end
    end
    local.get $kind i32.const 1 i32.ge_s local.get $kind i32.const 3 i32.le_s i32.and if
      i32.const 864 local.get $kind i32.const 32 i32.mul i32.add local.get $id i32.const 31 i32.and i32.add
      local.get $down call $mark
    end)
  (func (export "vibe_wasm_audio") (param i32 i32)
    i32.const 2048 f32.const 0.5 f32.store
    i32.const 3072 f32.const -0.25 f32.store)
  (func (export "vibe_wasm_draw") (result i32)
    (local $i i32) (local $x i32) (local $held i32)
    loop $fill
      local.get $i i32.const 480 i32.rem_u local.set $x
      i32.const 8192 local.get $i i32.const 1 i32.shl i32.add
      local.get $i i32.const 105600 i32.lt_u if (result i32)
        i32.const 1100 local.get $x i32.const 60 i32.div_u i32.const 1 i32.shl i32.add i32.load16_u
      else
        local.get $x i32.const 15 i32.div_u local.tee $x i32.const 11 i32.shl
        local.get $x i32.const 6 i32.shl i32.or local.get $x i32.or
      end
      i32.store16
      local.get $i i32.const 1 i32.add local.tee $i i32.const 153600 i32.lt_u br_if $fill
    end
    i32.const 768 local.set $i
    loop $count
      local.get $held local.get $i i32.load8_u i32.add local.set $held
      local.get $i i32.const 1 i32.add local.tee $i i32.const 992 i32.lt_u br_if $count
    end
    i32.const 8192 local.get $held i32.store16
    i32.const 8194 i32.const 128 i32.load8_u i32.store16
    i32.const 8192)
  (func (export "vibe_wasm_param_count") (result i32) i32.const 3)
  (func (export "vibe_wasm_param_info") (param i32) (result i32)
    i32.const 512 local.get 0 i32.const 16 i32.mul i32.add)
  (func (export "vibe_wasm_param_value") (param i32) (result f32)
    i32.const 640 local.get 0 i32.const 4 i32.mul i32.add f32.load)
  (func (export "vibe_wasm_param_set") (param i32 f32)
    i32.const 640 local.get 0 i32.const 4 i32.mul i32.add local.get 1 f32.store)
  (func (export "vibe_wasm_stage_info") (result i32) i32.const 700)
  (func (export "vibe_wasm_stage_draw") (result i32)
    (local $i i32)
    loop $fill
      i32.const 320000 local.get $i i32.const 1 i32.shl i32.add
      local.get $i i32.const 160 i32.rem_u i32.const 5 i32.div_u i32.const 11 i32.shl
      local.get $i i32.const 160 i32.div_u i32.const 2 i32.div_u i32.const 5 i32.shl i32.or
      i32.store16
      local.get $i i32.const 1 i32.add local.tee $i i32.const 19200 i32.lt_u br_if $fill
    end
    i32.const 320000))
