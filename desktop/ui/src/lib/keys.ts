// Keyboard dispatcher: only the topmost registered handler sees a key. A handler returns
// true when it consumed the key. Unconsumed Esc at the root opens the quit prompt (App.svelte).

export type KeyHandler = (e: KeyboardEvent) => boolean | void;

const stack: KeyHandler[] = [];

/** Register a handler on top of the stack. Returns a function that unregisters it. */
export function pushKeys(h: KeyHandler): () => void {
  stack.push(h);
  return () => {
    const i = stack.lastIndexOf(h);
    if (i >= 0) stack.splice(i, 1);
  };
}

let fallback: KeyHandler | null = null;

/** A handler that sees keys the topmost screen didn't use (app-wide navigation). */
export function setFallback(h: KeyHandler): () => void {
  fallback = h;
  return () => {
    if (fallback === h) fallback = null;
  };
}

/** Offer a key event to the topmost handler, then to the fallback. True if it was consumed. */
export function dispatchKey(e: KeyboardEvent): boolean {
  const h = stack[stack.length - 1];
  if ((h && h(e) === true) || (fallback && fallback(e) === true)) {
    e.preventDefault();
    return true;
  }
  return false;
}
