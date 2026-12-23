import assert from "node:assert/strict"
import { readFile } from "node:fs/promises"
import { createHash } from "node:crypto"
import { play } from "../dist/web/engine.mjs"

const wasm = await readFile("dist/web/fm1.wasm")
const firmware = await readFile(process.argv[2] ?? "target/test-firmware/sloop-2.8.5.fwsc")
assert.equal(createHash("sha256").update(firmware).digest("hex"),
  "b0446effb840740a3aa5c386ce004e79334e4f833d48d82a9eb5edbfde92ae67")
await assert.rejects(play(wasm, firmware.subarray(0, 32), () => -1, () => 0), /package/)
let frame = 0, lit = false, audible = false
await play(wasm, firmware, () => frame === 100 ? (12 << 8) | 1 : frame === 125 ? (12 << 8) : -1,
  (screen, leds, audio) => {
    assert.equal(screen.length, 240 * 240)
    assert.equal(leds.length, 41)
    assert.equal(audio.length, 1024)
    assert(audio.every(Number.isFinite))
    lit ||= screen.some(pixel => pixel !== screen[0])
    audible ||= frame > 100 && audio.some(sample => Math.abs(sample) > 0.01)
    return ++frame < 140 ? 1 : 0
  })
assert.equal(frame, 140)
assert(lit && audible, "SLOOP should draw a frame and sound a note")
console.log("WASM verified with SLOOP 2.8.5")

// Exercise the Rune imports without opening a real audio device.
const renderer = await WebAssembly.compile(await readFile("dist/web/app_bg.wasm"))
const imports = WebAssembly.Module.imports(renderer)
let active, channels
globalThis.window = { addEventListener() {} }
globalThis.Worker = class {
  messages = []
  constructor() { active = this }
  postMessage(message) { this.messages.push(message) }
  terminate() { this.terminated = true }
}
globalThis.AudioContext = class {
  currentTime = 0
  createBuffer(count, size, rate) {
    channels = Array.from({length: count}, () => new Float32Array(size))
    return { duration: size / rate, getChannelData: i => channels[i] }
  }
  createBufferSource() { return {connect() {}, start() {}} }
  close() {}
}
await import("../dist/web/player.mjs")
for (const name of ["fm1_start", "fm1_stop", "fm1_frame", "fm1_error", "fm1_input"]) {
  assert.equal(typeof globalThis[name], "function")
  assert(imports.some(entry => entry.name.includes(name)), name)
}
fm1_start(new Uint8Array(firmware))
assert.deepEqual(new Uint8Array(active.messages.shift()), new Uint8Array(firmware))
fm1_input(0, 12, 1)
fm1_input(2, 4, -1)
assert.deepEqual(active.messages, [(12 << 8) | 1, (2 << 16) | (4 << 8) | 255])
const screen = new Uint16Array(240 * 240)
screen.set([0xf800, 0x07e0, 0x001f])
const leds = new Uint8Array(41)
leds[40] = 2
active.onmessage({data:{screen, leds, audio: [0.25, -0.5, 0.5, -0.25]}})
const pixels = fm1_frame()
assert.equal(pixels.length, 41 + 240 * 240 * 4)
assert.deepEqual([...pixels.slice(40, 53)], [2, 255,0,0,255, 0,255,0,255, 0,0,255,255])
assert.equal(fm1_frame().length, 0)
assert.deepEqual(channels.map(c => [...c]), [[0.25, 0.5], [-0.5, -0.25]])
fm1_stop()
assert(active.terminated)
console.log("Rune imports, controls, RGB565, LEDs and stereo channel layout verified")
