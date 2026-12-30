import assert from "node:assert/strict"
import { execFile } from "node:child_process"
import { createHash } from "node:crypto"
import { mkdir, readFile, writeFile } from "node:fs/promises"
import { createRequire } from "node:module"
import { basename, join, resolve } from "node:path"
import { promisify } from "node:util"

const { chromium } = createRequire(import.meta.url)("playwright")
const compare = process.argv.includes("--compare")
const out = resolve("target/ui-check")
const native = resolve("dist/blood/FM-1 Desktop.app/Contents/MacOS/fm1-desktop")
const firmware = await readFile(process.env.FM1_SLOOP_TEST || "target/test-firmware/sloop-2.8.5.fwsc")
assert.equal(createHash("sha256").update(firmware).digest("hex"),
  "b0446effb840740a3aa5c386ce004e79334e4f833d48d82a9eb5edbfde92ae67")
await mkdir(join(out, "home"), {recursive:true})
const file = join(out,"sloop-2.8.5.fwsc")
await writeFile(file,firmware)
const errors = []
const sloop = {
  id:"sloop", name:"SLOOP", author:"isod89", version:"2.8.5", kind:"sampler", installs:100,
  devices:["m-vave-fm-1"], pkg:"fw/sloop-2.8.5.fwsc", size:firmware.length,
  sha256:createHash("sha256").update(firmware).digest("hex"),
  what:"A sampler for the FM-1.", source:"https://github.com/isod89/sloop-fm1",
}
const catalog = {firmwares:[
  sloop,
  {...sloop,id:"broken",name:"Rejected",sha256:"0".repeat(64),installs:50},
]}

async function reference(name, scene, keys, {width,height}) {
  const base = join(out,"mac-" + name)
  const args = ["--scene",scene,"--snap",base+".png","--tree",base+".json","--width",String(width),"--height",String(height)]
  if (scene !== "empty") args.push("--firmware", file)
  if (keys.length) {
    await writeFile(base+".actions",JSON.stringify(keys.map((key,i) => ({t:i/60,type:"click",key}))))
    args.push("--script",base+".actions","--frames","60")
  }
  await promisify(execFile)(native,args,{env:{
    ...process.env,FM1_HOME:join(out,"home"),FM1_NO_UPDATE_CHECK:"1",FM1_NO_AU_INSTALL:"1",
  }})
  const tree = JSON.parse(await readFile(base+".json","utf8"))
  assert(tree.metal,"Native parity check needs Metal")
  return {targets:tree.targets.filter(t => t.key !== "popover"), image:await readFile(base+".png","base64")}
}

async function capture(page,name) {
  await page.mouse.move(1,1)
  await paint(page)
  return page.screenshot({path:join(out,"web-"+name+".png")})
}

async function check(page, name, scene, keys=[]) {
  const web = await capture(page,name)
  if (!compare) return
  const viewport = page.viewportSize()
  const mac = await reference(name,scene,keys,viewport)
  const controls = await page.locator("[data-key]").evaluateAll(list =>
    Object.fromEntries(list.map(element => {
      const {x,y,width:w,height:h} = element.getBoundingClientRect()
      return [element.dataset.key,{x,y,w,h}]
    })))
  assert.deepEqual(Object.keys(controls).sort(),mac.targets.map(t => t.key).sort(),name+" control list")
  for (const {key,rect} of mac.targets) {
    assert(controls[key],name+" missing "+key)
    for (const dimension of ["x","y","w","h"]) {
      assert(Math.abs(rect[dimension]-controls[key][dimension]) < 0.05, name+" "+key+" "+dimension)
    }
  }
  const regions = await page.evaluate(async ({data,width,height}) => {
    const [mac,web] = await Promise.all(data.map(async encoded => {
      const image = new Image()
      image.src = "data:image/png;base64,"+encoded
      await image.decode()
      if (image.width !== width || image.height !== height) throw Error("Expected a 2× desktop scene")
      const ctx = new OffscreenCanvas(image.width,image.height).getContext("2d")
      ctx.drawImage(image,0,0)
      return ctx.getImageData(0,0,image.width,image.height).data
    }))
    function difference(x0,x1) {
      let difference = 0, changed = 0
      for (let y=0; y<height; y++) {
        for (let i=(y*width+x0)*4; i<(y*width+x1)*4; i+=4) {
          const d = Math.abs(mac[i]-web[i])+Math.abs(mac[i+1]-web[i+1])+Math.abs(mac[i+2]-web[i+2])
          difference += d
          if (d>60) changed++
        }
      }
      const pixels = height*(x1-x0)
      return { mean:difference/(pixels*3), fraction:changed/pixels }
    }
    return {library:difference(0,520),instrument:difference(520,width)}
  },{data:[mac.image,web.toString("base64")],width:2*viewport.width,height:2*viewport.height})
  for (const [region,{mean,fraction}] of Object.entries(regions)) {
    console.log(name,region,"mean RGB difference",mean.toFixed(3),"pixels over 20",(100*fraction).toFixed(2)+"%")
    assert(mean<2 && fraction<0.02,"Render mismatch in "+name+" "+region)
  }
}

