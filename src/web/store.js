const DB = 'fm1-desktop';
const STORE = 'files';

let opened;
function db() {
    opened ??= new Promise((resolve, reject) => {
        const request = indexedDB.open(DB, 1);
        request.onupgradeneeded = () => request.result.createObjectStore(STORE);
        request.onsuccess = () => resolve(request.result);
        request.onerror = () => reject(request.error);
    });
    return opened;
}

function run(mode, act) {
    return db().then((d) => new Promise((resolve, reject) => {
        const tx = d.transaction(STORE, mode);
        const result = act(tx.objectStore(STORE));
        tx.oncomplete = () => resolve(result?.result);
        tx.onerror = () => reject(tx.error);
    }));
}

export async function load_all() {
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

export function put(key, bytes, modified) {
    const copy = new Uint8Array(bytes);
    run('readwrite', (store) => store.put({ bytes: copy, modified }, key)).catch((e) => console.error('store', key, e));
}

export function remove(key) {
    run('readwrite', (store) => store.delete(key)).catch((e) => console.error('store', key, e));
}
