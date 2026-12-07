let memory;
let table;
let next;
export const stats = (globalThis.fm1Jit = { regions: 0, failed: 0 });

export function bind_jit(m, t) {
    memory = m;
    table = t;
}

export function fm1_jit_compile(ptr, len, hRead, hWrite, hOp) {
    try {
        const bytes = new Uint8Array(memory.buffer, ptr, len).slice();
        const env = { memory, h_read: table.get(hRead), h_write: table.get(hWrite), h_op: table.get(hOp) };
        const run = new WebAssembly.Instance(new WebAssembly.Module(bytes), { env }).exports.run;
        if (next === undefined || next >= table.length) {
            next = table.length;
            table.grow(256);
        }
        const slot = next++;
        table.set(slot, run);
        stats.regions++;
        return slot;
    } catch (e) {
        if (!stats.failed) console.warn('fm1 jit', e);
        stats.failed++;
        return 0;
    }
}
