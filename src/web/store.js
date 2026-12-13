const DB = 'fm1-desktop';
const STORE = 'files';

let db;
let flush;
let timer;

export function warning(message) {
    const banner = document.querySelector('#storage-warning');
    banner.textContent = message;
    banner.hidden = !message;
}

function writer() {
    if (!navigator.locks) return true;
    return new Promise((resolve, reject) => {
        navigator.locks.request(DB, { ifAvailable: true }, (lock) => {
            resolve(!!lock);
            if (lock) return new Promise(() => {});
        }).catch(reject);
    });
}

function run(mode, act) {
    return new Promise((resolve, reject) => {
        const tx = db.transaction(STORE, mode);
        tx.oncomplete = () => resolve();
        tx.onabort = () => reject(tx.error ?? new Error('Storage transaction aborted'));
        try {
            act(tx.objectStore(STORE));
        } catch (error) {
            tx.abort();
            reject(error);
        }
    });
}

let writable;
export async function load_all() {
    writable = await writer();
    db = await new Promise((resolve, reject) => {
        const request = indexedDB.open(DB, 1);
        request.onupgradeneeded = () => request.result.createObjectStore(STORE);
        request.onsuccess = () => resolve(request.result);
        request.onerror = () => reject(request.error);
    });
    if (navigator.storage?.persist) navigator.storage.persist().catch(() => {});
    const out = [];
    await run('readonly', (store) => {
        const cursor = store.openCursor();
        cursor.onsuccess = () => {
            const c = cursor.result;
            if (!c) return;
            out.push([c.key, c.value.bytes, c.value.modified]);
            c.continue();
        };
    });
    return out;
}

export function watch(callback) {
    if (!writable) {
        warning('Temporary session. Another tab has the library open. Close it and reload here to save changes.');
        return false;
    }
    flush = () => {
        clearTimeout(timer);
        callback();
    };
    document.addEventListener('visibilitychange', () => {
        if (document.hidden) flush();
    });
    window.addEventListener('pagehide', flush);
    return true;
}

export function schedule(delay) {
    timer = setTimeout(flush, delay);
}

export function commit(changes) {
    return run('readwrite', (store) => {
        for (const [key, bytes, modified] of changes) {
            if (bytes) store.put({ bytes, modified }, key);
            else store.delete(key);
        }
    });
}
