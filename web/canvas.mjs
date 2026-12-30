import { openGPU } from "./gpu.mjs"

const color = rgb => "#" + rgb.toString(16).padStart(6, "0")
const font = (size, weight, face) =>
  `${weight >= .28 ? 600 : weight >= .18 ? 500 : 400} ${size}px ` +
  (face === 1 ? "SFMono-Regular, Menlo, monospace" : "Inter, sans-serif")

function sizeCanvas(ctx, width, height, scale) {
  const w = Math.ceil(width*scale), h = Math.ceil(height*scale)
  if (ctx.canvas.width !== w || ctx.canvas.height !== h) {
    ctx.canvas.width = w
    ctx.canvas.height = h
  }
  ctx.setTransform(scale,0,0,scale,0,0)
  ctx.clearRect(0,0,w/scale,h/scale)
}

function truncate(ctx, line, w) {
  if (ctx.measureText(line).width <= w) return line
  const letters = Array.from(line)
  let lo = 0, hi = letters.length
  while (hi-lo > 1) {
    const i = (lo+hi) >> 1
    if (ctx.measureText(letters.slice(0,i).join("") + "…").width <= w) lo = i
    else hi = i
  }
  return letters.slice(0,lo).join("") + "…"
}

function paragraph(ctx, text, x, y, w, h, size) {
  const lines = []
  let line = ""
  for (const word of text.split(/\s+/)) {
    const next = line ? line + " " + word : word
    if (line && ctx.measureText(next).width > w) {
      lines.push(line)
      line = word
    } else line = next
  }
  lines.push(line)
  const step = size * 1.26
  for (let i = 0; i < lines.length && i*step+size <= h; ++i) {
    ctx.fillText(truncate(ctx, lines[i], w), x, y+i*step+size)
  }
}