const browser = await chromium.launch({headless:true,args:["--enable-gpu","--use-angle=metal","--mute-audio"]})

async function open(fallback=false,offline=false) {
  const page = await browser.newPage({viewport:{width:1280,height:800},deviceScaleFactor:2,hasTouch:fallback})
  page.setDefaultTimeout(30000)
  page.on("pageerror",error => errors.push(error.message))
  page.on("console",message => { if (message.type()==="error" && !(offline && message.text().includes("503"))) errors.push(message.text()) })
  await page.route("**/*",route => {
    const url = new URL(route.request().url())
    if (url.origin === "https://thefirmwarehub.com") {
      const headers = {"Access-Control-Allow-Origin":"*"}
      if (offline) return route.fulfill({status:503,headers})
      if (url.pathname === "/catalog.json") return route.fulfill({headers,json:catalog})
      if (url.pathname === "/"+sloop.pkg) return route.fulfill({headers,body:firmware})
    }
    if (url.origin !== "https://fm1.test") return route.abort()
    return route.fulfill({path:resolve("dist/web",basename(url.pathname)||"index.html")})
  })
  await page.addInitScript(disableGPU => {
    if (disableGPU) Object.defineProperty(navigator,"gpu",{value:undefined})
    window.blocks = 0
    window.sound = false
    window.frames_requested = 0
    let gesture = false
    for (const type of ["pointerdown","pointerup","keydown"]) window.addEventListener(type,e => {
      if (e.isTrusted && (type !== "pointerdown" || e.pointerType === "mouse")) gesture = true
    },true)
    const post = Worker.prototype.postMessage
    Worker.prototype.postMessage = function(data,...rest) {
      if (data === "next") window.frames_requested++
      return post.call(this,data,...rest)
    }
    window.AudioContext = class {
      state = "suspended"
      started = 0
      get currentTime() { return this.state === "running" ? (performance.now()-this.started)/1000 : 0 }
      async resume() {
        if (this.state === "running" || !gesture) return
        this.started = performance.now()
        this.state = "running"
        this.onstatechange?.()
      }
      createBuffer(count,size,rate) {
        const samples = Array.from({length:count},() => new Float32Array(size))
        return {samples,duration:size/rate,getChannelData:i => samples[i]}
      }
      createBufferSource() {
        return {connect(){},start(){
          window.blocks++
          window.sound ||= this.buffer.samples.some(side => side.some(sample => Math.abs(sample)>0.01))
        }}
      }
      close() {}
    }
  },fallback)
  await page.goto("https://fm1.test/")
  await page.waitForSelector("#panel[data-renderer]")
  const mode = await page.locator("#panel").getAttribute("data-renderer")
  if (fallback) assert.equal(mode,"2d")
  else if (compare) assert.equal(mode,"webgpu","Parity check needs WebGPU")
  console.log("Chromium",mode)
  return page
}

