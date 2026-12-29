import { play } from "./engine.mjs"

const events = []
let resume
onmessage = async ({ data }) => {
  if (data === "next") return resume(1)
  if (typeof data === "number") return events.push(data)
  try {
    const response = await fetch("./fm1.wasm")
    if (!response.ok) throw Error("Could not load the emulator.")
    await play(await response.arrayBuffer(), data, () => events.shift() ?? -1,
      (screen, leds, audio) => new Promise(resolve => {
        resume = resolve
        const frame = { screen: screen.slice(), leds: leds.slice(), audio: audio.slice() }
        postMessage(frame,[frame.screen.buffer,frame.leds.buffer,frame.audio.buffer])
      }))
  } catch (error) {
    postMessage({ error: error.message })
  }
}