export async function canvasHost(view, event, flat) {
  const canvas = document.querySelector("#panel")
  const desk = document.querySelector("#desk")
  const controls = document.querySelector("#controls")
  const feedback = document.querySelector("#feedback")
  const panel = canvas.getContext("2d")
  const labels = new OffscreenCanvas(1,1).getContext("2d")
  const print = new OffscreenCanvas(1,1).getContext("2d")
  const lcd = new OffscreenCanvas(240,240).getContext("2d")
  const pixels = lcd.createImageData(240,240)
  const buttons = new Map()
  const visible = new Set()
  let gpu, scale, ctx, edit, hasFrame = false, grain
  function fallback(reason) {
    console.warn("Using the 2D instrument renderer.", reason)
    desk.hidden = true
    gpu = null
    event(1)
  }
  await Promise.all([
    ...[400,500,600].map(weight => document.fonts.load(`${weight} 14px Inter`)),
    !flat && openGPU(desk, fallback).then(renderer => { gpu = renderer }).catch(fallback),
  ])

  return {
    fm1_begin(w,h,density) {
      scale = density
      edit = null
      visible.clear()
      sizeCanvas(panel,w,h,scale)
      ctx = panel
    },
    fm1_mesh(v,n,i,m,s,k,c,l) {
      gpu?.mesh(view.floats(v,n), view.ints(i,m), view.ints(s,k), view.ints(c,l))
    },
    fm1_prepare(room) {
      if (!gpu) return 0
      sizeCanvas(print,canvas.width/scale,canvas.height/scale,scale)
      sizeCanvas(labels,308,407,scale)
      gpu.prepare(room,scale,canvas,labels.canvas)
      ctx = print
      return scale
    },
    fm1_decal(isLabel) {
      gpu.decal(isLabel,ctx.canvas)
      ctx = isLabel ? panel : labels
    },
    fm1_draw(g,n,p,m,i,k) { gpu.draw(view.floats(g,n),view.floats(p,m),view.ints(i,k)) },
    fm1_rect(x,y,w,h,r,top,bottom,alpha,stroke) {
      if (w <= 0 || h <= 0) return
      ctx.globalAlpha = alpha
      ctx.beginPath()
      ctx.roundRect(x,y,w,h,Math.max(0,Math.min(r,w/2,h/2)))
      if (stroke) {
        ctx.strokeStyle = color(top)
        ctx.lineWidth = stroke
        ctx.stroke()
      } else {
        if (top === bottom) ctx.fillStyle = color(top)
        else {
          const gradient = ctx.createLinearGradient(0,y,0,y+h)
          gradient.addColorStop(0,color(top))
          gradient.addColorStop(1,color(bottom))
          ctx.fillStyle = gradient
        }
        ctx.fill()
      }
      ctx.globalAlpha = 1
    },
    fm1_shadow(x,y,blur,opacity) {
      ctx.shadowColor = `rgba(0,0,0,${opacity})`
      ctx.shadowOffsetX = x*scale
      ctx.shadowOffsetY = y*scale
      ctx.shadowBlur = blur*scale
    },
    fm1_line(x,y,x2,y2,width,rgb,alpha) {
      ctx.beginPath()
      ctx.moveTo(x,y)
      ctx.lineTo(x2,y2)
      ctx.lineWidth = width
      ctx.strokeStyle = color(rgb)
      ctx.globalAlpha = alpha
      ctx.stroke()
      ctx.globalAlpha = 1
    },
    fm1_label(x,y,w,h,p,n,size,weight,rgb,align,face) {
      if (!n || w <= 0 || h <= 0) return
      const value = view.text(p,n)
      ctx.save()
      ctx.beginPath()
      ctx.rect(x,y,w,h)
      ctx.clip()
      ctx.fillStyle = color(rgb)
      ctx.font = font(size,weight,face)
      if (face === 2) paragraph(ctx,value,x,y,w,h,size)
      else {
        const line = truncate(ctx,value,w)
        const metrics = ctx.measureText(line)
        const baseline = y+(h+metrics.fontBoundingBoxAscent-metrics.fontBoundingBoxDescent)/2
        ctx.fillText(line,x+(w-metrics.width)*align/2,Math.round(baseline*scale)/scale)
      }
      ctx.restore()
    },
    fm1_pixels(p,n) {
      hasFrame = n === 240*240*3
      if (!hasFrame) return
      const rgb = view.bytes(p,n)
      for (let i = 0, j = 0; i < n; i += 3, j += 4) {
        pixels.data[j] = rgb[i]
        pixels.data[j+1] = rgb[i+1]
        pixels.data[j+2] = rgb[i+2]
        pixels.data[j+3] = 255
      }
      lcd.putImageData(pixels,0,0)
    },
    fm1_lcd(x,y,w,h) {
      if (!hasFrame) return
      ctx.imageSmoothingEnabled = false
      ctx.drawImage(lcd.canvas,x,y,w,h)
    },
    fm1_grain() {
      if (!grain) {
        const tile = new OffscreenCanvas(128,128).getContext("2d")
        const data = tile.createImageData(128,128)
        let seed = 17
        for (let i=0; i<data.data.length; i+=4) {
          seed = (Math.imul(seed,1664525)+1013904223) >>> 0
          data.data.fill(seed >>> 24,i,i+3)
          data.data[i+3] = 3
        }
        tile.putImageData(data,0,0)
        grain = ctx.createPattern(tile.canvas,"repeat")
      }
      ctx.fillStyle = grain
      ctx.fillRect(0,0,canvas.width/scale,canvas.height/scale)
    },
    fm1_feedback(p,n) {
      const message = view.text(p,n)
      if (feedback.textContent !== message) feedback.textContent = message
    },
    fm1_edit(p,n) { edit = view.text(p,n) },
    fm1_access(x,y,w,h,k,m,p,n,index) {
      const key = view.text(k,m), label = view.text(p,n)
      let button = buttons.get(key)
      if (!button) {
        button = document.createElement(key === "search" ? "input" : "button")
        button.dataset.key = key
        if (key === "search") {
          button.setAttribute("role","searchbox")
          button.autocomplete = "off"
          button.spellcheck = false
          button.maxLength = 240
          button.enterKeyHint = "done"
          button.onfocus = () => { if (edit === null) event(13, +button.dataset.index) }
          button.oninput = () => event(18,0,0,0,button.value)
          button.onblur = () => { if (edit !== null) event(19) }
        } else button.onclick = () => event(13, +button.dataset.index)
        controls.append(button)
        buttons.set(key,button)
      }
      visible.add(key)
      if (button.ariaLabel !== label) button.ariaLabel = label
      if (+button.dataset.index !== index) button.dataset.index = index
      const box = `left:${x}px;top:${y}px;width:${w}px;height:${h}px`
      if (button.dataset.box !== box) {
        button.style.cssText = box
        button.dataset.box = box
      }
    },
    fm1_end() {
      for (const [key,button] of buttons) {
        if (!visible.has(key)) { button.remove(); buttons.delete(key) }
      }
      const search = buttons.get("search")
      if (search) {
        search.classList.toggle("clearable",visible.has("clear"))
        if (edit !== null) {
          if (search.value !== edit) search.value = edit
          search.placeholder = search.ariaLabel
          if (document.activeElement !== search) {
            search.focus({preventScroll:true})
            search.select()
          }
        } else if (document.activeElement === search) search.blur()
      }
      document.querySelector("#status").hidden = true
      canvas.dataset.renderer = gpu ? "webgpu" : "2d"
    },
  }
}