function control(page,key) { return page.locator('[data-key="'+key+'"]') }
async function paint(page) {
  await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(() => resolve()))))
}
async function click(page,key) {
  const element = control(page,key)
  await element.waitFor()
  const {x,y,width,height} = await element.boundingBox()
  await page.mouse.click(x+width/2,y+height/2)
  await paint(page)
}
async function tap(page,key) {
  const {x,y,width,height} = await control(page,key).boundingBox()
  await page.touchscreen.tap(x+width/2,y+height/2)
  await paint(page)
}
async function starter(page,press=click) {
  await page.waitForFunction(() => window.frames_requested >= 200)
  assert.equal(await page.evaluate(() => window.blocks),0)
  assert.equal(await control(page,"firmware-0").getAttribute("aria-label"),"SLOOP")
  await capture(page,"starter")
  if (press === click) {
    await control(page,"firmware-0").hover({force:true})
    await paint(page)
  }
  await press(page,"delete-0")
  await page.waitForFunction(() => window.blocks > 0)
  await press(page,"yes-0")
  await control(page,"firmware-0").waitFor({state:"detached"})
  await page.mouse.move(1,1)
  let previous, current = await page.screenshot()
  for (let i=0; i<40 && !previous?.equals(current); i++) {
    await page.waitForTimeout(100)
    previous = current
    current = await page.screenshot()
  }
  assert(previous.equals(current),"The ejected cartridge should come to rest")
}
async function play(page) {
  await page.evaluate(() => { window.blocks = 0 })
  const chooser = page.waitForEvent("filechooser")
  await click(page,"import")
  await (await chooser).setFiles(file)
  await page.waitForFunction(() => window.blocks >= 110)
  await control(page,"cartridge").waitFor()
}

