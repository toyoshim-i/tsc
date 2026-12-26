"use strict";
// ROMs and other files kept in this browser, by kind. Each item is {id, name, time, ...}.
// Without IndexedDB they last until the page is closed.
// Raise the version to add a kind.
function openLibrary(name, version, kinds) {
  const items = Object.fromEntries(kinds.map(kind => [kind, new Map()]));
  let db = null;
  const result = req => new Promise((resolve, reject) => {
    req.onsuccess = () => resolve(req.result);
    req.onerror = () => reject(req.error);
  });
  const ready = (async () => {
    try {
      const req = indexedDB.open(name, version);
      req.onupgradeneeded = () => kinds
        .filter(kind => !req.result.objectStoreNames.contains(kind))
        .forEach(kind => req.result.createObjectStore(kind, {keyPath: "id"}));
      db = await result(req);
      for (const [kind, map] of Object.entries(items))
        for (const item of await result(db.transaction(kind).objectStore(kind).getAll())) map.set(item.id, item);
    } catch (err) { console.warn("library", err); }
  })();
  // Resolves to false if the browser could not store the change.
  async function change(kind, update, edit) {
    await ready;
    update(items[kind]);
    if (!db) return false;
    try {
      const tx = db.transaction(kind, "readwrite");
      edit(tx.objectStore(kind));
      await new Promise((resolve, reject) => {
        tx.oncomplete = resolve;
        tx.onabort = () => reject(tx.error);
      });
      return true;
    } catch (err) {
      console.warn("library", err);
      return false;
    }
  }
  return {
    ready,
    get: (kind, id) => items[kind].get(id),
    list: kind => [...items[kind].values()].sort((a, b) => b.time - a.time),
    put(kind, item) {
      // Ask the browser not to evict the data when space runs low.
      navigator.storage?.persist?.().catch(() => {});
      return change(kind, map => map.set(item.id, item), store => store.put(item));
    },
    remove: (kind, id) => change(kind, map => map.delete(id), store => store.delete(id)),
  };
}
