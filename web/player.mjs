let context, worker, nextTime, frame, error = ""

globalThis.fm1_stop = () => {
  worker?.terminate()
  worker = null
  context?.close()
  context = null
  frame = null
}

function fail(message) {
  fm1_stop()
  error = message
}

globalThis.fm1_error = () => {
  const message = error
  error = ""
  return message
}

globalThis.fm1_frame = () => {
  const result = frame
  frame = null
  return result ?? new Uint8Array()
}

globalThis.fm1_start = bytes => {
  fm1_stop()
  error = ""
  if (!bytes.length || bytes.length > 64 * 1024 * 1024) return fail("Choose a package up to 64 MiB.")
  try {
    context = new AudioContext()
    nextTime = 0
    const current = worker = new Worker("./worker.mjs", {type:"module"})
    current.onerror = event => { if (worker === current) fail(event.message || "Emulator failed") }
    current.onmessage = event => { if (worker === current) render(event.data) }
    const data = bytes.slice().buffer
    current.postMessage(data, [data])
  } catch (e) {
    fail(e.message)
  }
}

for (const event of ["pointerdown", "keydown"]) {
  window.addEventListener(event, () => {
    if (context?.state === "suspended") context.resume()
  })
}

globalThis.fm1_input = (kind, id, value) => {
  worker?.postMessage((kind << 16) | (id << 8) | (Math.max(-127, Math.min(127, value)) & 255))
}

function render({screen, leds, audio, error}) {
  if (error) return fail(error)
  frame = new Uint8Array(41 + 4 * screen.length)
  frame.set(leds)
  for (let i = 0; i < screen.length; i++) {
    const pixel = screen[i]
    const p = 41 + 4*i
    frame[p] = (pixel >> 11) * 255 / 31
    frame[p+1] = ((pixel >> 5) & 63) * 255 / 63
    frame[p+2] = (pixel & 31) * 255 / 31
    frame[p+3] = 255
  }
  const buffer = context.createBuffer(2, audio.length / 2, 44100)
  for (let c = 0; c < 2; c++) {
    const samples = buffer.getChannelData(c)
    for (let i = 0; i < samples.length; i++) samples[i] = audio[2*i+c]
  }
  const source = context.createBufferSource()
  source.buffer = buffer
  source.connect(context.destination)
  nextTime = Math.max(context.currentTime + 0.005, nextTime)
  source.start(nextTime)
  nextTime += buffer.duration
  const current = worker
  const delay = (nextTime - context.currentTime - 0.08) * 1000
  if (delay <= 0) current.postMessage("next")
  else setTimeout(() => { if (current === worker) current.postMessage("next") }, delay)
}
