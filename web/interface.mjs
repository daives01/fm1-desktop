export function interfaceHost() {
  let api, wake
  const events = []
  const encoder = new TextEncoder()
  const decoder = new TextDecoder()
  const view = {
    bytes: (p,n) => new Uint8Array(api.memory.buffer,p,n),
    shorts: (p,n) => new Uint16Array(api.memory.buffer,p,n),
    ints: (p,n) => new Uint32Array(api.memory.buffer,p,n),
    floats: (p,n) => new Float32Array(api.memory.buffer,p,n),
    text: (p,n) => decoder.decode(view.bytes(p,n)),
  }

  function event(kind,x=0,y=0,delta=0,text="",extra=0) {
    const input = {kind,x,y,delta,text,extra}
    if (wake) {
      const resolve = wake
      wake = null
      resolve(input)
    } else if (kind === 4 && events.at(-1)?.kind === 4) events[events.length-1] = input
    else events.push(input)
  }

  async function next(p,n,t,m) {
    const input = events.shift() ?? await new Promise(resolve => { wake = resolve })
    const {written} = encoder.encodeInto(input.text,view.bytes(t,m))
    const values = new Float64Array(api.memory.buffer,p,n)
    values.set([input.x,input.y,input.delta,written,performance.now(),input.extra])
    return input.kind
  }

  async function run(wasm,host) {
    const module = await WebAssembly.compile(wasm)
    const env = { ...host, fm1_next: new WebAssembly.Suspending(next) }
    // SAFETY: A headless scene must never call native UI bindings from the exported live-resize callback.
    for (const {name} of WebAssembly.Module.imports(module)) {
      if (name.startsWith("blood_ui_")) env[name] = () => { throw Error(`Unexpected native UI call: ${name}`) }
    }
    api = (await WebAssembly.instantiate(module, {env})).exports
    api.__wasm_call_ctors()
    const status = await WebAssembly.promising(api.fm1_ui)()
    if (status) throw Error(`The FM-1 interface stopped (${status}).`)
  }
  return {view,event,run}
}
