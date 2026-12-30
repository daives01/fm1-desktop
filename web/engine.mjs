// (index, r, budget, stop, flags, block) => table[index](r, budget, stop, flags, block),
// repeated while the result names the next region (see Region.lookup).
const body = [
  1, 1, 126,
  3, 64,
  32, 1, 32, 2, 32, 3, 32, 4, 32, 5, 32, 0, 17, 0, 0, 34, 6,
  66, 62, 136, 167, 65, 1, 70, 4, 64,
  32, 6, 167, 34, 0, 65, 28, 118, 33, 4,
  32, 0, 65, 255, 1, 113, 33, 5,
  32, 0, 65, 8, 118, 65, 255, 255, 63, 113, 33, 0,
  32, 6, 66, 32, 136, 167, 65, 255, 255, 255, 255, 3, 113, 33, 2,
  12, 1, 11, 11,
  32, 6, 11,
]
const trampoline = Uint8Array.from([
  0, 97, 115, 109, 1, 0, 0, 0,
  1, 20, 2, 96, 5, 127, 127, 127, 127, 127, 1, 126, 96, 6, 127, 127, 127, 127, 127, 127, 1, 126,
  2, 9, 1, 1, 101, 1, 116, 1, 112, 0, 0,
  3, 2, 1, 1,
  7, 5, 1, 1, 102, 0, 0,
  10, body.length + 2, 1, body.length, ...body,
])

export async function play(wasm, firmware, input, present, translate = true) {
  if (!WebAssembly.Suspending) throw Error("This player needs WebAssembly JSPI. Try a current Chrome or Edge.")
  const t = new WebAssembly.Table({ element: "anyfunc", initial: 1 })
  const link = (bytes, m) => new WebAssembly.Instance(new WebAssembly.Module(bytes), { e: { t, m } }).exports.f
  const { instance } = await WebAssembly.instantiate(wasm, { env: {
    fm1_input: input,
    fm1_present: new WebAssembly.Suspending(async (p, n, l, m, a, k) => {
      const { buffer } = api.memory
      return present(new Uint16Array(buffer, p, n), new Uint8Array(buffer, l, m),
                     new Float32Array(buffer, a, k))
    }),
    fm1_address: p => p,
    fm1_reserve: () => translate ? t.grow(1) : 0,
    fm1_compile: (p, n, index) => t.set(index, link(new Uint8Array(api.memory.buffer, p, n), api.memory)),
    fm1_enter: link(trampoline),
  } })
  const api = instance.exports
  api.__wasm_call_ctors()
  const ptr = api.blood_alloc(firmware.byteLength, 16) >>> 0
  if (!ptr) throw Error("Insufficient memory for this firmware.")
  new Uint8Array(api.memory.buffer, ptr, firmware.byteLength).set(firmware instanceof ArrayBuffer ? new Uint8Array(firmware) : firmware)
  if (await WebAssembly.promising(api.fm1_play)(ptr, firmware.byteLength)) {
    throw Error("Could not run this FM-1 package.")
  }
}
