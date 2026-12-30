export function playerHost(view, event, files) {
  let context, worker, nextTime, silentUntil, frame, response
  const chunks = []

  function stop() {
    worker?.terminate()
    worker = null
    if (context) {
      context.onstatechange = null
      context.close()
    }
    context = null
    frame = null
  }

  function fail(message) {
    stop()
    event(15,0,0,0,message)
  }

  function audio(samples) {
    if (context.state === "suspended") {
      silentUntil = Math.max(performance.now(),silentUntil) + samples.length/88.2
      return
    }
    const buffer = context.createBuffer(2, samples.length/2, 44100)
    for (let c=0; c<2; c++) {
      const channel = buffer.getChannelData(c)
      for (let i=0; i<channel.length; i++) channel[i] = samples[2*i+c]
    }
    const source = context.createBufferSource()
    source.buffer = buffer
    source.connect(context.destination)
    nextTime = Math.max(context.currentTime + 0.005, nextTime)
    source.start(nextTime)
    nextTime += buffer.duration
  }

  function resume() {
    if (context?.state === "suspended" || context?.state === "interrupted") context.resume().catch(() => {})
  }

  function requestFrame(current) {
    if (worker !== current) return
    const delay = context.state === "suspended" ? silentUntil - performance.now()
      : (nextTime - context.currentTime - 0.08) * 1000
    if (delay <= 0) current.postMessage("next")
    else if (context.state === "interrupted") {
      context.onstatechange = () => {
        if (worker === current && context.state !== "interrupted") {
          context.onstatechange = null
          requestFrame(current)
        }
      }
    } else setTimeout(() => requestFrame(current),Math.ceil(delay))
  }

  async function download(url,limit) {
    const result = await fetch(url,{credentials:"omit",referrerPolicy:"no-referrer",signal:AbortSignal.timeout(120000)})
    if (!result.ok) throw Error("Firmware Hub returned HTTP " + result.status)
    const reader = result.body.getReader()
    let size = 0
    const chunks = []
    for (;;) {
      const {done,value} = await reader.read()
      if (done) break
      size += value.length
      if (size > limit) {
        await reader.cancel()
        throw Error("Firmware Hub download exceeded its size limit.")
      }
      chunks.push(value)
    }
    response = chunks
    event(20,size)
  }

  const imports = {
    fm1_fetch(p,n,limit) {
      download(view.text(p,n),limit).catch(error => event(21,0,0,0,error.message))
    },
    fm1_receive(p,n) {
      const dest = view.bytes(p,n)
      let offset = 0
      for (const chunk of response) { dest.set(chunk,offset); offset += chunk.length }
      response = null
    },
    fm1_read(p,n,b,m) {
      const bytes = files.get(view.text(p,n))
      if (bytes?.byteLength !== m) return false
      view.bytes(b,m).set(new Uint8Array(bytes))
      return true
    },
    fm1_store(p,n,b,m) { files.set(view.text(p,n),view.bytes(b,m).slice().buffer) },
    fm1_start(p,n) {
      stop()
      const bytes = files.get(view.text(p,n))
      if (!bytes) return fail("The file is no longer available. Import it again.")
      try {
        context = new AudioContext()
        resume()
        nextTime = 0
        silentUntil = 0
        const current = worker = new Worker("./worker.mjs", {type:"module"})
        current.onerror = e => { if (worker === current) fail(e.message || "Emulator failed") }
        current.onmessage = ({data}) => {
          if (worker !== current) return
          if (data.error) return fail(data.error)
          frame = data
          audio(frame.audio)
          event(16)
        }
        const copy = bytes.slice(0)
        current.postMessage(copy,[copy])
      } catch (e) { fail(e.message) }
    },
    fm1_stop: stop,
    fm1_input(value) { worker?.postMessage(value) },
    fm1_discard(p,n) { files.delete(view.text(p,n)) },
    fm1_frame(p,n,l,m,a,k) {
      if (!frame) return 0
      const redraw = frame.screen.length > 0
      if (redraw) view.shorts(p,n).set(frame.screen)
      view.bytes(l,m).set(frame.leds)
      view.floats(a,k).set(frame.audio)
      frame = null
      requestFrame(worker)
      return redraw ? 2 : 1
    },
    fm1_write(p,n) { chunks.push(view.bytes(p,n).slice()) },
    fm1_save(p,n,h,m) {
      const wav = new Blob([view.bytes(h,m), ...chunks], {type:"audio/wav"})
      chunks.length = 0
      const link = document.createElement("a")
      link.download = view.text(p,n)
      link.href = URL.createObjectURL(wav)
      link.click()
      setTimeout(() => URL.revokeObjectURL(link.href), 30000)
    },
  }
  return { imports, resume, stop }
}
