class Fm1Out extends AudioWorkletProcessor {
    constructor() {
        super();
        this.queue = [];
        this.head = 0;
        this.played = 0;
        this.short = 0;
        this.epoch = 0;
        this.primed = false;
        this.tick = 0;
        this.port.onmessage = (event) => {
            const data = event.data;
            if (data instanceof Float32Array) {
                this.queue.push(data);
                this.primed = true;
            } else if (typeof data === 'number') {
                this.queue = [];
                this.head = 0;
                this.played = 0;
                this.short = 0;
                this.epoch = data;
                this.primed = false;
            }
        };
    }

    process(_, outputs) {
        const [left, right = left] = outputs[0];
        const n = left.length;
        let i = 0;
        while (i < n && this.queue.length) {
            const chunk = this.queue[0];
            while (i < n && this.head < chunk.length) {
                left[i] = chunk[this.head];
                right[i] = chunk[this.head + 1];
                this.head += 2;
                i++;
            }
            if (this.head >= chunk.length) {
                this.queue.shift();
                this.head = 0;
            }
        }
        this.played += i;
        if (i < n) {
            left.fill(0, i);
            right.fill(0, i);
            if (this.primed) this.short++;
        }
        if (++this.tick % 2 === 0) this.port.postMessage([this.epoch, this.played, this.short]);
        return true;
    }
}

registerProcessor('fm1-out', Fm1Out);
