const get = id => document.getElementById(id)
const display = document.querySelector("canvas").getContext("2d")
const frame = display.createImageData(240, 240)
const controls = []
let worker, context, nextTime

function stop(message) {
  worker?.terminate()
  worker = null
  context?.close()
  context = null
  display.clearRect(0, 0, 240, 240)
  for (const button of controls) button.classList.remove("lit", "down")
  get("stop").disabled = true
  get("status").textContent = message
}

function button(parent, label) {
  const el = document.createElement("button")
  el.textContent = label
  parent.append(el)
  return el
}

const labels = "OCT− OCT+ FX SEL ENV LFO EDIT GLO HOME SAVE ARP SEQ PLAY REC".split(" ")
for (let line = 0; line < 41; line++) {
  const note = line - 14 + 53
  const name = "C C♯ D D♯ E F F♯ G G♯ A A♯ B".split(" ")[note % 12]
  const el = button(get(line < 14 ? "buttons" : "keys"), labels[line] ?? name)
  if (line >= 14 && name.includes("♯")) el.className = "black"
  controls.push(el)
  function press(down) {
    if (el.classList.contains("down") === down) return
    el.classList.toggle("down", down)
    worker?.postMessage(2 * line + Number(down))
  }
  el.onpointerdown = event => {
    el.setPointerCapture(event.pointerId)
    press(true)
  }
  el.onlostpointercapture = el.onblur = () => press(false)
  el.onkeydown = event => { if (event.key === " " || event.key === "Enter") press(true) }
  el.onkeyup = () => press(false)
}

for (const [i, name] of ["SELECT", "ALGORITHM", "KNOB 1", "KNOB 2", "KNOB 3", "KNOB 4", "PRESETS"].entries()) {
  const row = document.createElement("div")
  row.className = "encoder"
  row.textContent = name
  const pair = document.createElement("div")
  row.append(pair)
  get(i < 3 ? "left" : "right").append(row)
  for (const direction of [0, 1]) {
    const el = button(pair, direction ? "+" : "−")
    el.setAttribute("aria-label", name + (direction ? " up" : " down"))
    el.onclick = () => worker?.postMessage(82 + i * 2 + direction)
  }
}

function render({screen, leds, audio, error}) {
  if (error) return stop(error)
  for (let i = 0; i < screen.length; i++) {
    const pixel = screen[i]
    frame.data[4*i] = (pixel >> 11) * 255 / 31
    frame.data[4*i+1] = ((pixel >> 5) & 63) * 255 / 63
    frame.data[4*i+2] = (pixel & 31) * 255 / 31
    frame.data[4*i+3] = 255
  }
  display.putImageData(frame, 0, 0)
  leds.forEach((value, i) => controls[i].classList.toggle("lit", value > 0))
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

get("stop").onclick = () => stop("Stopped")
get("open").onclick = () => get("file").click()
get("file").onchange = async event => {
  const [file] = event.target.files
  event.target.value = ""
  if (!file) return
  stop(file.name)
  if (!file.size || file.size > 64 * 1024 * 1024) return stop("Choose a package up to 64 MiB.")
  try {
    context = new AudioContext()
    nextTime = 0
    const current = worker = new Worker("./worker.mjs", { type: "module" })
    current.onerror = event => stop(event.message || "Could not start the emulator.")
    current.onmessage = event => { if (worker === current) render(event.data) }
    get("stop").disabled = false
    const data = await file.arrayBuffer()
    if (worker === current) current.postMessage(data, [data])
  } catch (error) {
    stop(error.message)
  }
}
