async function shader(device, path) {
  const response = await fetch(path)
  if (!response.ok) throw Error(`Could not load ${path}`)
  return device.createShaderModule({ label: path, code: await response.text() })
}

export async function openGPU(canvas, fallback) {
  const adapter = await navigator.gpu?.requestAdapter()
  if (!adapter) return null
  const device = await adapter.requestDevice()
  const context = canvas.getContext("webgpu")
  const format = navigator.gpu.getPreferredCanvasFormat()
  const [scene, tone] = await Promise.all([shader(device, "scene.wgsl"), shader(device, "blit.wgsl")])
  const buffers = [
    { arrayStride: 24, attributes: [0, 1].map(i => ({ shaderLocation: i, offset: i*12, format: "float32x3" })) },
    { arrayStride: 144, stepMode: "instance", attributes: Array.from({length: 9}, (_, i) =>
      ({ shaderLocation: i+2, offset: i*16, format: "float32x4" })) },
  ]
  const depthStencil = { depthWriteEnabled: true, depthCompare: "less", format: "depth32float" }
  const [shadow, main, blit] = await Promise.all([
    device.createRenderPipelineAsync({
      label: "Shadow map", layout: "auto",
      vertex: { module: scene, entryPoint: "vs_shadow", buffers },
      depthStencil: { ...depthStencil, depthBias: 2, depthBiasSlopeScale: 2 },
    }),
    device.createRenderPipelineAsync({
      label: "Instrument", layout: "auto",
      vertex: { module: scene, entryPoint: "vs_main", buffers },
      fragment: { module: scene, entryPoint: "fs_main", targets: [{format: "rgba16float"}] },
      depthStencil, multisample: {count: 4},
    }),
    device.createRenderPipelineAsync({
      label: "Tone mapping", layout: "auto",
      vertex: { module: tone, entryPoint: "vs_blit" },
      fragment: { module: tone, entryPoint: "fs_blit", targets: [{format}] },
      primitive: { topology: "triangle-strip" },
    }),
  ])
  context.configure({device, format})
  device.lost.then(info => fallback(info.message))
  device.addEventListener("uncapturederror", event => fallback(event.error.message))
  const { RENDER_ATTACHMENT, TEXTURE_BINDING, COPY_DST, TRANSIENT_ATTACHMENT = 0 } = GPUTextureUsage
  const buffer = (size, usage) => device.createBuffer({ size, usage: usage | GPUBufferUsage.COPY_DST })
  const texture = (width, height, format, usage, sampleCount = 1) =>
    device.createTexture({ size: [width,height], format, usage: RENDER_ATTACHMENT | usage, sampleCount })
  const bind = (pipeline, ...resources) => device.createBindGroup({
    layout: pipeline.getBindGroupLayout(0),
    entries: resources.map((resource, binding) => ({ binding, resource })),
  })
  const map = texture(2048, 2048, "depth32float", TEXTURE_BINDING)
  const filter = { magFilter: "linear", minFilter: "linear" }
  const sampler = device.createSampler(filter)
  const compare = device.createSampler({ ...filter, compare: "less-equal" })
  const globals = buffer(52*4, GPUBufferUsage.UNIFORM)
  const place = buffer(8*4, GPUBufferUsage.UNIFORM)
  const shadowGroup = bind(shadow, {buffer: globals})
  let vertices, indices, starts, counts, parts, targets, group, blitGroup

  function mesh(v, i, first, sizes) {
    vertices = buffer(v.byteLength, GPUBufferUsage.VERTEX)
    indices = buffer(i.byteLength, GPUBufferUsage.INDEX)
    device.queue.writeBuffer(vertices, 0, v)
    device.queue.writeBuffer(indices, 0, i)
    starts = first.slice()
    counts = sizes.slice()
  }

  function prepare(room, scale, face, labels) {
    const w = Math.ceil(room*scale), h = face.height
    canvas.style.width = `${room}px`
    if (targets && canvas.width === w && canvas.height === h && targets.face.width === face.width &&
        targets.labels.width === labels.width && targets.labels.height === labels.height) return
    if (targets) for (const target of Object.values(targets)) target.destroy()
    canvas.width = w
    canvas.height = h
    targets = {
      depth: texture(w,h,"depth32float",TRANSIENT_ATTACHMENT,4),
      msaa: texture(w,h,"rgba16float",TRANSIENT_ATTACHMENT,4),
      hdr: texture(w,h,"rgba16float",TEXTURE_BINDING),
      face: texture(face.width,h,"rgba8unorm",COPY_DST | TEXTURE_BINDING),
      labels: texture(labels.width,labels.height,"rgba8unorm",COPY_DST | TEXTURE_BINDING),
    }
    group = bind(main, {buffer: globals}, targets.face.createView(), targets.labels.createView(),
                 sampler, map.createView(), compare)
    blitGroup = bind(blit, {buffer: place}, targets.hdr.createView())
    device.queue.writeBuffer(place, 0, new Float32Array([0,0,w,h,w,h,1,0]))
  }

  function decal(labels, source) {
    const dest = labels ? targets.labels : targets.face
    device.queue.copyExternalImageToTexture({source}, {texture: dest, premultipliedAlpha: true},
                                             [source.width, source.height])
  }

  function draw(camera, instances, meshes) {
    if (!parts || parts.size < instances.byteLength) {
      parts?.destroy()
      parts = buffer(Math.max(16384, instances.byteLength*2), GPUBufferUsage.VERTEX)
    }
    device.queue.writeBuffer(globals, 0, camera)
    device.queue.writeBuffer(parts, 0, instances)
    const commands = device.createCommandEncoder()
    for (const cast of [true,false]) {
      const pass = commands.beginRenderPass({
        colorAttachments: cast ? [] : [{
          view: targets.msaa.createView(), resolveTarget: targets.hdr.createView(),
          loadOp: "clear", storeOp: "discard", clearValue: [0,0,0,1],
        }],
        depthStencilAttachment: {
          view: (cast ? map : targets.depth).createView(),
          depthLoadOp: "clear", depthStoreOp: cast ? "store" : "discard", depthClearValue: 1,
        },
      })
      pass.setPipeline(cast ? shadow : main)
      pass.setBindGroup(0, cast ? shadowGroup : group)
      pass.setVertexBuffer(0, vertices)
      pass.setVertexBuffer(1, parts)
      pass.setIndexBuffer(indices, "uint32")
      for (let i = 0; i < meshes.length;) {
        const first = i, id = meshes[i++]
        while (meshes[i] === id) i++
        pass.drawIndexed(counts[id], i-first, starts[id], 0, first)
      }
      pass.end()
    }
    const pass = commands.beginRenderPass({ colorAttachments: [{
      view: context.getCurrentTexture().createView(), loadOp: "clear", storeOp: "store", clearValue: [0,0,0,1],
    }] })
    pass.setPipeline(blit)
    pass.setBindGroup(0, blitGroup)
    pass.draw(4)
    pass.end()
    device.queue.submit([commands.finish()])
  }
  return { mesh, prepare, decal, draw }
}
