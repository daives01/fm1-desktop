import assert from "node:assert/strict"
import { readFile } from "node:fs/promises"
import { createHash } from "node:crypto"
import { setImmediate as turn } from "node:timers/promises"
import { interfaceHost } from "../dist/web/interface.mjs"
import { playerHost } from "../dist/web/player.mjs"
import { play } from "../dist/web/engine.mjs"

const wasm = await readFile("dist/web/fm1.wasm")
const firmware = await readFile(process.argv[2] ?? "target/test-firmware/sloop-2.8.5.fwsc")
assert.equal(createHash("sha256").update(firmware).digest("hex"),
  "b0446effb840740a3aa5c386ce004e79334e4f833d48d82a9eb5edbfde92ae67")
await assert.rejects(play(wasm, firmware.subarray(0, 32), () => -1, () => 0), /package/)
const packageBytes = firmware.buffer.slice(firmware.byteOffset, firmware.byteOffset + firmware.length)
async function session(translate) {
  let frame = 0, lit = false, audible = false
  const digest = createHash("sha256")
  const events = new Map([[100,12<<8|1],[125,12<<8]])
  await play(wasm, packageBytes, () => {
      const input = events.get(frame)
      events.delete(frame)
      return input ?? -1
    },
    (screen, leds, audio) => {
      assert(screen.length === 240 * 240 || (frame > 0 && screen.length === 0))
      assert.equal(leds.length, 41)
      assert.equal(audio.length, 1024)
      assert(audio.every(Number.isFinite))
      lit ||= screen.some(pixel => pixel !== screen[0])
      audible ||= frame > 100 && audio.some(sample => Math.abs(sample) > 0.01)
      for (const part of [screen, leds, audio]) digest.update(part)
      return ++frame < 140 ? 1 : 0
    }, translate)
  assert.equal(frame, 140)
  assert(lit && audible, "SLOOP should draw a frame and sound a note")
  return digest.digest("hex")
}
const { Module } = WebAssembly
let translated = 0, callers = 0
WebAssembly.Module = class extends Module { constructor(bytes) {
  super(bytes)
  translated++
  if (Module.imports(this).some(({kind}) => kind !== "memory")) callers++
} }
const native = await session(true)
WebAssembly.Module = Module
assert(translated > 500, "SLOOP should run as translated WebAssembly")
assert.equal(callers, 1, "Only the trampoline may call other modules: iOS 27.0 to 27.2 crashes on tail calls between them")
assert.equal(native, await session(false), "Translated and interpreted output should match")
console.log("WASM verified with SLOOP 2.8.5, translated and interpreted")

let active, channels, context
globalThis.Worker = class {
  messages = []
  constructor() { active = this }
  postMessage(message) { this.messages.push(message) }
  terminate() { this.terminated = true }
}
globalThis.AudioContext = class {
  constructor() { context = this }
  state = "running"
  async resume() {
    this.state = "running"
    this.currentTime += 0.10
    this.onstatechange?.()
  }
  currentTime = 0
  createBuffer(count, size, rate) {
    channels = Array.from({length: count}, () => new Float32Array(size))
    return { duration: size / rate, getChannelData: i => channels[i] }
  }
  createBufferSource() { return {connect() {}, start() {}} }
  close() {}
}

const {view,event,run} = interfaceHost()
const files = new Map([["1",packageBytes]])
const player = playerHost(view,event,files)
const targets = new Map(), labels = [], take = []
let pixels, draw, recording, request, response, renderer = 2
const ready = Promise.withResolvers()
const done = run(await readFile("dist/web/interface.wasm"), {
  ...player.imports,
  fm1_fetch(p,n) { request = view.text(p,n) },
  fm1_receive(p,n) { view.bytes(p,n).set(response) },
  fm1_wake() {}, fm1_feedback() {}, fm1_picker() {}, fm1_reveal() {}, fm1_edit() {},
  fm1_begin() { targets.clear(); labels.length = 0 },
  fm1_mesh(v,n,i,m) {
    assert.equal(n,4271*6)
    assert.equal(m,23946)
    ready.resolve()
  },
  fm1_access(x,y,w,h,k,m,p,n,index) {
    targets.set(view.text(k,m), {x,y,w,h,index,label:view.text(p,n)})
  },
  fm1_prepare() { return renderer },
  fm1_draw(g,n,p,m,i,k) {
    assert.equal(n,52)
    assert.equal(m,k*36)
    draw = {globals:view.floats(g,n).slice(), meshes:view.ints(i,k).slice()}
  },
  fm1_label(x,y,w,h,p,n) { labels.push(view.text(p,n)) },
  fm1_shadow() {}, fm1_rect() {}, fm1_line() {}, fm1_decal() {}, fm1_grain() {}, fm1_lcd() {}, fm1_end() {},
  fm1_pixels(p,n) { pixels = view.bytes(p,n).slice() },
  fm1_write(p,n) { take.push(Buffer.from(view.bytes(p,n))) },
  fm1_save(p,n,h,m) {
    recording = {name:view.text(p,n),wav:Buffer.concat([Buffer.from(view.bytes(h,m)),...take])}
    take.length = 0
  },
})
await Promise.race([ready.promise,done])

async function tick(...events) {
  for (const args of events) event(...args)
  event(0)
  await turn()
}
function target(key) {
  assert(targets.has(key), "Missing control " + key)
  return targets.get(key)
}
function point(kind,key,delta=0) {
  const {x,y,w,h} = target(key)
  return [kind,x+w/2,y+h/2,delta]
}
function press(key) { return tick([13,target(key).index]) }

