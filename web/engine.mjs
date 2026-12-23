export async function play(wasm, firmware, input, present) {
  if (!WebAssembly.Suspending) throw Error("This player needs WebAssembly JSPI. Try a current Chrome or Edge.")
  const { instance } = await WebAssembly.instantiate(wasm, { env: {
    fm1_input: input,
    fm1_present: new WebAssembly.Suspending(async (p, n, l, m, a, k) => {
      const { buffer } = api.memory
      return present(new Uint16Array(buffer, p, n), new Uint8Array(buffer, l, m),
                     new Float32Array(buffer, a, k))
    }),
  } })
  const api = instance.exports
  api.__wasm_call_ctors()
  const ptr = api.blood_alloc(firmware.byteLength, 16) >>> 0
  if (!ptr) throw Error("Insufficient memory for this firmware.")
  new Uint8Array(api.memory.buffer, ptr, firmware.byteLength).set(firmware)
  if (await WebAssembly.promising(api.fm1_play)(ptr, firmware.byteLength)) {
    throw Error("Could not run this FM-1 package.")
  }
}
