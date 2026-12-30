import { interfaceHost } from "./interface.mjs"
import { playerHost } from "./player.mjs"
import { canvasHost } from "./canvas.mjs"

const main = document.querySelector("main")
const picker = document.querySelector("#files")
const files = new Map()
const held = new Map()
const {view,event,run} = interfaceHost()
const player = playerHost(view,event,files)
let nextFile = 1, animation, pointer

function resize() {
  const width = Math.max(280,main.clientWidth)
  const height = Math.max(320,main.clientHeight)
  const mobile = matchMedia("(pointer: coarse)").matches
  const [density,pixels] = mobile ? [2,2500000] : [3,9000000]
  const scale = Math.min(devicePixelRatio,density,8192/Math.max(width,height),Math.sqrt(pixels/(width*height)))
  const reduced = matchMedia("(prefers-reduced-motion: reduce)").matches
  const touch = matchMedia("(any-pointer: coarse)").matches
  event(1,width,height,scale,"",+reduced | (+touch << 1))
}

function wake() {
  animation ??= requestAnimationFrame(() => {
    animation = null
    event(0)
  })
}

async function importFiles(list) {
  for (const file of list) {
    if (!/\.fwsc$/i.test(file.name) || !file.size || file.size > 64*1024*1024) {
      event(17,0,0,0,"Choose a .fwsc package up to 64 MiB.")
      continue
    }
    try {
      const id = nextFile++
      files.set(String(id), await file.arrayBuffer())
      event(8,id,file.size,0,file.name)
    } catch (error) { event(17,0,0,0,error.message) }
  }
}

function point(kind,e,delta=0) {
  const r = main.getBoundingClientRect()
  event(kind,(e.clientX-r.left)*Math.max(280,r.width)/r.width,
             (e.clientY-r.top)*Math.max(320,r.height)/r.height,delta)
}

function release() {
  pointer = undefined
  held.clear()
  event(10)
}

function connect() {
  picker.onchange = () => {
    importFiles(Array.from(picker.files))
    picker.value = ""
  }
  main.ondragover = e => { e.preventDefault(); main.classList.add("drag") }
  main.ondragleave = () => main.classList.remove("drag")
  main.ondrop = e => {
    e.preventDefault()
    main.classList.remove("drag")
    importFiles(Array.from(e.dataTransfer.files))
  }
  main.onpointerdown = e => {
    if (e.button !== 0 || pointer !== undefined || e.target instanceof HTMLInputElement) return
    player.resume()
    main.setPointerCapture(e.pointerId)
    if (e.pointerType === "touch") return point(22,e,e.pointerId)
    pointer = e.pointerId
    point(2,e)
  }
  main.onpointermove = e => {
    if (e.pointerType === "touch") return point(24,e,e.pointerId)
    if (pointer === undefined || pointer === e.pointerId) point(4,e)
  }
  main.onpointerup = e => {
    player.resume()
    if (e.pointerType === "touch") return point(23,e,e.pointerId)
    if (pointer !== e.pointerId) return
    pointer = undefined
    point(3,e)
    if (e.pointerType !== "mouse") event(4,-1,-1)
  }
  main.onpointerleave = () => { if (pointer === undefined) event(4,-1,-1) }
  main.onlostpointercapture = main.onpointercancel = e => {
    if (e.pointerType === "touch") return point(25,e,e.pointerId)
    if (pointer === e.pointerId) release()
  }
  main.addEventListener("wheel", e => {
    if (e.ctrlKey) return
    e.preventDefault()
    point(5,e,-e.deltaY*(e.deltaMode === 1 ? 12 : e.deltaMode === 2 ? main.clientHeight : 1))
  }, {passive:false})
  const aliases = { ArrowUp: "Up", ArrowDown: "Down", Enter: "Return" }
  function key(e) {
    if (e.type === "keyup") {
      if (held.has(e.code)) event(7,0,0,0,held.get(e.code))
      held.delete(e.code)
      return
    }
    if (e.isComposing || e.altKey || e.key === "Tab") return
    if (e.target instanceof HTMLButtonElement && ["Enter"," "].includes(e.key)) return
    const command = e.metaKey || e.ctrlKey
    if (command && !["b","f","r"].includes(e.key.toLowerCase())) return
    if (e.target instanceof HTMLInputElement) {
      if (!command && !["Escape","Enter"].includes(e.key)) return
      if (command && e.key.toLowerCase() === "f") e.target.select()
    }
    if (!e.repeat) player.resume()
    if (command || ["ArrowUp","ArrowDown","Backspace"," "].includes(e.key)) e.preventDefault()
    const text = aliases[e.key] ?? e.key
    if (!e.repeat) held.set(e.code,text)
    event(6,+command,+e.repeat,0,text)
  }
  window.addEventListener("click",player.resume)
  window.addEventListener("keydown",key)
  window.addEventListener("keyup",key)
  window.addEventListener("blur",release)
  document.addEventListener("visibilitychange",() => { if (document.hidden) release() })
  window.addEventListener("resize",resize)
  new ResizeObserver(resize).observe(main)
  resize()
}

function settled() { sessionStorage.removeItem("starting") }

function countCrashes() {
  try {
    const crashes = Number(sessionStorage.getItem("crashes")) + Number(sessionStorage.getItem("starting"))
    sessionStorage.setItem("crashes",Math.min(crashes,1))
    if (crashes > 1) {
      settled()
      return crashes
    }
    sessionStorage.setItem("starting",1)
    window.addEventListener("pagehide",settled)
    document.addEventListener("visibilitychange",() => { if (document.hidden) settled() })
    setTimeout(settled,60000)
    return crashes
  } catch { return 0 }
}

async function boot() {
  if (!WebAssembly.Suspending) throw Error("This player needs WebAssembly JSPI. Try a current Chrome or Edge.")
  const crashes = countCrashes()
  if (crashes > 1) throw Error("The browser stopped this page twice while the player was starting. Reload to try again. On an iPhone or iPad, updating to iOS 27.3 or later may help.")
  const [response, canvas] = await Promise.all([
    fetch("./interface.wasm"), canvasHost(view,(kind,...args) => kind === 1 ? resize() : event(kind,...args),crashes > 0),
  ])
  if (!response.ok) throw Error("Could not load the FM-1 interface.")
  connect()
  await run(await response.arrayBuffer(), {
    ...canvas, ...player.imports,
    fm1_wake: wake,
    fm1_picker() { picker.click() },
    fm1_reveal(p,n) { window.open(view.text(p,n),"_blank","noopener,noreferrer") },
  })
}

boot().catch(error => {
  player.stop()
  console.error(error)
  document.querySelector("#status").hidden = false
  document.querySelector("#message").textContent = error.message
})