await tick([1,1280,800,2])
assert.equal(draw.globals[8],2040)
assert.equal(draw.meshes.length,55)
assert.equal(target("search").w,236)
assert.equal(target("import").y,758)
assert(labels.includes("Getting SLOOP…"))
assert.equal(request,"https://thefirmwarehub.com/catalog.json")
await press("record")
assert(labels.includes("Load a cartridge before recording"))
await tick([8,1,firmware.length,0,"sloop-2.8.5.fwsc"])
files.set("2",packageBytes)
await tick([8,2,firmware.length,0,"sloop-2.8.5.fwsc"])
assert(!files.has("2") && !targets.has("firmware-1"))
const current = active
files.set("3",packageBytes.slice(0,32))
await tick([8,3,32,0,"broken.fwsc"])
assert(labels.includes("Truncated FM-1 package"))
assert(!files.has("3") && !targets.has("firmware-1"))
assert.equal(current,active)
assert(!active.terminated)
response = Buffer.from(JSON.stringify({firmwares:[{
  id:"sloop",name:"SLOOP",version:"2.8.5",kind:"sampler",devices:["m-vave-fm-1"],pkg:"fw/sloop-2.8.5.fwsc",
  size:firmware.length,sha256:createHash("sha256").update(firmware).digest("hex"),
}]}))
await tick([20,response.length])
assert.equal(request,"https://thefirmwarehub.com/fw/sloop-2.8.5.fwsc")
response = firmware
await tick([20,response.length])
assert.equal(target("firmware-1").label,"SLOOP")
assert.equal(current,active,"The starter should not replace an imported cartridge")
assert(!active.terminated)
await tick(point(4,"firmware-1"))
await press("delete-1")
await press("yes-1")
assert(!targets.has("firmware-1") && !files.has("hub/sloop"))
assert.deepEqual(Buffer.from(active.messages.shift()),firmware)
assert.equal(target("firmware-0").label,"sloop-2.8.5")
assert.equal(draw.meshes.at(-1),11)

await tick([6,0,0,0,"a"],[6,0,1,0,"a"],[6,1,0,0,"f"],[7,0,0,0,"a"])
assert.deepEqual(active.messages.splice(0),[7<<8|1,7<<8])
await tick([12,0,0,0,"none"])
assert(!targets.has("firmware-0"))
await tick([6,0,0,0,"Escape"])
target("firmware-0")
await tick(point(2,"note-12"),point(4,"note-13"),[10],point(5,"encoder-4",-8))
assert.deepEqual(active.messages.splice(0),[12<<8|1,12<<8,13<<8|1,13<<8,2<<16|4<<8|255])
await tick([6,0,0,0,"6"],[6,0,0,0,"Up"],[6,0,0,0,"Escape"])
assert.deepEqual(active.messages.splice(0),[2<<16|6<<8|1,4<<16])
await tick(point(22,"note-7",1),point(22,"note-7",2),point(22,"note-12",3),
           point(23,"note-7",1),point(24,"note-9",2),point(25,"note-12",3),[10])
assert.deepEqual(active.messages.splice(0),[7<<8|1,12<<8|1,7<<8,9<<8|1,12<<8,9<<8])

const screen = new Uint16Array(240 * 240), leds = new Uint8Array(41)
screen.set([0xf800, 0x07e0, 0x001f])
leds[40] = 2
async function sendFrame(...samples) {
  const audio = new Float32Array(1024)
  audio.set(samples)
  active.onmessage({data:{screen,leds,audio}})
  await tick()
  assert.equal(active.messages.shift(),"next")
}
await press("record")
await sendFrame()
assert(labels.includes("Armed"))
assert.equal(take.length,0)
await sendFrame(0,0,0.25,-0.5,0.5,-0.25)
assert.equal(pixels.length,240*240*3)
assert.deepEqual([...pixels.slice(0,9)], [255,0,0, 0,255,0, 0,0,255])
assert.deepEqual(channels.map(c => [...c.slice(0,3)]),[[0,0.25,0.5],[0,-0.5,-0.25]])
await press("record")
assert.equal(recording.name,"sloop-2.8.5.wav")
assert.equal(recording.wav.readUInt16LE(34),24)
assert.equal(recording.wav.readUInt32LE(40),511*6)
assert.equal(recording.wav.length,44+511*6)
await press("options")
await press("format")
await press("wait")
await press("finishes")
await press("finish-1")
await press("record")
await sendFrame(0.25,-0.5)
await press("stop-session")
assert.equal(recording.wav.readUInt16LE(34),32)
assert.equal(recording.wav.length,58+512*8)
assert.equal(recording.wav.readFloatLE(58),0.25)
assert.equal(pixels.length,0)
assert(active.terminated)
await press("restart")
assert(!active.terminated)
active.messages.shift()
context.state = "interrupted"
for (let i=0; i<6; i++) await sendFrame()
active.onmessage({data:{screen,leds,audio:new Float32Array(1024)}})
await tick()
assert.equal(active.messages.length,0)
assert.equal(typeof context.onstatechange,"function")
player.resume()
assert.deepEqual(active.messages.splice(0),["next"])
assert.equal(context.onstatechange,null)
await press("cartridge")
assert(active.terminated)
await tick([1,390,844,2,"",2])
await tick(point(22,"star-0",1),point(23,"star-0",1))
assert(labels.includes("★"))
await tick(point(22,"delete-0",2),point(23,"delete-0",2))
await press("yes-0")
assert.equal(files.size,0)
assert(!targets.has("firmware-0"))
renderer = 0
await tick([1,390,844,2])
assert.equal(target("hub").x+target("hub").w,378)
assert(target("search").y > target("note-1").y)
await press("library-toggle")
assert(!targets.has("search"))
target("import")
event(9)
await done
console.log("Blood UI, camera, controls, search, library, stereo, LCD and 24/32-bit recording verified")