try {
  const page = await open()
  await starter(page)
  await check(page,"empty","empty")
  await play(page)
  await check(page,"sloop","fixture")
  if (compare) {
    await page.setViewportSize({width:900,height:600})
    await check(page,"small","fixture")
    await page.setViewportSize({width:1280,height:800})
    await paint(page)
  }
  const search = control(page,"search")
  await search.click()
  await page.keyboard.type("no match")
  await control(page,"firmware-0").waitFor({state:"detached"})
  await page.keyboard.press("ControlOrMeta+a")
  await page.keyboard.type("sloop")
  assert.equal(await search.inputValue(),"sloop")
  await control(page,"firmware-0").waitFor()
  await page.keyboard.press("Escape")
  await control(page,"clear").waitFor({state:"detached"})
  await click(page,"options")
  await click(page,"finishes")
  await check(page,"palette","finishes")
  await click(page,"finish-1")
  await check(page,"white-blue","fixture",["options","finishes","finish-1"])
  if (compare) {
    for (const [i,name] of [[2,"black"],[3,"black-green"],[4,"cool-gray"],[5,"purple"],[0,"orange"]]) {
      const actions = ["options","finishes","finish-"+i]
      for (const key of actions) await click(page,key)
      await check(page,"finish-"+name,"fixture",actions)
    }
  }
  await click(page,"display")
  assert.equal(await control(page,"note-7").count(),0)
  await check(page,"display","screen")
  await page.keyboard.press("Escape")
  await control(page,"close-screen").waitFor({state:"detached"})
  await click(page,"record")
  await page.keyboard.down("f")
  await page.waitForFunction(() => window.sound)
  await page.keyboard.up("f")
  const download = page.waitForEvent("download")
  await click(page,"record")
  const wav = await readFile(await (await download).path())
  assert.equal(wav.toString("ascii",0,4),"RIFF")
  assert.equal(wav.readUInt16LE(34),24)
  assert(wav.length>44 && wav.readUInt32LE(40)===wav.length-44)
  await click(page,"library-toggle")
  await control(page,"search").waitFor({state:"detached"})
  await capture(page,"folded")
  await click(page,"library-toggle")
  await page.setViewportSize({width:390,height:844})
  await capture(page,"portrait")
  assert((await search.boundingBox()).y > (await control(page,"note-14").boundingBox()).y)
  await page.setViewportSize({width:680,height:360})
  await search.waitFor({state:"detached"})
  await capture(page,"landscape")
  await click(page,"library-toggle")
  await search.waitFor()
  assert.equal(await control(page,"display").count(),0)
  await capture(page,"drawer")
  await page.keyboard.press("Escape")
  await search.waitFor({state:"detached"})
  await page.setViewportSize({width:568,height:320})
  await paint(page)
  await click(page,"options")
  await click(page,"finishes")
  const last = await control(page,"finish-5").boundingBox()
  assert(last.y+last.height <= 320)
  await capture(page,"finishes")
  await click(page,"finish-5")
  await page.setViewportSize({width:390,height:844})
  await search.waitFor()
  await capture(page,"purple")
  await click(page,"hub")
  await control(page,"get-0").waitFor()
  await click(page,"details-0")
  await capture(page,"hub-portrait")
  await page.setViewportSize({width:1280,height:800})
  await paint(page)
  await capture(page,"hub")
  await click(page,"get-1")
  await page.locator("#feedback").filter({hasText:"SHA-256 mismatch"}).waitFor({state:"attached"})
  assert.equal(await control(page,"cartridge").count(),1)
  await page.locator('[data-key="get-1"][aria-label="Get Rejected"]').waitFor()
  await click(page,"get-0")
  await control(page,"firmware-1").waitFor()
  assert.equal(await page.locator("#feedback").textContent(),"")
  assert.equal(await control(page,"firmware-1").getAttribute("aria-label"),"SLOOP")
  assert.equal(await control(page,"firmware-2").count(),0)
  await click(page,"hub")
  await page.locator('[data-key="get-0"][aria-label="Play SLOOP"]').waitFor()
  await page.close()

  const offline = await open(false,true)
  await offline.locator("#feedback").filter({hasText:"HTTP 503"}).waitFor({state:"attached"})
  await control(offline,"hub-retry").first().waitFor()
  await capture(offline,"offline")
  await click(offline,"back")
  await play(offline)
  await offline.close()

  const flat = await open(true)
  await starter(flat,tap)
  await play(flat)
  await capture(flat,"2d")
  await flat.setViewportSize({width:390,height:844})
  await paint(flat)
  await tap(flat,"note-12")
  await flat.waitForFunction(() => window.sound)
  await tap(flat,"star-0")
  await capture(flat,"touch")
  await flat.locator("#files").setInputFiles({name:"bad.fwsc",mimeType:"application/octet-stream",buffer:firmware.subarray(0,32)})
  await flat.locator("#feedback").filter({hasText:"Truncated FM-1 package"}).waitFor({state:"attached"})
  assert.equal(await control(flat,"firmware-1").count(),0)
  await control(flat,"stop-session").waitFor()
  await tap(flat,"cartridge")
  await control(flat,"cartridge").waitFor({state:"detached"})
  await tap(flat,"delete-0")
  await tap(flat,"cancel")
  await control(flat,"firmware-0").waitFor()
  await tap(flat,"firmware-0")
  await control(flat,"stop-session").waitFor()
  await tap(flat,"delete-0")
  await tap(flat,"yes-0")
  await control(flat,"firmware-0").waitFor({state:"detached"})
  assert.deepEqual(errors,[])

  const phone = await browser.newPage({viewport:{width:390,height:664},deviceScaleFactor:3,isMobile:true,hasTouch:true})
  await phone.route("**/*",route => {
    const url = new URL(route.request().url())
    return url.origin === "https://fm1.test" ? route.fulfill({path:resolve("dist/web",basename(url.pathname)||"index.html")}) : route.abort()
  })
  await phone.goto("https://fm1.test/")
  await phone.waitForSelector("#panel[data-renderer]")
  assert.equal(await phone.locator("#panel").evaluate(panel => panel.width),780)
  const loaded = await phone.locator("#panel").getAttribute("data-renderer")
  await phone.reload()
  await phone.waitForSelector("#panel[data-renderer]")
  assert.equal(await phone.locator("#panel").getAttribute("data-renderer"),loaded,"An ordinary reload is not a crash")
  await phone.addInitScript(() => { if (!sessionStorage.getItem("recovered")) sessionStorage.setItem("starting",1) })
  await phone.reload()
  await phone.waitForSelector("#panel[data-renderer='2d']")
  await phone.reload()
  await phone.locator("#message").filter({hasText:"stopped this page twice"}).waitFor()
  assert.equal(await phone.locator("#panel[data-renderer]").count(),0)
  await phone.evaluate(() => sessionStorage.setItem("recovered",1))
  await phone.reload()
  await phone.waitForSelector("#panel[data-renderer='2d']")
  await phone.close()
  console.log("Browser starter, import, Hub, firmware, recording, finishes, resizing, 2D fallback and crash recovery passed")
} finally {
  await browser.close()
}
