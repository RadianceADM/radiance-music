// Everything the person keeps here, in IndexedDB: songs' details, their files and covers,
// playlists, plays and settings. The split parts are in OPFS (store.js).

export const STORES = ["songs", "files", "covers", "thumbs", "playlists", "plays", "kv", "takes"] as const;
export type StoreName = (typeof STORES)[number];

export const request = <T>(r: IDBRequest<T>) =>
  new Promise<T>((done, fail) => {
    r.onsuccess = () => done(r.result);
    r.onerror = () => fail(r.error);
  });

const finished = (tx: IDBTransaction) =>
  new Promise<void>((done, fail) => {
    tx.oncomplete = () => done();
    tx.onabort = () => fail(tx.error ?? new Error("The browser stopped the write."));
    tx.onerror = () => fail(tx.error);
  });

export class Db {
  private constructor(private db: IDBDatabase) {}

  static async open(name = "radiance-music") {
    const open = indexedDB.open(name, 2);
    open.onupgradeneeded = (e) => {
      const db = open.result;
      // Sing's recordings (version 2)
      db.createObjectStore("takes", { keyPath: "n", autoIncrement: true });
      if (e.oldVersion >= 1) return;
      db.createObjectStore("songs", { keyPath: "id" });
      db.createObjectStore("playlists", { keyPath: "id", autoIncrement: true });
      db.createObjectStore("plays", { keyPath: "n", autoIncrement: true });
      for (const s of ["files", "covers", "thumbs", "kv"]) db.createObjectStore(s);
    };
    const db = await request(open);
    db.onversionchange = () => db.close();
    return new Db(db);
  }

  get<T>(store: StoreName, key: IDBValidKey) {
    return request(this.db.transaction(store).objectStore(store).get(key)) as Promise<T | undefined>;
  }

  all<T>(store: StoreName) {
    return request(this.db.transaction(store).objectStore(store).getAll()) as Promise<T[]>;
  }

  /** Several writes that happen together or not at all (a full disk leaves nothing half kept). */
  async write(stores: StoreName[], work: (of: (s: StoreName) => IDBObjectStore) => void) {
    const tx = this.db.transaction(stores, "readwrite");
    const done = finished(tx);
    try {
      work((s) => tx.objectStore(s));
    } catch (e) {
      tx.abort();
      done.catch(() => {});
      throw e;
    }
    await done;
  }

  put(store: StoreName, value: unknown, key?: IDBValidKey) {
    return this.write([store], (of) => void of(store).put(value, key));
  }

  async add(store: StoreName, value: unknown) {
    let id!: IDBRequest<IDBValidKey>;
    await this.write([store], (of) => (id = of(store).add(value)));
    return id.result as number;
  }

  delete(store: StoreName, key: IDBValidKey) {
    return this.write([store], (of) => void of(store).delete(key));
  }

  clear() {
    return this.write([...STORES], (of) => STORES.forEach((s) => of(s).clear()));
  }

  close() {
    this.db.close();
  }
}
