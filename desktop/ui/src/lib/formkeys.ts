// Standard form keys: Enter = next field (saves on the last one), Ctrl+S = save, Esc = back
// (asking first if there are unsaved changes, via `dirty`).
import type { KeyHandler } from "./keys";

export function formKeys(opts: {
  form: () => HTMLElement | undefined;
  save: () => void;
  back: () => void;
  dirty?: () => boolean;
  /** called with true when Esc is pressed once on a dirty form, false when anything else is pressed */
  onwarn?: (warn: boolean) => void;
}): KeyHandler {
  let warned = false;
  return (e) => {
    const ctrl = e.ctrlKey || e.metaKey;
    if (ctrl && e.key.toLowerCase() === "s") return opts.save(), true;
    if (e.key === "Escape") {
      if (opts.dirty?.() && !warned) {
        warned = true;
        opts.onwarn?.(true);
        return true;
      }
      return opts.back(), true;
    }
    if (warned) {
      warned = false;
      opts.onwarn?.(false);
    }
    const t = e.target;
    if (e.key === "Enter" && (t instanceof HTMLInputElement || t instanceof HTMLSelectElement)) {
      const fields = Array.from(opts.form()?.querySelectorAll<HTMLElement>("input, select") ?? []);
      const i = fields.indexOf(t);
      if (i >= 0 && i < fields.length - 1) fields[i + 1].focus();
      else opts.save();
      return true;
    }
    return false;
  };
}
