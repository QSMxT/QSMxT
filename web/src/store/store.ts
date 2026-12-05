/**
 * A small change feed: changes are queued as they happen and handed to subscribers together, once
 * per animation frame (or within 250 ms when frames are not drawn: a tab in the background), so a
 * burst of run events costs one render. No dependency: views subscribe and draw from the model.
 */

type Flush = () => void;

const pending = new Set<Flush>();
let scheduled = false;

function schedule(): void {
  if (scheduled) return;
  scheduled = true;
  let done = false;
  const run = () => {
    if (done) return;
    done = true;
    scheduled = false;
    const list = [...pending];
    pending.clear();
    for (const f of list) {
      try {
        f();
      } catch (error) {
        console.error(error);
      }
    }
  };
  if (typeof requestAnimationFrame === "function") requestAnimationFrame(run);
  setTimeout(run, 250);
}

/** Changes of type C, delivered in batches. */
export class Feed<C> {
  private readonly subscribers = new Set<(changes: C[]) => void>();
  private queue: C[] = [];
  private readonly flushNow: Flush = () => this.flush();
  /** A queue this long (a tab hidden through a long sweep) is handed over at once. */
  private static readonly MAX = 5000;

  subscribe(fn: (changes: C[]) => void): () => void {
    this.subscribers.add(fn);
    return () => this.subscribers.delete(fn);
  }

  emit(change: C): void {
    this.queue.push(change);
    if (this.queue.length >= Feed.MAX) return this.flush();
    pending.add(this.flushNow);
    schedule();
  }

  /** Hands the queued changes over now. */
  flush(): void {
    pending.delete(this.flushNow);
    if (!this.queue.length) return;
    const changes = this.queue;
    this.queue = [];
    for (const fn of [...this.subscribers]) {
      try {
        fn(changes);
      } catch (error) {
        console.error(error);
      }
    }
  }
}
