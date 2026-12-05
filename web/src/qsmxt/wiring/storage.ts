/**
 * /data kept in the browser between visits (persist.ts), its footer (use, Clear), folders linked
 * from this computer (linked.ts), and reading it all back on load.
 */
import { formatSize } from "../../app/files.ts";
import { ask, toast } from "../../app/ui.ts";
import { LinkedFolders, linkingSupported } from "../linked.ts";
import { DataStore, storageUse } from "../persist.ts";
import { EXAMPLE_DIR, EXAMPLE_MARKER } from "./files.ts";
import { MASK_PANEL } from "./mask.ts";
import { $, type Page } from "./page.ts";

export type Storage = ReturnType<typeof createStorage>;

export function createStorage(page: Page) {
  const { vfs, dock, backend } = page;
  // /data kept in the browser between visits (persist.ts): read back on load, stored as it changes.
  const store = new DataStore(vfs);
  let storeErrorShown = false;
  store.onError = (why) => {
    $("#store-note").textContent = `Files could not be stored in this browser (${why}): download what you want to keep.`;
    if (!storeErrorShown) toast(`Storing files in this browser failed: ${why}. Download what you want to keep, or clear stored files.`);
    storeErrorShown = true;
  };
  const storeOpened = (backend.filesOnServer ? Promise.resolve(undefined) : store.open()).catch((error) => {
    console.warn("qsmxt: the stored files could not be read", error);
    return undefined;
  });
  const storeUse = $("#store-use");
  const storeClear = $<HTMLButtonElement>("#store-clear");
  async function showStoreUse(): Promise<void> {
    if (backend.freeBytes) {
      // The root's free space on the server.
      const free = await backend.freeBytes();
      storeUse.textContent = free ? `${formatSize(free)} free` : "";
      return;
    }
    storeUse.textContent = store.unavailable ? "" : (await storageUse()) ?? "";
  }
  store.onFlushed = () => void showStoreUse();
  storeClear.addEventListener("click", async () => {
    // Nothing may be writing /data meanwhile.
    if (page.jobs.busy || (page.shell.busy && !page.shell.tuiRunning)) return toast("Wait for the running commands to finish (or stop them), then clear.", "info");
    const sure = await ask("Remove every file in /data, here and as stored in this browser? Anything you have not downloaded is lost.",
      { confirm: "Clear stored files", danger: true });
    if (!sure) return;
    // The tabs showing those files go too (their views would read files that are gone).
    for (const id of dock.ids()) if (id.startsWith("/data/") || id.startsWith("results:") || id.startsWith("run:") || id.startsWith("dataset:") || id === MASK_PANEL) dock.close(id);
    linked.disconnectAll();
    await store.clear();
    for (const [name] of vfs.list("/data")) vfs.remove(`/data/${name}`);
    await page.files.explorer.refresh();
    page.recogniser.scan();
    void showStoreUse();
    toast("Cleared the files stored in this browser.", "info");
  });

  // A folder on this computer to work in (linked.ts): read into /data/<folder>, changes written back.
  const linked = new LinkedFolders(vfs);
  linked.onNote = (text, kind) => toast(text, kind);
  const linkedBox = $("#linked-folders");
  linked.onChange = () => {
    linkedBox.replaceChildren(...linked.list().map(({ name, connected }) => {
      const b = document.createElement("button");
      b.type = "button";
      b.className = `link linked-folder${connected ? " connected" : ""}`;
      b.textContent = connected ? `↔ ${name}` : `Reconnect ${name}`;
      b.title = connected ? `/data/${name} is linked to ${name} on this computer: changes are written back to it. Click to write them now.`
        : `Allow writing to ${name} on this computer again (files new there are read in, changes here are written back)`;
      b.addEventListener("click", async () => {
        if (connected) {
          await linked.flush();
          toast(`${name} on this computer is up to date.`, "info");
        } else if (await linked.reconnect(name)) {
          await page.files.explorer.refresh();
          toast(`Reconnected ${name}.`, "info");
        }
      });
      return b;
    }));
  };
  async function linkFolder(): Promise<void> {
    const name = await linked.pick();
    if (!name) return;
    await page.files.explorer.refresh();
    page.recogniser.scan();
    toast(`Working in ${name}: QSMxT sees it at /data/${name}, and writes results back to it.`, "info");
  }
  const linkButton = $<HTMLButtonElement>("#link-folder");
  linkButton.hidden = !linkingSupported() || backend.filesOnServer;
  linkButton.addEventListener("click", () => void linkFolder());
  void storeOpened.then(() => linked.load()).then(() => {
    const waiting = linked.list().filter((f) => !f.connected);
    if (waiting.length === 1) {
      const name = waiting[0].name;
      toast(`${name} on this computer needs reconnecting before results are written back to it.`, "info",
        { label: `Reconnect ${name}`, run: () => void linked.reconnect(name).then(() => page.files.explorer.refresh()) });
    }
  });

  /** Reads /data back from the browser's storage, and resumes an example download cut short. */
  async function restoreData(): Promise<void> {
    const restored = await storeOpened;
    const note = $("#store-note");
    if (store.unavailable === "other-tab") {
      note.textContent = "QSMbly is open in another tab, which keeps the stored files: files here are kept in this tab's memory only.";
      toast("QSMbly is open in another tab: this one works in memory only, and keeps nothing after it closes.", "info");
      return;
    }
    if (store.unavailable === "skipped") {
      note.textContent = "The files stored in this browser were not loaded: this tab keeps its files in memory only. Reload to load them.";
      return;
    }
    if (store.unavailable) {
      note.textContent = "Files are kept in this tab's memory only (this browser cannot store them): download what you want to keep.";
      return;
    }
    storeClear.hidden = false;
    // Kept unless the browser is short of space (Chromium grants this without asking).
    void navigator.storage.persist?.().catch(() => false);
    void showStoreUse();
    if (restored) {
      console.info(`qsmxt: restored ${restored.files} stored files (${formatSize(restored.bytes)}) in ${restored.ms} ms`);
      (window as unknown as { qsmxtRestored?: unknown }).qsmxtRestored = restored;
      page.recogniser.settledNow();
    }
    if (vfs.exists(`${EXAMPLE_DIR}/${EXAMPLE_MARKER}`)) $<HTMLButtonElement>("#example").click();
  }
  return { store, linked, showStoreUse, linkFolder, restoreData };
}
