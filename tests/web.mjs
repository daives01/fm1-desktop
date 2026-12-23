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
await play(wasm, firmware, () => frame === 100 ? 53 : frame === 125 ? 52 : -1,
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
